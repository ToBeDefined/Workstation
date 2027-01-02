mod watch;
mod wire;

use crate::rpc_pipe::RpcPipe;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{Mutex, mpsc};

/// Connector for opening control and watch [`RpcPipe`] connections.
pub trait PipeConnector: Send + Sync + 'static {
    fn connect(&self) -> Pin<Box<dyn Future<Output = anyhow::Result<RpcPipe>> + Send + '_>>;
}

struct UnixPipeConnector {
    socket_path: PathBuf,
}

impl PipeConnector for UnixPipeConnector {
    fn connect(&self) -> Pin<Box<dyn Future<Output = anyhow::Result<RpcPipe>> + Send + '_>> {
        Box::pin(async move {
            RpcPipe::connect(&self.socket_path)
                .await
                .map_err(|e| anyhow::anyhow!("{}", e))
        })
    }
}

/// Pure Rust ACP v1 stdio server for Tern native chat (`tern acp workstation-omp`).
pub async fn run_acp_stdio(
    socket_path: PathBuf,
    default_cwd: String,
    driver_kind: String,
) -> anyhow::Result<()> {
    let connector = Arc::new(UnixPipeConnector { socket_path });
    run_acp_stdio_with_io(
        BufReader::new(tokio::io::stdin()),
        tokio::io::stdout(),
        connector,
        default_cwd,
        driver_kind,
    )
    .await
}

/// Generic ACP v1 stdio server loop parameterized over async I/O streams and a [`PipeConnector`].
pub(crate) async fn run_acp_stdio_with_io<R, W, C>(
    mut reader: R,
    mut writer: W,
    connector: Arc<C>,
    default_cwd: String,
    driver_kind: String,
) -> anyhow::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin + Send + 'static,
    C: PipeConnector,
{
    let rpc = Arc::new(connector.connect().await?);

    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
    let writer_task = tokio::spawn(async move {
        while let Some(line) = out_rx.recv().await {
            let mut b = line.into_bytes();
            b.push(b'\n');
            if writer.write_all(&b).await.is_err() || writer.flush().await.is_err() {
                break;
            }
        }
        let _ = writer.flush().await;
    });

    let sessions: Arc<Mutex<HashMap<String, String>>> = Arc::new(Mutex::new(HashMap::new()));

    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).await?;
        if n == 0 {
            break;
        }
        let Ok(req): serde_json::Result<Value> = serde_json::from_str(&line) else {
            continue;
        };
        let method = req
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if method.is_empty() {
            continue;
        }
        let id = req.get("id").cloned();
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
        let rpc_c = rpc.clone();
        let out_c = out_tx.clone();
        let sess_c = sessions.clone();
        let cwd_default = default_cwd.clone();
        let drv = driver_kind.clone();
        let connector_c = connector.clone();
        tokio::spawn(async move {
            match method.as_str() {
                "initialize" => {
                    if let Some(idv) = id {
                        send_json(
                            &out_c,
                            json!({ "jsonrpc": "2.0", "id": idv, "result": {
                            "protocolVersion": 1,
                            "agentCapabilities": {
                                "loadSession": true,
                                "promptCapabilities": { "image": true, "audio": false, "embeddedContext": true },
                                "mcpCapabilities": { "http": true, "sse": true }
                            },
                            "agentInfo": { "name": "workstation-omp", "title": "Workstation omp (Rust Server)", "version": "1.0.0" }
                        } }),
                        );
                    }
                }
                "authenticate" => {
                    if let Some(idv) = id {
                        send_json(&out_c, json!({ "jsonrpc": "2.0", "id": idv, "result": {} }));
                    }
                }
                "session/new" => {
                    let cwd = params
                        .get("cwd")
                        .and_then(Value::as_str)
                        .unwrap_or(&cwd_default)
                        .to_string();
                    let mcp_servers = params
                        .get("mcpServers")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    let res = rpc_c.request("workstation.launch", json!({
                        "goal": format!("Tern native chat session ({})", cwd), "title": "Tern 原生会话 (workstation-omp)",
                        "mode": "session", "autoStart": false, "cwd": cwd, "driverKind": "omp-rpc",
                        "driverCommand": Value::Null,
                        "mcpServers": mcp_servers
                    }), 15_000).await;
                    let _ = drv;
                    match res {
                        Ok(v) => {
                            if let Some(tid) = v.get("taskId").and_then(Value::as_str) {
                                let acp_sid = tid.to_string();
                                sess_c.lock().await.insert(acp_sid.clone(), tid.to_string());
                                if let Some(idv) = id {
                                    send_json(
                                        &out_c,
                                        json!({ "jsonrpc": "2.0", "id": idv, "result": { "sessionId": acp_sid } }),
                                    );
                                }
                            } else if let Some(idv) = id {
                                send_rpc_err(&out_c, idv, -32603, "launch returned no taskId");
                            }
                        }
                        Err(e) => {
                            if let Some(idv) = id {
                                send_rpc_err(&out_c, idv, -32603, &e.message);
                            }
                        }
                    }
                }
                "session/load" | "session/resume" => {
                    let sid = params
                        .get("sessionId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let tid = if let Ok(t) = rpc_c
                        .request("task.get", json!({ "taskId": sid }), 10_000)
                        .await
                    {
                        t.get("task")
                            .and_then(|t| t.get("id"))
                            .and_then(Value::as_str)
                            .unwrap_or(&sid)
                            .to_string()
                    } else {
                        sid.clone()
                    };
                    sess_c.lock().await.insert(sid.clone(), tid.clone());

                    let ev_res = rpc_c
                        .request(
                            "context.events",
                            json!({ "taskId": tid, "limit": 300 }),
                            10_000,
                        )
                        .await;
                    if let Ok(v) = ev_res
                        && let Some(evs) = v.get("events").and_then(Value::as_array)
                    {
                        for e in evs {
                            let kind = e.get("type").and_then(Value::as_str).unwrap_or("");
                            let payload = e.get("payload").cloned().unwrap_or(Value::Null);
                            if kind == "agent_message" {
                                if let Some(txt) = payload.get("text").and_then(Value::as_str) {
                                    send_update(&out_c, &sid, "agent_message_chunk", txt);
                                }
                            } else if kind == "prompt_submitted"
                                && let Some(txt) = payload.get("text").and_then(Value::as_str)
                            {
                                send_json(
                                    &out_c,
                                    json!({ "jsonrpc": "2.0", "method": "session/update", "params": {
                                            "sessionId": sid, "update": { "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": txt } }
                                        } }),
                                );
                            }
                        }
                    }
                    if let Some(idv) = id {
                        send_json(
                            &out_c,
                            json!({ "jsonrpc": "2.0", "id": idv, "result": { "sessionId": sid } }),
                        );
                    }
                }
                "session/prompt" => {
                    let sid = params
                        .get("sessionId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let tid_opt = { sess_c.lock().await.get(&sid).cloned() };
                    let Some(tid) = tid_opt else {
                        if let Some(idv) = id {
                            send_rpc_err(&out_c, idv, -32602, "unknown sessionId");
                        }
                        return;
                    };
                    let (text, attachments) =
                        parse_acp_prompt_blocks(params.get("prompt").and_then(Value::as_array));

                    // Open dedicated UDS watch connection BEFORE submitting prompt so no settle event is missed.
                    let (watch_ready_tx, watch_ready_rx) = tokio::sync::oneshot::channel();
                    {
                        let out_w = out_c.clone();
                        let acp_sid_w = acp_sid_clone(&sid);
                        let tid_w = tid.clone();
                        let req_id_w = id.clone();
                        let connector_w = connector_c.clone();
                        tokio::spawn(async move {
                            watch_prompt_stream(
                                tid_w,
                                acp_sid_w,
                                req_id_w,
                                out_w,
                                watch_ready_tx,
                                connector_w,
                            )
                            .await;
                        });
                    }
                    let _ = watch_ready_rx.await;

                    let mut submit_params = json!({ "taskId": tid, "text": text, "mode": "auto" });
                    if !attachments.is_empty() {
                        submit_params["attachments"] =
                            serde_json::to_value(&attachments).unwrap_or_else(|_| json!([]));
                    }
                    let sub_res = rpc_c.request("prompt.submit", submit_params, 15_000).await;
                    if let Err(e) = sub_res
                        && let Some(idv) = id
                    {
                        send_rpc_err(&out_c, idv, -32603, &e.message);
                    }
                }
                "session/cancel" => {
                    let sid = params
                        .get("sessionId")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let tid = { sess_c.lock().await.get(sid).cloned() };
                    if let Some(t) = tid {
                        let _ = rpc_c
                            .request("turn.interrupt", json!({ "taskId": t }), 5000)
                            .await;
                    }
                }
                _ => {
                    if let Some(idv) = id {
                        send_rpc_err(
                            &out_c,
                            idv,
                            -32601,
                            &format!("method not found: {}", method),
                        );
                    }
                }
            }
        });
    }
    drop(out_tx);
    let _ = writer_task.await;
    Ok(())
}

use watch::{acp_sid_clone, watch_prompt_stream};
use wire::{parse_acp_prompt_blocks, send_json, send_rpc_err, send_update};

#[cfg(test)]
mod tests;
