use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) async fn start_omp_tasks<R, W, F>(
    mut reader: R,
    wait_exit: F,
    stdin_shared: StdinShared<W>,
    pending: PendingMap,
    stderr_tail: Arc<Mutex<TailBuffer>>,
    early: Vec<Value>,
    thread_id: String,
    pgid: i32,
) -> RpcResult<DriverHandle>
where
    R: AsyncBufRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
    F: std::future::Future<Output = i64> + Send + 'static,
{
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<DriverCmd>();
    let (ev_tx, ev_rx) = mpsc::unbounded_channel::<AgentEvent>();

    let pending_w = pending.clone();
    let stdin_w = stdin_shared.clone();
    let turn_epoch = Arc::new(AtomicU64::new(0));
    let turn_epoch_w = turn_epoch.clone();
    let closing = Arc::new(AtomicBool::new(false));
    let closing_w = closing.clone();
    let closing_h = closing.clone();
    let last_settled_epoch = Arc::new(AtomicU64::new(0));
    let stats_baseline = Arc::new(Mutex::new(OmpStatsBaseline::default()));

    // Writer loop
    let ev_tx_w = ev_tx.clone();
    tokio::spawn(async move {
        while let Some(cmd) = cmd_rx.recv().await {
            match cmd {
                DriverCmd::Prompt {
                    id,
                    text,
                    attachments,
                    reply,
                } => {
                    turn_epoch_w.fetch_add(1, Ordering::SeqCst);
                    let message = format_context_attachments_for_text(&text, &attachments);
                    let images = build_omp_images_array(&attachments);
                    let mut f = json!({ "type": "prompt", "id": id, "message": message });
                    if !images.is_empty() {
                        f["images"] = Value::Array(images);
                    }
                    let r = call_rpc(&stdin_w, &pending_w, f, 30_000).await;
                    match r {
                        Ok(v) if v.get("success").and_then(Value::as_bool) == Some(false) => {
                            let msg = v
                                .get("error")
                                .and_then(Value::as_str)
                                .unwrap_or("prompt rejected by agent")
                                .to_string();
                            let _ = reply.send(Err(RpcError::new("PROMPT_REJECTED", msg)
                                .with_reason("prompt_rejected")));
                        }
                        Ok(v)
                            if v.get("data")
                                .and_then(|d| d.get("agentInvoked"))
                                .and_then(Value::as_bool)
                                == Some(false) =>
                        {
                            // omp PromptAck contract: agentInvoked=false means prompt completed locally and NO prompt_result follows.
                            // Enqueue TurnSettled BEFORE releasing prompt() so pump_turn never waits 30min for a frame that never comes.
                            let _ = ev_tx_w.send(AgentEvent::TurnSettled {
                                status: "completed".into(),
                                error: None,
                                prompt_id: Some(id.clone()),
                            });
                            let _ = reply.send(Ok(v));
                        }
                        other => {
                            let _ = reply.send(other);
                        }
                    }
                }
                DriverCmd::Steer {
                    text,
                    attachments,
                    reply,
                } => {
                    let message = format_context_attachments_for_text(&text, &attachments);
                    let images = build_omp_images_array(&attachments);
                    let mut f = json!({ "type": "steer", "message": message });
                    if !images.is_empty() {
                        f["images"] = Value::Array(images);
                    }
                    let r = call_rpc(&stdin_w, &pending_w, f, 10_000).await;
                    let injected = r
                        .as_ref()
                        .ok()
                        .and_then(|v| v.get("success"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let out = r.map(|_| injected);
                    let _ = reply.send(out);
                }
                DriverCmd::Interrupt { reply } => {
                    let f = json!({ "type": "abort" });
                    let _ = call_rpc(&stdin_w, &pending_w, f, 8_000).await;
                    let _ = reply.send(Ok(()));
                }
                DriverCmd::ReplyUi { id, payload } => {
                    let mut f = payload;
                    if let Some(obj) = f.as_object_mut() {
                        obj.insert("type".into(), Value::String("extension_ui_response".into()));
                        obj.insert("id".into(), Value::String(id));
                    }
                    let _ = write_line_stdin(&stdin_w, &f).await;
                }
                DriverCmd::ReplyAcp { .. } | DriverCmd::ReplyAcpError { .. } => {}
                DriverCmd::Close => {
                    closing_w.store(true, Ordering::SeqCst);
                    turn_epoch_w.fetch_add(1, Ordering::SeqCst);
                    let _ = call_rpc(&stdin_w, &pending_w, json!({ "type": "abort" }), 1500).await;
                    break;
                }
            }
        }
        for (_, tx) in pending_w.lock().await.drain() {
            let _ =
                tx.send(json!({ "type": "response", "success": false, "error": "driver closed" }));
        }
    });

    // Reader loop
    let last_prompt_outcome: Arc<Mutex<(String, Option<String>)>> =
        Arc::new(Mutex::new(("completed".to_string(), None)));
    let settle_check_in_flight = Arc::new(AtomicBool::new(false));
    tokio::spawn(async move {
        let mut reasm = ChunkReassembler::new();
        let mut queue: std::collections::VecDeque<Value> = early.into();
        loop {
            let raw: Value = if let Some(v) = queue.pop_front() {
                v
            } else {
                let mut line = Vec::new();
                let n = match tokio::io::AsyncBufReadExt::read_until(&mut reader, b'\n', &mut line)
                    .await
                {
                    Ok(n) => n,
                    Err(_) => break,
                };
                if n == 0 {
                    break;
                }
                if line.len() > 64 * 1024 * 1024 {
                    continue;
                }
                if line.iter().all(|b| b.is_ascii_whitespace()) {
                    continue;
                }
                let v: Value = match serde_json::from_slice(&line) {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                v
            };
            let complete = reasm.push(&raw);
            let Some(f) = complete else { continue };
            let ftype = f.get("type").and_then(Value::as_str).unwrap_or("");
            match ftype {
                "response" => {
                    if let Some(id) = f.get("id").and_then(Value::as_str)
                        && let Some(tx) = pending.lock().await.remove(id)
                    {
                        let _ = tx.send(f);
                        continue;
                    }
                }
                "message_update" => {
                    if let Some(evt) = f.get("assistantMessageEvent") {
                        let kind = evt.get("type").and_then(Value::as_str).unwrap_or("");
                        if let Some(d) = evt.get("delta").and_then(Value::as_str) {
                            if kind == "text_delta" {
                                let _ = ev_tx.send(AgentEvent::TextDelta(d.to_string()));
                            } else if kind == "thinking_delta" {
                                let _ = ev_tx.send(AgentEvent::ThoughtDelta(d.to_string()));
                            }
                        }
                    }
                }
                "message_end" => {
                    if let Some(msg) = f.get("message")
                        && msg.get("role").and_then(Value::as_str) == Some("assistant")
                    {
                        let (text, tokens) = extract_assistant_text(msg);
                        if !text.is_empty() {
                            let _ = ev_tx.send(AgentEvent::AssistantMessage {
                                text,
                                tokens,
                                cost_usd: 0.0,
                            });
                        }
                    }
                }
                "tool_execution_start" => {
                    let _ = ev_tx.send(AgentEvent::ToolStart {
                        id: f
                            .get("toolCallId")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        name: f
                            .get("toolName")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown")
                            .to_string(),
                        args: f.get("args").cloned().unwrap_or(Value::Null),
                    });
                }
                "tool_execution_end" => {
                    let res_str = serde_json::to_string(f.get("result").unwrap_or(&Value::Null))
                        .unwrap_or_default();
                    let is_err = f.get("isError").and_then(Value::as_bool).unwrap_or(false);
                    let _ = ev_tx.send(AgentEvent::ToolEnd {
                        id: f
                            .get("toolCallId")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        name: f
                            .get("toolName")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown")
                            .to_string(),
                        is_error: is_err,
                        preview: crate::types::truncate_chars(&res_str, TOOL_PREVIEW_MAX_CHARS),
                    });
                }
                "command_output" => {
                    if let Some(t) = f.get("text").and_then(Value::as_str)
                        && !t.trim().is_empty()
                    {
                        let _ = ev_tx.send(AgentEvent::AssistantMessage {
                            text: t.to_string(),
                            tokens: 0,
                            cost_usd: 0.0,
                        });
                    }
                }
                "todo_updated" => {
                    let items = f.get("todos").cloned().unwrap_or_else(|| {
                        f.get("data")
                            .and_then(|d| d.get("todos"))
                            .cloned()
                            .unwrap_or(Value::Null)
                    });
                    let _ = ev_tx.send(AgentEvent::PlanUpdated { items });
                }
                "extension_ui_request" => {
                    let _ = ev_tx.send(AgentEvent::UiRequest {
                        id: f
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        method: f
                            .get("method")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        params: f.clone(),
                    });
                }
                "prompt_result" => {
                    let settled_epoch = turn_epoch.fetch_add(1, Ordering::SeqCst) + 1;
                    let st = f
                        .get("status")
                        .and_then(Value::as_str)
                        .unwrap_or("completed")
                        .to_string();
                    let err = f.get("error").and_then(|e| {
                        if e.is_null() {
                            None
                        } else if let Some(s) = e.as_str() {
                            Some(s.to_string())
                        } else {
                            Some(
                                e.get("message")
                                    .and_then(Value::as_str)
                                    .unwrap_or("unknown error")
                                    .to_string(),
                            )
                        }
                    });
                    *last_prompt_outcome.lock().await = (st.clone(), err.clone());
                    if !closing.load(Ordering::SeqCst)
                        && f.get("sessionSettled")
                            .and_then(Value::as_bool)
                            .unwrap_or(false)
                    {
                        last_settled_epoch.store(settled_epoch, Ordering::SeqCst);
                        let pid = f.get("id").and_then(Value::as_str).map(|s| s.to_string());
                        let stdin_c = stdin_shared.clone();
                        let pending_c = pending.clone();
                        let ev_tx_c = ev_tx.clone();
                        let epoch_c = turn_epoch.clone();
                        let closing_c = closing.clone();
                        let baseline_c = stats_baseline.clone();
                        tokio::spawn(async move {
                            if let Some(usage_ev) =
                                query_omp_session_stats(&stdin_c, &pending_c, &baseline_c).await
                                && !closing_c.load(Ordering::SeqCst)
                            {
                                let _ = ev_tx_c.send(usage_ev);
                            }
                            if !closing_c.load(Ordering::SeqCst)
                                && epoch_c.load(Ordering::SeqCst) == settled_epoch
                            {
                                let _ = ev_tx_c.send(AgentEvent::TurnSettled {
                                    status: st,
                                    error: err,
                                    prompt_id: pid,
                                });
                            }
                        });
                    }
                }
                "session_settled"
                    if !closing.load(Ordering::SeqCst)
                        && settle_check_in_flight
                            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                            .is_ok() =>
                {
                    let expected_epoch = turn_epoch.load(Ordering::SeqCst);
                    if expected_epoch > 0
                        && last_settled_epoch.load(Ordering::SeqCst) == expected_epoch
                    {
                        settle_check_in_flight.store(false, Ordering::SeqCst);
                        continue;
                    }
                    let stdin_c = stdin_shared.clone();
                    let pending_c = pending.clone();
                    let ev_tx_c = ev_tx.clone();
                    let outcome_c = last_prompt_outcome.clone();
                    let flag_c = settle_check_in_flight.clone();
                    let epoch_c = turn_epoch.clone();
                    let closing_c = closing.clone();
                    let settled_epoch_c = last_settled_epoch.clone();
                    let baseline_c = stats_baseline.clone();
                    tokio::spawn(async move {
                        struct ResetFlag(Arc<AtomicBool>);
                        impl Drop for ResetFlag {
                            fn drop(&mut self) {
                                self.0.store(false, Ordering::SeqCst);
                            }
                        }
                        let _reset_guard = ResetFlag(flag_c);
                        let st =
                            call_rpc(&stdin_c, &pending_c, json!({ "type": "get_state" }), 8000)
                                .await;
                        let confirmed = match st {
                            Ok(v) => {
                                if v.get("success").and_then(Value::as_bool) == Some(false) {
                                    false
                                } else {
                                    let d = v.get("data").cloned().unwrap_or(v);
                                    let flag = |k: &str| {
                                        d.get(k).and_then(Value::as_bool).unwrap_or(false)
                                    };
                                    let q = d
                                        .get("queuedMessageCount")
                                        .and_then(Value::as_i64)
                                        .unwrap_or(0);
                                    d.get("isSettled").and_then(Value::as_bool).unwrap_or(true)
                                        && !flag("hasPendingAsyncWork")
                                        && !flag("isStreaming")
                                        && !flag("isCompacting")
                                        && q == 0
                                }
                            }
                            Err(e) => e.code == "TIMEOUT",
                        };
                        if confirmed
                            && !closing_c.load(Ordering::SeqCst)
                            && epoch_c.load(Ordering::SeqCst) == expected_epoch
                            && (expected_epoch == 0
                                || settled_epoch_c.swap(expected_epoch, Ordering::SeqCst)
                                    != expected_epoch)
                        {
                            if let Some(usage_ev) =
                                query_omp_session_stats(&stdin_c, &pending_c, &baseline_c).await
                                && !closing_c.load(Ordering::SeqCst)
                            {
                                let _ = ev_tx_c.send(usage_ev);
                            }
                            if !closing_c.load(Ordering::SeqCst)
                                && epoch_c.load(Ordering::SeqCst) == expected_epoch
                            {
                                let (st, err) = outcome_c.lock().await.clone();
                                let _ = ev_tx_c.send(AgentEvent::TurnSettled {
                                    status: st,
                                    error: err,
                                    prompt_id: None,
                                });
                            }
                        }
                    });
                }
                _ => {}
            }
        }
        // Child exited or stdout EOF
        turn_epoch.fetch_add(1, Ordering::SeqCst);
        let code = wait_exit.await;
        let tail = stderr_tail.lock().await.to_tail_string();
        let _ = ev_tx.send(AgentEvent::Exited {
            code,
            stderr_tail: tail,
        });
    });

    Ok(DriverHandle {
        tx: cmd_tx,
        events: ev_rx,
        pgid,
        thread_id,
        driver_kind: "omp-rpc".into(),
        closing: closing_h,
    })
}
