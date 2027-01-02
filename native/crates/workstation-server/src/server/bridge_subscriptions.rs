use super::ConnAuth;
use super::transport::SubSpec;
use crate::AppState;
use crate::types::{EventEnvelope, RpcError, RpcResult};
use parking_lot::Mutex as StdMutex;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{mpsc, watch};

pub(super) type SubMap = Arc<StdMutex<HashMap<String, SubSpec>>>;
pub(super) type SubMembership<'a> = (&'a SubMap, &'a str);

pub(super) fn event_envelope_to_json(ev: &EventEnvelope) -> Value {
    json!({
        "seq": ev.seq,
        "taskSeq": ev.task_seq,
        "taskId": ev.task_id,
        "runId": ev.run_id,
        "type": ev.kind,
        "kind": ev.kind,
        "eventType": ev.kind,
        "ts": ev.ts,
        "payload": ev.payload
    })
}

pub(super) async fn send_cancellable(
    tx: &mpsc::Sender<Value>,
    frame: Value,
    stop_rx: &mut watch::Receiver<bool>,
) -> bool {
    if *stop_rx.borrow() {
        return false;
    }
    tokio::select! {
        _ = crate::wait_for_true(stop_rx) => false,
        res = tx.send(frame) => res.is_ok(),
    }
}

pub(super) struct BridgeSubscriptionCoordinator;

mod catchup;
mod lifecycle;

impl BridgeSubscriptionCoordinator {
    pub(super) async fn handle_bridge_local(
        state: &Arc<AppState>,
        subs: &SubMap,
        out_tx: &mpsc::Sender<Value>,
        stop_rx: &mut watch::Receiver<bool>,
        method: &str,
        params: Value,
        auth: &ConnAuth,
    ) -> RpcResult<Value> {
        match method {
            "bridge.ping" | "bridge.status" => {
                Ok(json!({ "ok": true, "connected": true, "subscriptions": subs.lock().len() }))
            }
            "bridge.subscribe" => Self::subscribe(state, subs, out_tx, stop_rx, params, auth).await,
            "bridge.unsubscribe"
            | "subscription.unsubscribe"
            | "rpc.unsubscribe"
            | "unsubscribe" => Ok(Self::unsubscribe(subs, &params)),
            "bridge.resync" => Ok(json!({ "ok": true, "resynced": 0 })),
            _ => Err(RpcError::new(
                "METHOD_NOT_FOUND",
                format!("unknown bridge method {}", method),
            )),
        }
    }
}
