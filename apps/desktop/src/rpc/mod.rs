#[cfg(test)]
mod tests;
mod uds;
mod wss;

pub use uds::UdsClient;
pub use wss::WsClient;

use crate::dpop::DPoPKey;
#[cfg(test)]
use futures_util::{SinkExt, StreamExt};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

pub const MAX_LINE_BYTES: usize = 64 * 1024 * 1024;

pub type PushCallback = Arc<dyn Fn(String, Value) + Send + Sync>;
pub type LifecycleCallback = Arc<dyn Fn(ConnectionEvent) + Send + Sync>;

pub use workstation_desktop_core::ConnectionEvent;

#[derive(Debug, Clone, Copy)]
pub struct WsHeartbeatConfig {
    pub ping_interval: Duration,
    pub pong_timeout: Duration,
}

impl Default for WsHeartbeatConfig {
    fn default() -> Self {
        Self {
            ping_interval: Duration::from_secs(25),
            pong_timeout: Duration::from_secs(10),
        }
    }
}

/// Redact raw bearer tokens, JWT-like strings, and private key markers from UI-facing connection errors.
pub fn sanitize_connection_error(raw: &str, token: &str) -> String {
    let mut out = raw.to_string();
    let trimmed_tok = token.trim();
    if !trimmed_tok.is_empty() && out.contains(trimmed_tok) {
        out = out.replace(trimmed_tok, "[REDACTED]");
    }
    if out.contains("-----BEGIN") && out.contains("PRIVATE KEY") {
        return "TLS_KEY_CONFIG_ERROR".to_string();
    }
    // Redact `Bearer <secret>` or `"token":"<secret>"` patterns if any appear.
    for prefix in ["Bearer ", "bearer ", "\"token\":\""] {
        while let Some(pos) = out.find(prefix) {
            let start = pos + prefix.len();
            let rest = &out[start..];
            let end_rel = rest
                .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | '}' | ')'))
                .unwrap_or(rest.len());
            if rest[..end_rel].starts_with("[REDACTED]") {
                break;
            }
            if end_rel == 0 {
                break;
            }
            out.replace_range(start..start + end_rel, "[REDACTED]");
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct RpcError {
    pub code: String,
    pub domain_code: String,
    pub message: String,
    pub reason_code: String,
    pub retryable: bool,
    pub details: Box<serde_json::Value>,
}

impl RpcError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            domain_code: String::new(),
            message: message.into(),
            reason_code: String::new(),
            retryable: false,
            details: Box::new(serde_json::Value::Null),
        }
    }

    pub fn transport(code: &str, reason_code: &str, details: Value) -> Self {
        Self {
            code: code.to_string(),
            domain_code: String::new(),
            message: String::new(),
            reason_code: reason_code.to_string(),
            retryable: false,
            details: Box::new(details),
        }
    }

    pub fn from_wire(v: &Value) -> Self {
        Self {
            code: v
                .get("code")
                .and_then(Value::as_str)
                .unwrap_or("REMOTE_ERROR")
                .to_string(),
            domain_code: v
                .get("domainCode")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            message: v
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_else(|| {
                    v.get("code")
                        .and_then(Value::as_str)
                        .unwrap_or("UNKNOWN_ERROR")
                })
                .to_string(),
            reason_code: v
                .get("reasonCode")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            retryable: v.get("retryable").and_then(Value::as_bool).unwrap_or(false),
            details: Box::new(v.get("details").cloned().unwrap_or(Value::Null)),
        }
    }

    pub fn is_generic_disconnect(&self) -> bool {
        matches!(
            self.code.as_str(),
            "BRIDGE_UNAVAILABLE" | "CLOSED" | "DISCONNECTED" | "BRIDGE_EXIT"
        )
    }
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", crate::ui_copy::format_rpc_error(self))
    }
}

impl std::error::Error for RpcError {}

pub trait RpcTransport: Send + Sync {
    fn call(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, RpcError>;
    fn is_connected(&self) -> bool;
    fn kind_label(&self) -> String;
    fn endpoint_label(&self) -> String;
    fn scopes(&self) -> Vec<String> {
        Vec::new()
    }
    fn set_token(&self, _token: &str) {}
    fn step_up(&self, _totp_code: &str, _jwk: Value) -> Result<Vec<String>, RpcError> {
        Ok(Vec::new())
    }
    fn last_error(&self) -> Option<String> {
        None
    }
    fn close(&self);
}

pub fn call_typed<T: DeserializeOwned>(
    transport: &dyn RpcTransport,
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<T, RpcError> {
    let v = transport.call(method, params, timeout)?;
    serde_json::from_value(v).map_err(|e| {
        RpcError::transport(
            "DECODE_ERROR",
            "RESPONSE_DECODE_FAILED",
            json!({ "method": method, "error": e.to_string() }),
        )
    })
}

pub fn fetch_capabilities(
    transport: &dyn RpcTransport,
    timeout: Duration,
) -> Result<workstation_protocol::CapabilityManifest, RpcError> {
    call_typed(transport, "system.capabilities", json!({}), timeout)
}

#[derive(Debug)]
pub(super) enum IncomingFrame {
    Response {
        id: String,
        outcome: Result<Value, RpcError>,
    },
    Push {
        channel: String,
        data: Value,
    },
}

pub(super) fn parse_incoming_frame(raw: &Value) -> Option<IncomingFrame> {
    let obj = raw.as_object()?;
    let id_opt = obj.get("id").and_then(|id| {
        id.as_str()
            .map(str::to_string)
            .or_else(|| id.as_i64().map(|n| n.to_string()))
    });
    let error_v = obj.get("error").filter(|v| !v.is_null());
    if let Some(id) = id_opt
        && (obj.contains_key("result") || error_v.is_some())
    {
        let outcome = if let Some(err_v) = error_v {
            Err(RpcError::from_wire(err_v))
        } else {
            Ok(obj.get("result").cloned().unwrap_or(Value::Null))
        };
        return Some(IncomingFrame::Response { id, outcome });
    }
    let channel = obj
        .get("channel")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if !channel.is_empty() || obj.get("type").and_then(Value::as_str) == Some("push") {
        let data = obj.get("data").cloned().unwrap_or_else(|| json!({}));
        return Some(IncomingFrame::Push { channel, data });
    }
    None
}
