use super::session::run_ws_session;
use super::{WsCmd, WsShared};
use crate::rpc::{ConnectionEvent, RpcError, sanitize_connection_error};
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

pub(super) async fn run_ws_lifecycle(
    shared: Arc<WsShared>,
    mut cmd_rx: tokio::sync::mpsc::UnboundedReceiver<WsCmd>,
) {
    let mut backoff = Duration::from_secs(1);
    while !shared.closed.load(Ordering::SeqCst) {
        if shared.is_connected_flag() {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(300)) => {}
                _ = wait_closed(&shared) => break,
            }
            continue;
        }
        if drain_cmd_fast(&mut cmd_rx, &shared) {
            break;
        }
        (shared.on_lifecycle)(ConnectionEvent::Connecting);
        let r = run_ws_session(&shared, &mut cmd_rx).await;
        let disconnect_reason = match r {
            Ok(()) => {
                backoff = Duration::from_secs(1);
                None
            }
            Err(raw_err) => {
                let token = shared.token.lock().unwrap().clone();
                let err = sanitize_connection_error(&raw_err, &token);
                if !shared.closed.load(Ordering::SeqCst) {
                    *shared.last_error.lock().unwrap() = err.clone();
                    (shared.on_lifecycle)(ConnectionEvent::Failed { error: err.clone() });
                }
                backoff = (backoff * 2).min(Duration::from_secs(10));
                Some(err)
            }
        };
        if shared.connected.swap(false, Ordering::SeqCst) && !shared.closed.load(Ordering::SeqCst) {
            (shared.on_lifecycle)(ConnectionEvent::Disconnected {
                reason: disconnect_reason,
            });
        }
        if shared.closed.load(Ordering::SeqCst) {
            break;
        }
        let sleep = tokio::time::sleep(backoff);
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                _ = &mut sleep => break,
                cmd = cmd_rx.recv() => {
                    match cmd {
                        Some(WsCmd::Call { reply, method, .. }) => {
                            let _ = reply.send(Err(RpcError::transport(
                                "BRIDGE_UNAVAILABLE",
                                "WSS_RECONNECTING",
                                json!({ "method": method }),
                            )));
                        }
                        Some(WsCmd::Close) | None => {
                            drain_cmd_fast(&mut cmd_rx, &shared);
                            return;
                        }
                    }
                }
                _ = wait_closed(&shared) => {
                    drain_cmd_fast(&mut cmd_rx, &shared);
                    return;
                }
            }
        }
    }
    drain_cmd_fast(&mut cmd_rx, &shared);
}

pub(super) async fn wait_closed(shared: &WsShared) {
    while !shared.closed.load(Ordering::SeqCst) {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn drain_cmd_fast(
    cmd_rx: &mut tokio::sync::mpsc::UnboundedReceiver<WsCmd>,
    shared: &WsShared,
) -> bool {
    while let Ok(cmd) = cmd_rx.try_recv() {
        match cmd {
            WsCmd::Call { reply, method, .. } => {
                let (code, reason) = if shared.closed.load(Ordering::SeqCst) {
                    ("CLOSED", "CLIENT_CLOSED")
                } else {
                    ("BRIDGE_UNAVAILABLE", "WSS_NOT_AUTHENTICATED")
                };
                let _ = reply.send(Err(RpcError::transport(
                    code,
                    reason,
                    json!({ "method": method }),
                )));
            }
            WsCmd::Close => return true,
        }
    }
    false
}
