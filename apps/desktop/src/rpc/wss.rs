mod client;
mod lifecycle;
mod session;
mod tls;
mod url;

pub use client::WsClient;

#[cfg(test)]
pub(super) use session::{
    PendingEntry, handle_ws_value, run_authenticated_session,
    run_authenticated_session_with_auth_timeout,
};
#[cfg(test)]
pub(super) use tls::build_tls_connector;
#[cfg(test)]
pub(super) use url::derive_dpop_htu;

use crate::rpc::{DPoPKey, LifecycleCallback, PushCallback, RpcError, WsHeartbeatConfig};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

pub(super) enum WsCmd {
    Call {
        id: String,
        method: String,
        params: Value,
        timeout: Duration,
        reply: mpsc::Sender<Result<Value, RpcError>>,
    },
    Close,
}

pub(super) struct WsShared {
    pub(super) url: String,
    pub(super) htu: String,
    pub(super) ca_pem: Option<Vec<u8>>,
    pub(super) insecure: bool,
    pub(super) heartbeat: WsHeartbeatConfig,
    pub(super) token: Mutex<String>,
    pub(super) dpop: Arc<DPoPKey>,
    pub(super) seq: AtomicU64,
    pub(super) connected: AtomicBool,
    pub(super) closed: AtomicBool,
    pub(super) last_error: Mutex<String>,
    pub(super) scopes: Mutex<Vec<String>>,
    pub(super) cmd_tx: tokio::sync::mpsc::UnboundedSender<WsCmd>,
    pub(super) on_lifecycle: LifecycleCallback,
    pub(super) on_push: PushCallback,
}

impl WsShared {
    pub(in crate::rpc::wss) fn is_connected_flag(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }
}
