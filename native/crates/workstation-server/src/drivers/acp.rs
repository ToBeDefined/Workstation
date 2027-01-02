use super::*;

pub(super) async fn spawn_acp(spec: &SpawnDriverSpec) -> RpcResult<DriverHandle> {
    validate_driver_binary(
        &spec.driver_kind,
        spec.driver_command.as_deref(),
        spec.server_default_omp.as_deref(),
        spec.allow_custom_binary,
    )?;
    let cwd = PathBuf::from(&spec.cwd);
    let raw_cmd = spec
        .driver_command
        .clone()
        .unwrap_or_else(|| "claude-code-acp".into());
    let parts: Vec<String> = raw_cmd.split_whitespace().map(|s| s.to_string()).collect();
    if parts.is_empty() {
        return Err(RpcError::invalid("empty ACP driver command"));
    }
    let program = parts[0].clone();
    let mut args = parts[1..].to_vec();
    args.retain(|a| a != "--");

    let mut child = make_command(&program, &args, &cwd, &spec.env_extra)
        .spawn()
        .map_err(|e| {
            RpcError::new(
                "INFRA_ERROR",
                format!("failed to spawn ACP agent '{}': {}", program, e),
            )
            .with_reason("acp_spawn_failed")
        })?;
    let pgid = child.id().unwrap_or(0) as i32;
    let stdin = child.stdin.take().unwrap();
    let reader = BufReader::new(child.stdout.take().unwrap());
    let stderr = child.stderr.take().unwrap();
    let stderr_tail = spawn_stderr_tail_reader(stderr);

    let handle = match start_acp_on_streams(
        reader,
        stdin,
        stderr_tail,
        AcpStartConfig {
            cwd: spec.cwd.clone(),
            resume_thread_id: spec.resume_thread_id.clone(),
            driver_kind: spec.driver_kind.clone(),
            model: spec.model.clone(),
            thinking_level: spec.thinking_level.clone(),
            pgid,
            mcp_servers: spec.mcp_servers.clone(),
        },
    )
    .await
    {
        Ok(h) => h,
        Err(e) => {
            #[cfg(unix)]
            super::kill_process_group(pgid, libc::SIGKILL);
            let _ = child.kill().await;
            return Err(e);
        }
    };

    // Reap child exit in background once handshake succeeded (reader loop only observes stdout EOF).
    tokio::spawn(async move {
        let _ = child.wait().await;
    });

    Ok(handle)
}

pub(super) struct AcpStartConfig {
    pub(super) cwd: String,
    pub(super) resume_thread_id: Option<String>,
    pub(super) driver_kind: String,
    pub(super) model: Option<String>,
    pub(super) thinking_level: Option<String>,
    pub(super) pgid: i32,
    pub(super) mcp_servers: Vec<Value>,
}

pub(super) async fn start_acp_on_streams<R, W>(
    mut reader: R,
    stdin: W,
    stderr_tail: Arc<Mutex<TailBuffer>>,
    config: AcpStartConfig,
) -> RpcResult<DriverHandle>
where
    R: AsyncBufRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let AcpStartConfig {
        cwd,
        resume_thread_id,
        driver_kind,
        model,
        thinking_level,
        pgid,
        mcp_servers,
    } = config;
    let stdin_shared: StdinShared<W> = Arc::new(tokio::sync::Mutex::new(stdin));
    let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));

    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<DriverCmd>();
    let (ev_tx, ev_rx) = mpsc::unbounded_channel::<AgentEvent>();
    let ev_tx_w = ev_tx.clone();
    let active_prompt: Arc<Mutex<Option<Value>>> = Arc::new(Mutex::new(None));
    let parent_session_id: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let acp_usage_baseline = Arc::new(Mutex::new(AcpUsageBaseline::default()));

    // Reader
    let cwd_for_fs = cwd.clone();
    let pending_r = pending.clone();
    let stdin_for_r = stdin_shared.clone();
    let stderr_for_r = stderr_tail.clone();
    let active_prompt_r = active_prompt.clone();
    let parent_session_r = parent_session_id.clone();
    let acp_usage_r = acp_usage_baseline.clone();
    tokio::spawn(async move {
        loop {
            let mut line = Vec::new();
            let n =
                match tokio::io::AsyncBufReadExt::read_until(&mut reader, b'\n', &mut line).await {
                    Ok(n) => n,
                    Err(_) => break,
                };
            if n == 0 {
                break;
            }
            let Ok(f): serde_json::Result<Value> = serde_json::from_slice(&line) else {
                continue;
            };
            if f.get("method").is_none() {
                if let Some(id) = f.get("id") {
                    let matched_prompt = {
                        let mut ap = active_prompt_r.lock().await;
                        if ap.as_ref() == Some(id) {
                            ap.take();
                            true
                        } else {
                            false
                        }
                    };
                    if matched_prompt {
                        let is_err = f.get("error").is_some();
                        let status = if is_err {
                            "failed".to_string()
                        } else {
                            f.get("result")
                                .and_then(|r| r.get("stopReason"))
                                .and_then(Value::as_str)
                                .unwrap_or("end_turn")
                                .to_string()
                        };
                        let err = if is_err {
                            Some(f["error"].to_string())
                        } else {
                            None
                        };
                        let pid_str = id
                            .as_str()
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| id.to_string());
                        let _ = ev_tx.send(AgentEvent::TurnSettled {
                            status,
                            error: err,
                            prompt_id: Some(pid_str),
                        });
                        continue;
                    }
                    let key = id
                        .as_str()
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| id.to_string());
                    if let Some(tx) = pending_r.lock().await.remove(&key) {
                        let _ = tx.send(f);
                    }
                }
                continue;
            }
            let method = f.get("method").and_then(Value::as_str).unwrap_or("");
            match method {
                "session/update" => {
                    let upd = f
                        .get("params")
                        .and_then(|p| p.get("update"))
                        .cloned()
                        .unwrap_or(Value::Null);
                    let kind = upd
                        .get("sessionUpdate")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    match kind {
                        "agent_message_chunk" => {
                            if let Some(t) = upd
                                .get("content")
                                .and_then(|c| c.get("text"))
                                .and_then(Value::as_str)
                            {
                                let _ = ev_tx.send(AgentEvent::TextDelta(t.to_string()));
                            }
                        }
                        "agent_thought_chunk" => {
                            if let Some(t) = upd
                                .get("content")
                                .and_then(|c| c.get("text"))
                                .and_then(Value::as_str)
                            {
                                let _ = ev_tx.send(AgentEvent::ThoughtDelta(t.to_string()));
                            }
                        }
                        "tool_call" => {
                            let _ = ev_tx.send(AgentEvent::ToolStart {
                                id: upd
                                    .get("toolCallId")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string(),
                                name: upd
                                    .get("title")
                                    .and_then(Value::as_str)
                                    .unwrap_or("tool")
                                    .to_string(),
                                args: upd.get("rawInput").cloned().unwrap_or(Value::Null),
                            });
                        }
                        "tool_call_update" => {
                            if let Some(st) = upd.get("status").and_then(Value::as_str)
                                && (st == "completed" || st == "failed")
                            {
                                let _ = ev_tx.send(AgentEvent::ToolEnd {
                                    id: upd
                                        .get("toolCallId")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_string(),
                                    name: upd
                                        .get("title")
                                        .and_then(Value::as_str)
                                        .unwrap_or("tool")
                                        .to_string(),
                                    is_error: st == "failed",
                                    preview: extract_acp_tool_preview(&upd),
                                });
                            }
                        }
                        "plan" => {
                            let _ = ev_tx.send(AgentEvent::PlanUpdated {
                                items: upd.get("entries").cloned().unwrap_or(Value::Null),
                            });
                        }
                        "usage_update" => {
                            let update_sid = f
                                .get("params")
                                .and_then(|p| p.get("sessionId"))
                                .and_then(Value::as_str);
                            let is_subagent = upd
                                .get("isSubagent")
                                .and_then(Value::as_bool)
                                .unwrap_or(false)
                                || upd.get("parentSessionId").is_some();
                            let parent_sid = parent_session_r.lock().await.clone();
                            let foreign_session = matches!(
                                (parent_sid.as_deref(), update_sid),
                                (Some(parent), Some(sid)) if !sid.is_empty() && sid != parent
                            );
                            if !is_subagent && !foreign_session {
                                let mut baseline = acp_usage_r.lock().await;
                                if let Some(usage_ev) = parse_acp_usage_update(&upd, &mut baseline)
                                {
                                    let _ = ev_tx.send(usage_ev);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                "session/request_permission" => {
                    let id = f.get("id").cloned().unwrap_or(Value::Null);
                    let params = f.get("params").cloned().unwrap_or(Value::Null);
                    let _ = ev_tx.send(AgentEvent::UiRequest {
                        id: id.to_string(),
                        method: "acp_permission".into(),
                        params: json!({ "rawId": id, "acp": params }),
                    });
                }
                "fs/read_text_file" => {
                    let id = f.get("id").cloned().unwrap_or(Value::Null);
                    let path = f
                        .get("params")
                        .and_then(|p| p.get("path"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let cwd_owned = cwd_for_fs.clone();
                    let path_owned = path.to_string();
                    let read_res = tokio::task::spawn_blocking(move || {
                        read_workspace_file(&cwd_owned, &path_owned)
                    })
                    .await
                    .unwrap_or_else(|e| Err(format!("read task failed: {}", e)));
                    let resp = match read_res {
                        Ok(s) => json!({ "jsonrpc": "2.0", "id": id, "result": { "content": s } }),
                        Err(e) => {
                            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32001, "message": e } })
                        }
                    };
                    let _ = write_line_stdin(&stdin_for_r, &resp).await;
                }
                "fs/write_text_file" => {
                    let id = f.get("id").cloned().unwrap_or(Value::Null);
                    let params = f.get("params").cloned().unwrap_or(Value::Null);
                    let path = params.get("path").and_then(Value::as_str).unwrap_or("");
                    let content = params.get("content").and_then(Value::as_str).unwrap_or("");
                    let _ = ev_tx.send(AgentEvent::UiRequest {
                        id: id.to_string(), method: "acp_fs_write".into(),
                        params: json!({ "rawId": id, "path": path, "content": content, "cwd": cwd_for_fs.clone() }),
                    });
                }
                _ => {
                    if let Some(id) = f.get("id") {
                        let resp = json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "method not supported by workstation-server" } });
                        let _ = write_line_stdin(&stdin_for_r, &resp).await;
                    }
                }
            }
        }
        *active_prompt_r.lock().await = None;
        let tail = stderr_for_r.lock().await.to_tail_string();
        let _ = ev_tx.send(AgentEvent::Exited {
            code: -1,
            stderr_tail: tail,
        });
    });

    let (thread_id, session_result, prompt_caps): (String, Value, AcpPromptCapabilities) = async {
        let init = json!({ "jsonrpc": "2.0", "method": "initialize", "params": {
            "protocolVersion": 1,
            "clientCapabilities": { "fs": { "readTextFile": true, "writeTextFile": true }, "terminal": false }
        } });
        let init_r = call_rpc(&stdin_shared, &pending, init, 30_000).await?;
        if let Some(err) = init_r.get("error") {
            return Err(RpcError::new("INFRA_ERROR", format!("ACP initialize failed: {}", err)));
        }
        let caps_val = init_r
            .get("result")
            .and_then(|r| r.get("agentCapabilities"))
            .and_then(|c| c.get("promptCapabilities"));
        let prompt_caps = AcpPromptCapabilities {
            image: caps_val
                .and_then(|p| p.get("image"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
            embedded_context: caps_val
                .and_then(|p| p.get("embeddedContext"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
        };

        let (sid, session_result) = if let Some(sid) = resume_thread_id.filter(|s| !s.is_empty()) {
            let load = json!({ "jsonrpc": "2.0", "method": "session/load", "params": { "sessionId": sid, "cwd": cwd, "mcpServers": mcp_servers } });
            match call_rpc(&stdin_shared, &pending, load, 30_000).await {
                Ok(r) if r.get("error").is_none() => {
                    let result = r.get("result").cloned().unwrap_or(Value::Null);
                    (sid, result)
                }
                _ => {
                    let new_s = json!({ "jsonrpc": "2.0", "method": "session/new", "params": { "cwd": cwd, "mcpServers": mcp_servers } });
                    let r = call_rpc(&stdin_shared, &pending, new_s, 30_000).await?;
                    let result = r.get("result").cloned().unwrap_or(Value::Null);
                    let sid = result.get("sessionId").and_then(Value::as_str).unwrap_or(&new_id("acp_sess")).to_string();
                    (sid, result)
                }
            }
        } else {
            let new_s = json!({ "jsonrpc": "2.0", "method": "session/new", "params": { "cwd": cwd, "mcpServers": mcp_servers } });
            let r = call_rpc(&stdin_shared, &pending, new_s, 30_000).await?;
            let result = r.get("result").cloned().unwrap_or(Value::Null);
            let sid = result.get("sessionId").and_then(Value::as_str).unwrap_or(&new_id("acp_sess")).to_string();
            (sid, result)
        };
        Ok((sid, session_result, prompt_caps))
    }.await?;
    *parent_session_id.lock().await = Some(thread_id.clone());

    apply_acp_initial_model_and_thinking(
        &stdin_shared,
        &pending,
        &thread_id,
        &session_result,
        model.as_deref(),
        thinking_level.as_deref(),
    )
    .await;

    // Writer + prompt forwarder
    {
        let stdin_w = stdin_shared.clone();
        let session_id = thread_id.clone();
        let active_p = active_prompt.clone();
        tokio::spawn(async move {
            while let Some(cmd) = cmd_rx.recv().await {
                match cmd {
                    DriverCmd::Prompt {
                        text,
                        attachments,
                        reply,
                        ..
                    } => {
                        let rid = Value::String(new_id("acp_p"));
                        let (blocks, downgrade_notes) =
                            build_acp_content_blocks(&text, &attachments, prompt_caps);
                        if !downgrade_notes.is_empty() {
                            let _ = ev_tx_w.send(AgentEvent::SystemNotice {
                                kind: "acp_capability_downgrade".into(),
                                message: downgrade_notes.join("; "),
                                metadata: json!({
                                    "imageSupported": prompt_caps.image,
                                    "embeddedContextSupported": prompt_caps.embedded_context,
                                    "notes": downgrade_notes,
                                }),
                            });
                        }
                        let mut f_c = json!({ "jsonrpc": "2.0", "method": "session/prompt", "params": { "sessionId": session_id, "prompt": blocks } });
                        f_c.as_object_mut()
                            .unwrap()
                            .insert("id".into(), rid.clone());
                        // Record active prompt BEFORE writing so fast responses cannot race ahead; ack caller immediately
                        // upon successful stdin delivery (ACP turn completion arrives asynchronously as TurnSettled).
                        *active_p.lock().await = Some(rid);
                        match write_line_stdin(&stdin_w, &f_c).await {
                            Ok(()) => {
                                let _ = reply.send(Ok(json!({ "accepted": true })));
                            }
                            Err(e) => {
                                *active_p.lock().await = None;
                                let _ = reply.send(Err(e));
                            }
                        }
                    }
                    DriverCmd::Steer {
                        text: _,
                        attachments: _,
                        reply,
                    } => {
                        // ACP v1 has no mid-turn steer primitive; do NOT write a duplicate session/prompt here.
                        // Return Ok(false) so Supervisor enqueues the message as a follow-up prompt for the next turn.
                        let _ = reply.send(Ok(false));
                    }
                    DriverCmd::Interrupt { reply } => {
                        let f = json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": session_id } });
                        let _ = write_line_stdin(&stdin_w, &f).await;
                        let _ = reply.send(Ok(()));
                    }
                    DriverCmd::ReplyUi { id, payload } => {
                        let f = json!({ "jsonrpc": "2.0", "id": id, "result": payload });
                        let _ = write_line_stdin(&stdin_w, &f).await;
                    }
                    DriverCmd::ReplyAcp { id, result } => {
                        let f = json!({ "jsonrpc": "2.0", "id": id, "result": result });
                        let _ = write_line_stdin(&stdin_w, &f).await;
                    }
                    DriverCmd::ReplyAcpError { id, code, message } => {
                        let f = json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } });
                        let _ = write_line_stdin(&stdin_w, &f).await;
                    }
                    DriverCmd::Close => {
                        let f = json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": session_id } });
                        let _ = write_line_stdin(&stdin_w, &f).await;
                        break;
                    }
                }
            }
        });
    }

    Ok(DriverHandle {
        tx: cmd_tx,
        events: ev_rx,
        pgid,
        thread_id,
        driver_kind,
        closing: Arc::new(AtomicBool::new(false)),
    })
}
