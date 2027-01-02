mod omp_session;
use omp_session::*;
mod rpc_io;
use rpc_io::*;
mod acp;
mod acp_session;
mod acp_updates;
mod omp;
#[cfg(test)]
mod tests;

use acp::*;
pub use acp_session::*;
pub(crate) use acp_updates::*;
pub(crate) use omp::*;

use crate::attachments::{ResolvedAttachment, format_context_attachments_for_text};
use crate::tail_buffer::TailBuffer;
use crate::types::{RpcError, RpcResult, new_id, now_ms};
use base64::Engine;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncWrite, BufReader};
use tokio::process::Command;
use tokio::sync::{Mutex, mpsc, oneshot};

pub(super) const TOOL_PREVIEW_MAX_CHARS: usize = 4000;

#[derive(Debug, Clone)]
pub enum AgentEvent {
    TextDelta(String),
    ThoughtDelta(String),
    AssistantMessage {
        text: String,
        tokens: i64,
        cost_usd: f64,
    },
    Usage {
        input_tokens: i64,
        output_tokens: i64,
        reasoning_tokens: i64,
        cache_read_tokens: i64,
        cache_write_tokens: i64,
        total_tokens: i64,
        cost_usd: Option<f64>,
        cost_known: bool,
        context_used: Option<i64>,
        context_size: Option<i64>,
    },
    ToolStart {
        id: String,
        name: String,
        args: Value,
    },
    ToolEnd {
        id: String,
        name: String,
        is_error: bool,
        preview: String,
    },
    PlanUpdated {
        items: Value,
    },
    UiRequest {
        id: String,
        method: String,
        params: Value,
    },
    TurnSettled {
        status: String,
        error: Option<String>,
        prompt_id: Option<String>,
    },
    SystemNotice {
        kind: String,
        message: String,
        metadata: Value,
    },
    Exited {
        code: i64,
        stderr_tail: String,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AcpPromptCapabilities {
    pub image: bool,
    pub embedded_context: bool,
}

pub enum DriverCmd {
    Prompt {
        id: String,
        text: String,
        attachments: Vec<ResolvedAttachment>,
        reply: oneshot::Sender<RpcResult<Value>>,
    },
    Steer {
        text: String,
        attachments: Vec<ResolvedAttachment>,
        reply: oneshot::Sender<RpcResult<bool>>,
    },
    Interrupt {
        reply: oneshot::Sender<RpcResult<()>>,
    },
    ReplyUi {
        id: String,
        payload: Value,
    },
    ReplyAcp {
        id: Value,
        result: Value,
    },
    ReplyAcpError {
        id: Value,
        code: i64,
        message: String,
    },
    Close,
}

pub struct DriverHandle {
    pub tx: mpsc::UnboundedSender<DriverCmd>,
    pub events: mpsc::UnboundedReceiver<AgentEvent>,
    pub pgid: i32,
    pub thread_id: String,
    pub driver_kind: String,
    pub closing: Arc<AtomicBool>,
}

impl DriverHandle {
    pub async fn prompt(&self, id: &str, text: &str) -> RpcResult<Value> {
        self.prompt_with_attachments(id, text, Vec::new()).await
    }

    pub async fn prompt_with_attachments(
        &self,
        id: &str,
        text: &str,
        attachments: Vec<ResolvedAttachment>,
    ) -> RpcResult<Value> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .send(DriverCmd::Prompt {
                id: id.to_string(),
                text: text.to_string(),
                attachments,
                reply: tx,
            })
            .map_err(|_| RpcError::new("DRIVER_EXITED", "agent driver is closed"))?;
        tokio::time::timeout(std::time::Duration::from_secs(60), rx)
            .await
            .map_err(|_| RpcError::new("TIMEOUT", "prompt rpc ack timed out"))?
            .map_err(|_| RpcError::new("DRIVER_EXITED", "prompt reply dropped"))?
    }

    pub fn cmd_sender(&self) -> mpsc::UnboundedSender<DriverCmd> {
        self.tx.clone()
    }

    pub async fn send_steer_via_tx(
        cmd_tx: &mpsc::UnboundedSender<DriverCmd>,
        text: &str,
        attachments: Vec<ResolvedAttachment>,
    ) -> RpcResult<bool> {
        let (tx, rx) = oneshot::channel();
        cmd_tx
            .send(DriverCmd::Steer {
                text: text.to_string(),
                attachments,
                reply: tx,
            })
            .map_err(|_| RpcError::new("DRIVER_EXITED", "agent driver is closed"))?;
        tokio::time::timeout(std::time::Duration::from_secs(10), rx)
            .await
            .map_err(|_| RpcError::new("TIMEOUT", "steer rpc timed out"))?
            .map_err(|_| RpcError::new("DRIVER_EXITED", "steer reply dropped"))?
    }

    pub async fn steer(&self, text: &str) -> RpcResult<bool> {
        self.steer_with_attachments(text, Vec::new()).await
    }

    pub async fn steer_with_attachments(
        &self,
        text: &str,
        attachments: Vec<ResolvedAttachment>,
    ) -> RpcResult<bool> {
        Self::send_steer_via_tx(&self.tx, text, attachments).await
    }

    pub async fn interrupt(&self) -> RpcResult<()> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .send(DriverCmd::Interrupt { reply: tx })
            .map_err(|_| RpcError::new("DRIVER_EXITED", "agent driver is closed"))?;
        let _ = tokio::time::timeout(std::time::Duration::from_secs(8), rx).await;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn reply_acp(&self, id: Value, result: Value) {
        let _ = self.tx.send(DriverCmd::ReplyAcp { id, result });
    }

    pub(crate) fn ui_responder(&self) -> UiResponder {
        UiResponder {
            tx: self.tx.clone(),
        }
    }

    pub fn close(&self) {
        self.closing.store(true, Ordering::SeqCst);
        let _ = self.tx.send(DriverCmd::Close);
        #[cfg(unix)]
        if self.pgid > 0 {
            kill_process_group(self.pgid, libc::SIGTERM);
        }
    }
}

#[derive(Clone)]
pub struct UiResponder {
    pub tx: mpsc::UnboundedSender<DriverCmd>,
}

impl UiResponder {
    pub(crate) fn reply_ui(&self, id: &str, payload: Value) {
        let _ = self.tx.send(DriverCmd::ReplyUi {
            id: id.to_string(),
            payload,
        });
    }

    pub(crate) fn reply_acp(&self, id: Value, result: Value) {
        let _ = self.tx.send(DriverCmd::ReplyAcp { id, result });
    }

    pub(crate) fn reply_acp_error(&self, id: Value, code: i64, message: &str) {
        let _ = self.tx.send(DriverCmd::ReplyAcpError {
            id,
            code,
            message: message.to_string(),
        });
    }
}

pub use workstation_application::driver_policy::{
    ALLOWED_ACP_BINARIES, has_sensitive_dir_component, is_allowlisted_driver_kind,
};

pub fn validate_driver_binary(
    driver_kind: &str,
    command: Option<&str>,
    server_default_omp: Option<&str>,
    allow_custom_binary: bool,
) -> RpcResult<()> {
    let extra_raw = std::env::var("WORKSTATION_ALLOWED_ACP_BINS").unwrap_or_default();
    let extra_allowed: Vec<&str> = extra_raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    validate_driver_binary_with(
        driver_kind,
        command,
        server_default_omp,
        allow_custom_binary,
        &extra_allowed,
    )
}

pub(crate) fn validate_driver_binary_with(
    driver_kind: &str,
    command: Option<&str>,
    server_default_omp: Option<&str>,
    allow_custom_binary: bool,
    extra_allowed_acp_bins: &[&str],
) -> RpcResult<()> {
    workstation_application::driver_policy::validate_driver_binary_policy(
        driver_kind,
        command,
        server_default_omp,
        allow_custom_binary,
        extra_allowed_acp_bins,
    )
    .map_err(|err| match err {
        workstation_application::DriverPolicyError::Invalid(msg) => RpcError::invalid(msg),
        workstation_application::DriverPolicyError::Forbidden { reason, message } => {
            RpcError::forbidden(message).with_reason(reason)
        }
    })
}

pub struct SpawnDriverSpec {
    pub driver_kind: String,
    pub cwd: String,
    pub session_dir: String,
    pub resume_thread_id: Option<String>,
    pub model: Option<String>,
    pub thinking_level: Option<String>,
    pub autonomy_profile: String,
    pub budget_usd: Option<f64>,
    pub max_time: Option<String>,
    pub driver_command: Option<String>,
    pub env_extra: HashMap<String, String>,
    pub allow_custom_binary: bool,
    pub server_default_omp: Option<String>,
    pub mcp_servers: Vec<Value>,
}

pub(super) fn sanitize_env(extra: &HashMap<String, String>) -> Vec<(String, String)> {
    sanitize_env_from(std::env::vars(), extra)
}

pub(crate) fn sanitize_env_from<I, K, V>(
    base_vars: I,
    extra: &HashMap<String, String>,
) -> Vec<(String, String)>
where
    I: IntoIterator<Item = (K, V)>,
    K: Into<String>,
    V: Into<String>,
{
    workstation_application::driver_policy::sanitize_driver_env(base_vars, extra)
}

pub(super) fn make_command(
    program: &str,
    args: &[String],
    cwd: &Path,
    extra_env: &HashMap<String, String>,
) -> Command {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(cwd)
        .env_clear()
        .envs(sanitize_env(extra_env))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    {
        cmd.process_group(0);
    }
    cmd
}

pub(super) struct ChunkReassembler {
    chunk_id: String,
    count: usize,
    next: usize,
    bytes: Vec<u8>,
    byte_length: usize,
}

impl ChunkReassembler {
    fn new() -> Self {
        Self {
            chunk_id: String::new(),
            count: 0,
            next: 0,
            bytes: Vec::new(),
            byte_length: 0,
        }
    }
    fn push(&mut self, f: &Value) -> Option<Value> {
        if f.get("type").and_then(Value::as_str) != Some("rpc_chunk") {
            self.reset();
            return Some(f.clone());
        }
        let cid = f.get("chunkId")?.as_str()?.to_string();
        let idx = f.get("index")?.as_u64()? as usize;
        let cnt = f.get("count")?.as_u64()? as usize;
        let bl = f.get("byteLength")?.as_u64()? as usize;
        let data = f.get("data")?.as_str()?;
        if !(2..=512).contains(&cnt) || bl > 64 * 1024 * 1024 {
            self.reset();
            return None;
        }
        if self.count == 0 {
            if idx != 0 {
                self.reset();
                return None;
            }
            self.chunk_id = cid.clone();
            self.count = cnt;
            self.byte_length = bl;
            self.bytes = Vec::with_capacity(bl.min(4 * 1024 * 1024));
            self.next = 0;
        }
        if self.chunk_id != cid || cnt != self.count || idx != self.next {
            self.reset();
            return None;
        }
        if let Ok(dec) = base64::engine::general_purpose::STANDARD.decode(data) {
            self.bytes.extend_from_slice(&dec);
        }
        self.next += 1;
        if self.next == self.count {
            let assembled = std::mem::take(&mut self.bytes);
            self.reset();
            if assembled.len() == bl
                && let Ok(v) = serde_json::from_slice::<Value>(&assembled)
            {
                return Some(v);
            }
        }
        None
    }
    fn reset(&mut self) {
        self.chunk_id.clear();
        self.count = 0;
        self.next = 0;
        self.bytes.clear();
        self.byte_length = 0;
    }
}

pub(super) fn extract_assistant_text(msg: &Value) -> (String, i64) {
    workstation_application::driver_policy::extract_assistant_text(msg)
}

pub async fn spawn_driver(spec: &SpawnDriverSpec, home: &Path) -> RpcResult<DriverHandle> {
    if spec.driver_kind == "omp-rpc" {
        spawn_omp(spec, home).await
    } else {
        spawn_acp(spec).await
    }
}
pub fn read_workspace_file(root_cwd: &str, req_path: &str) -> Result<String, String> {
    let base =
        std::fs::canonicalize(root_cwd).map_err(|e| format!("invalid workspace cwd: {}", e))?;
    let canon = std::fs::canonicalize(req_path)
        .map_err(|e| format!("cannot resolve path '{}': {}", req_path, e))?;
    if !canon.starts_with(&base) {
        return Err(format!(
            "read outside workspace root denied: {}",
            canon.display()
        ));
    }
    if has_sensitive_dir_component(&canon) {
        return Err("reading sensitive credential directories is forbidden".into());
    }
    let meta = std::fs::metadata(&canon).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("not a regular file".into());
    }
    if meta.len() > 8 * 1024 * 1024 {
        return Err("file exceeds 8MB read limit".into());
    }
    std::fs::read_to_string(&canon).map_err(|e| e.to_string())
}

pub fn resolve_write_path_in_workspace(root_cwd: &str, req_path: &str) -> Result<PathBuf, String> {
    let base =
        std::fs::canonicalize(root_cwd).map_err(|e| format!("invalid workspace cwd: {}", e))?;
    let raw = PathBuf::from(req_path);
    let target = if raw.is_absolute() {
        raw
    } else {
        base.join(&raw)
    };
    let resolved = if target.symlink_metadata().is_ok() {
        std::fs::canonicalize(&target).map_err(|e| format!("cannot resolve target: {}", e))?
    } else {
        let fname = target
            .file_name()
            .ok_or_else(|| "invalid target file name".to_string())?;
        let parent = target.parent().unwrap_or(&base);
        let pcanon = std::fs::canonicalize(parent)
            .map_err(|e| format!("cannot resolve parent dir: {}", e))?;
        pcanon.join(fname)
    };
    if !resolved.starts_with(&base) {
        return Err(format!(
            "write outside workspace root denied: {}",
            resolved.display()
        ));
    }
    if has_sensitive_dir_component(&resolved) {
        return Err("writing to sensitive credential directories is forbidden".into());
    }
    Ok(resolved)
}

#[cfg(unix)]
pub(super) fn kill_process_group(pgid: i32, sig: i32) {
    unsafe {
        libc::kill(-pgid, sig);
    }
}
