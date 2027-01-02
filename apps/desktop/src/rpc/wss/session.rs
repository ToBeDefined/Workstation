use super::lifecycle::wait_closed;
use super::tls::build_tls_connector;
use super::{WsCmd, WsShared};
use crate::rpc::{ConnectionEvent, IncomingFrame, RpcError, parse_incoming_frame};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

pub(in crate::rpc) struct PendingEntry {
    pub(in crate::rpc) tx: tokio::sync::oneshot::Sender<Result<Value, RpcError>>,
    pub(in crate::rpc) deadline: Instant,
    pub(in crate::rpc) method: String,
}
pub(super) async fn run_ws_session(
    shared: &Arc<WsShared>,
    cmd_rx: &mut tokio::sync::mpsc::UnboundedReceiver<WsCmd>,
) -> Result<(), String> {
    let connector = build_tls_connector(shared)?;
    let (ws, _resp) = tokio::select! {
        res = tokio_tungstenite::connect_async_tls_with_config(
            shared.url.clone(),
            None,
            false,
            connector,
        ) => {
            res.map_err(|e| format!("WSS dial failed: {e}"))?
        }
        _ = wait_closed(shared) => {
            return Err("client closed".to_string());
        }
    };

    run_authenticated_session(shared, ws, cmd_rx).await
}

pub(in crate::rpc) async fn run_authenticated_session<S, E>(
    shared: &Arc<WsShared>,
    ws: S,
    cmd_rx: &mut tokio::sync::mpsc::UnboundedReceiver<WsCmd>,
) -> Result<(), String>
where
    S: futures_util::Stream<Item = Result<tokio_tungstenite::tungstenite::Message, E>>
        + futures_util::Sink<tokio_tungstenite::tungstenite::Message, Error = E>
        + Unpin,
    E: std::fmt::Display,
{
    run_authenticated_session_with_auth_timeout(shared, ws, cmd_rx, Duration::from_secs(12)).await
}

pub(in crate::rpc) async fn run_authenticated_session_with_auth_timeout<S, E>(
    shared: &Arc<WsShared>,
    ws: S,
    cmd_rx: &mut tokio::sync::mpsc::UnboundedReceiver<WsCmd>,
    auth_timeout: Duration,
) -> Result<(), String>
where
    S: futures_util::Stream<Item = Result<tokio_tungstenite::tungstenite::Message, E>>
        + futures_util::Sink<tokio_tungstenite::tungstenite::Message, Error = E>
        + Unpin,
    E: std::fmt::Display,
{
    use tokio_tungstenite::tungstenite::Message;

    let (mut sink, mut stream) = ws.split();
    let mut pending: HashMap<String, PendingEntry> = HashMap::new();

    let token = shared.token.lock().unwrap().clone();
    let login_id = "nsh-auth-initial".to_string();
    let login_frame = json!({
        "id": login_id,
        "method": "auth.login",
        "params": { "token": token, "dpop": shared.dpop.proof("WS", &shared.htu), "htu": shared.htu },
    })
    .to_string();
    sink.send(Message::Text(login_frame.into()))
        .await
        .map_err(|e| format!("auth.login send failed: {e}"))?;

    let auth_deadline = tokio::time::Instant::now() + auth_timeout;
    let authed_scopes: Vec<String> = loop {
        tokio::select! {
            msg = stream.next() => {
                let msg = msg.ok_or_else(|| "WSS closed during auth".to_string())?.map_err(|e| e.to_string())?;
                match msg {
                    Message::Text(text) => {
                        if let Some(v) = parse_ws_text(&text)
                            && v.get("id").and_then(Value::as_str) == Some(login_id.as_str())
                        {
                            if let Some(err) = v.get("error").filter(|e| !e.is_null()) {
                                return Err(format!("WSS auth.login failed: {err}"));
                            }
                            let result = v.get("result").cloned().unwrap_or(json!({}));
                            let scopes: Vec<String> = result
                                .get("scopes")
                                .and_then(Value::as_array)
                                .map(|arr| {
                                    arr.iter()
                                        .filter_map(Value::as_str)
                                        .map(str::to_string)
                                        .collect()
                                })
                                .unwrap_or_default();
                            *shared.scopes.lock().unwrap() = scopes.clone();
                            break scopes;
                        }
                    }
                    Message::Ping(p) => {
                        sink.send(Message::Pong(p)).await.ok();
                    }
                    _ => {}
                }
            }
            _ = tokio::time::sleep_until(auth_deadline) => {
                return Err("WSS auth.login timeout".to_string());
            }
            cmd = cmd_rx.recv() => {
                match cmd {
                    Some(WsCmd::Call { reply, method, .. }) => {
                        let _ = reply.send(Err(RpcError::transport(
                            "BRIDGE_UNAVAILABLE",
                            "WSS_AUTHENTICATING",
                            json!({ "method": method }),
                        )));
                    }
                    Some(WsCmd::Close) | None => {
                        let _ = sink.send(Message::Close(None)).await;
                        return Err("client closed during auth".to_string());
                    }
                }
            }
        }
    };

    if shared.closed.load(Ordering::SeqCst) {
        let _ = reply_close_frame(&mut sink).await;
        return Err("client closed".to_string());
    }

    shared.connected.store(true, Ordering::SeqCst);
    shared.last_error.lock().unwrap().clear();
    (shared.on_lifecycle)(ConnectionEvent::Connected {
        scopes: authed_scopes,
    });

    let ping_every = shared
        .heartbeat
        .ping_interval
        .max(Duration::from_millis(20));
    let pong_timeout = shared.heartbeat.pong_timeout.max(Duration::from_millis(20));
    let mut ping_interval =
        tokio::time::interval_at(tokio::time::Instant::now() + ping_every, ping_every);
    ping_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let sweep_every = Duration::from_millis(500)
        .min(pong_timeout / 2)
        .max(Duration::from_millis(10));
    let mut sweep_interval = tokio::time::interval(sweep_every);
    let mut awaiting_pong_since: Option<Instant> = None;

    let result: Result<(), String> = loop {
        tokio::select! {
            msg = stream.next() => {
                let Some(msg) = msg else { break Err("WSS EOF".to_string()); };
                let msg = match msg { Ok(m) => m, Err(e) => break Err(e.to_string()) };
                match msg {
                    Message::Text(text) => {
                        if let Some(v) = parse_ws_text(&text) {
                            handle_ws_value(shared, &v, &mut pending);
                        }
                    }
                    Message::Ping(p) => {
                        if sink.send(Message::Pong(p)).await.is_err() {
                            break Err("WSS pong write failed".to_string());
                        }
                    }
                    Message::Pong(_) => {
                        awaiting_pong_since = None;
                    }
                    Message::Close(_) => break Err("WSS close frame".to_string()),
                    _ => {}
                }
            }
            cmd = cmd_rx.recv() => {
                let Some(cmd) = cmd else { break Err("command channel closed".to_string()); };
                match cmd {
                    WsCmd::Call { id, method, params, timeout, reply } => {
                        if shared.closed.load(Ordering::SeqCst) {
                            let _ = reply.send(Err(RpcError::transport(
                                "CLOSED",
                                "CLIENT_CLOSED",
                                Value::Null,
                            )));
                            break Err("client closed".to_string());
                        }
                        let (otx, orx) = tokio::sync::oneshot::channel();
                        pending.insert(id.clone(), PendingEntry {
                            tx: otx,
                            deadline: Instant::now() + timeout,
                            method: method.clone(),
                        });
                        tokio::spawn(async move {
                            if let Ok(res) = orx.await {
                                let _ = reply.send(res);
                            }
                        });
                        let frame = json!({ "id": id, "method": method, "params": params }).to_string();
                        if sink.send(Message::Text(frame.into())).await.is_err() {
                            if let Some(p) = pending.remove(&id) {
                                let _ = p.tx.send(Err(RpcError::transport(
                                    "BRIDGE_WRITE_FAILED",
                                    "WSS_SEND_FAILED",
                                    Value::Null,
                                )));
                            }
                            break Err("WSS write failed".to_string());
                        }
                    }
                    WsCmd::Close => {
                        let _ = reply_close_frame(&mut sink).await;
                        break Err("client closed".to_string());
                    }
                }
            }
            _ = ping_interval.tick() => {
                if awaiting_pong_since.is_some() {
                    let _ = reply_close_frame(&mut sink).await;
                    break Err("WSS heartbeat pong timeout".to_string());
                }
                if sink.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break Err("WSS ping failed".to_string());
                }
                awaiting_pong_since = Some(Instant::now());
            }
            _ = sweep_interval.tick() => {
                if let Some(since) = awaiting_pong_since
                    && since.elapsed() >= pong_timeout
                {
                    let _ = reply_close_frame(&mut sink).await;
                    break Err("WSS heartbeat pong timeout".to_string());
                }
                let now = Instant::now();
                let expired: Vec<String> = pending
                    .iter()
                    .filter(|(_, p)| now >= p.deadline)
                    .map(|(k, _)| k.clone())
                    .collect();
                for id in expired {
                    if let Some(p) = pending.remove(&id) {
                        let _ = p.tx.send(Err(RpcError::transport(
                            "TIMEOUT",
                            "REQUEST_TIMEOUT",
                            json!({ "method": p.method }),
                        )));
                    }
                }
            }
        }
    };

    for (_, p) in pending.drain() {
        let _ = p.tx.send(Err(RpcError::transport(
            "DISCONNECTED",
            "WSS_DISCONNECTED",
            Value::Null,
        )));
    }
    result
}

fn parse_ws_text(text: &str) -> Option<Value> {
    serde_json::from_str::<Value>(text).ok()
}

async fn reply_close_frame<S, E>(sink: &mut S) -> bool
where
    S: futures_util::Sink<tokio_tungstenite::tungstenite::Message, Error = E> + Unpin,
{
    use tokio_tungstenite::tungstenite::Message;
    sink.send(Message::Close(None)).await.is_ok()
}

pub(in crate::rpc) fn handle_ws_value(
    shared: &Arc<WsShared>,
    v: &Value,
    pending: &mut HashMap<String, PendingEntry>,
) {
    match parse_incoming_frame(v) {
        Some(IncomingFrame::Response { id, outcome }) => {
            if let Some(p) = pending.remove(&id) {
                let _ = p.tx.send(outcome);
            }
        }
        Some(IncomingFrame::Push { channel, data }) => {
            (shared.on_push)(channel, data);
        }
        None => {}
    }
}
