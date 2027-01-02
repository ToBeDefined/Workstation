use super::lifecycle::run_ws_lifecycle;
use super::url::derive_dpop_htu;
use super::{WsCmd, WsShared};
use crate::rpc::{
    DPoPKey, LifecycleCallback, PushCallback, RpcError, RpcTransport, WsHeartbeatConfig,
};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

pub struct WsClient {
    pub(in crate::rpc) shared: Arc<WsShared>,
}

impl WsClient {
    pub fn validate_url(raw_url: &str) -> Result<(String, String), RpcError> {
        if !(raw_url.starts_with("wss://") || raw_url.starts_with("ws://")) {
            return Err(RpcError::transport(
                "INVALID_URL",
                "INVALID_WS_SCHEME",
                Value::Null,
            ));
        }
        let mut url = raw_url.trim_end_matches('/').to_string();
        if url.matches('/').count() == 2 {
            url.push_str("/workstation");
        }
        let htu = derive_dpop_htu(&url)
            .ok_or_else(|| RpcError::transport("INVALID_URL", "INVALID_DPOP_HTU", Value::Null))?;
        Ok((url, htu))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_with_lifecycle(
        raw_url: &str,
        token: &str,
        dpop: Arc<DPoPKey>,
        ca_pem: Option<Vec<u8>>,
        insecure: bool,
        on_lifecycle: LifecycleCallback,
        on_push: PushCallback,
    ) -> Result<Arc<Self>, RpcError> {
        Self::new_with_lifecycle_and_heartbeat(
            raw_url,
            token,
            dpop,
            ca_pem,
            insecure,
            WsHeartbeatConfig::default(),
            on_lifecycle,
            on_push,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_with_lifecycle_and_heartbeat(
        raw_url: &str,
        token: &str,
        dpop: Arc<DPoPKey>,
        ca_pem: Option<Vec<u8>>,
        insecure: bool,
        heartbeat: WsHeartbeatConfig,
        on_lifecycle: LifecycleCallback,
        on_push: PushCallback,
    ) -> Result<Arc<Self>, RpcError> {
        let (url, htu) = Self::validate_url(raw_url)?;
        let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let shared = Arc::new(WsShared {
            url,
            htu,
            ca_pem,
            insecure,
            heartbeat,
            token: Mutex::new(token.to_string()),
            dpop,
            seq: AtomicU64::new(1),
            connected: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            last_error: Mutex::new(String::new()),
            scopes: Mutex::new(Vec::new()),
            cmd_tx,
            on_lifecycle,
            on_push,
        });

        let thread_shared = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("workstation-wss-actor".into())
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("build wss tokio runtime");
                rt.block_on(run_ws_lifecycle(thread_shared, cmd_rx));
            })
            .map_err(|e| RpcError::new("THREAD_SPAWN", e.to_string()))?;

        Ok(Arc::new(Self { shared }))
    }

    pub(in crate::rpc) fn step_up_impl(
        &self,
        totp_code: &str,
        jwk: Value,
    ) -> Result<Vec<String>, RpcError> {
        let res = self.call(
            "auth.stepUp",
            json!({ "totpCode": totp_code, "jwk": jwk }),
            Duration::from_secs(15),
        )?;
        let token = res
            .get("token")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if token.is_empty() {
            return Err(RpcError::transport(
                "STEP_UP_FAILED",
                "EMPTY_STEP_UP_TOKEN",
                Value::Null,
            ));
        }
        self.set_token(&token);
        self.relogin_with_token(&token)
    }

    fn relogin_with_token(&self, token: &str) -> Result<Vec<String>, RpcError> {
        let proof = self.shared.dpop.proof("WS", &self.shared.htu);
        let v = self.call(
            "auth.login",
            json!({ "token": token, "dpop": proof, "htu": self.shared.htu }),
            Duration::from_secs(10),
        )?;
        let scopes: Vec<String> = v
            .get("scopes")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        *self.shared.scopes.lock().unwrap() = scopes.clone();
        Ok(scopes)
    }
}

impl WsClient {
    pub fn close(&self) {
        self.close_transport();
    }

    fn close_transport(&self) {
        if self.shared.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        self.shared.connected.store(false, Ordering::SeqCst);
        let _ = self.shared.cmd_tx.send(WsCmd::Close);
    }
}

impl Drop for WsClient {
    fn drop(&mut self) {
        self.close_transport();
    }
}

impl RpcTransport for WsClient {
    fn call(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, RpcError> {
        if self.shared.closed.load(Ordering::SeqCst) {
            return Err(RpcError::transport("CLOSED", "CLIENT_CLOSED", Value::Null));
        }
        let id = format!("wss-{}", self.shared.seq.fetch_add(1, Ordering::SeqCst));
        let (tx, rx) = mpsc::channel();
        self.shared
            .cmd_tx
            .send(WsCmd::Call {
                id,
                method: method.to_string(),
                params,
                timeout,
                reply: tx,
            })
            .map_err(|_| RpcError::transport("CLOSED", "WSS_WORKER_EXITED", Value::Null))?;
        rx.recv_timeout(timeout + Duration::from_secs(2))
            .unwrap_or_else(|_| {
                Err(RpcError::transport(
                    "TIMEOUT",
                    "WSS_TIMEOUT_OR_DISCONNECTED",
                    json!({ "method": method }),
                ))
            })
    }

    fn is_connected(&self) -> bool {
        self.shared.connected.load(Ordering::SeqCst)
    }

    fn kind_label(&self) -> String {
        crate::ui_copy::transport_kind_label("wss").to_string()
    }

    fn endpoint_label(&self) -> String {
        self.shared.url.clone()
    }

    fn scopes(&self) -> Vec<String> {
        self.shared.scopes.lock().unwrap().clone()
    }

    fn set_token(&self, token: &str) {
        *self.shared.token.lock().unwrap() = token.to_string();
    }

    fn step_up(&self, totp_code: &str, jwk: Value) -> Result<Vec<String>, RpcError> {
        self.step_up_impl(totp_code, jwk)
    }

    fn last_error(&self) -> Option<String> {
        let e = self.shared.last_error.lock().unwrap().clone();
        if e.is_empty() { None } else { Some(e) }
    }

    fn close(&self) {
        self.close_transport();
    }
}
