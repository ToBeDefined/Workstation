use crate::types::RpcError;
use serde_json::{Map, Value, json};
use std::fmt::Write as _;
use std::path::Path;

pub const EXIT_USAGE: i32 = 2;
pub const EXIT_RPC: i32 = 3;
pub const EXIT_CONNECT: i32 = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliError {
    pub code: String,
    pub message: String,
    pub hint: String,
    pub reason_code: Option<String>,
    pub exit_code: i32,
}

impl CliError {
    pub fn bridge_unavailable(socket: &Path, err: &RpcError) -> Self {
        let code = if err.code.is_empty() {
            "BRIDGE_UNAVAILABLE".to_string()
        } else {
            err.code.clone()
        };
        let detail = err.message.trim();
        let message = if detail.contains(&socket.display().to_string()) {
            format!("Unable to connect to workstation-server ({}).", detail)
        } else {
            format!(
                "Unable to connect to workstation-server at {} ({}).",
                socket.display(),
                detail
            )
        };
        Self {
            code,
            message,
            hint: "Start the local daemon with `make install-local` or `bash scripts/run-demo.sh`, or pass `--socket <path>` to target a different socket.".to_string(),
            reason_code: err.reason_code.clone(),
            exit_code: EXIT_CONNECT,
        }
    }

    pub fn validation(
        code: impl Into<String>,
        message: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            hint: hint.into(),
            reason_code: None,
            exit_code: EXIT_USAGE,
        }
    }

    pub fn rpc(err: &RpcError) -> Self {
        let code = if err.code.is_empty() {
            "RPC_ERROR".to_string()
        } else {
            err.code.clone()
        };
        let hint = match code.as_str() {
            "NOT_FOUND" => {
                "Verify the ID exists (for example with `workstation list` or `workstation gate`)."
            }
            "FORBIDDEN" | "UNAUTHORIZED" => {
                "Check daemon permissions and ensure you are connecting to the local workstation-server socket."
            }
            "INVALID_INPUT" | "INVALID_PARAMS" => {
                "Check command arguments with `workstation <subcommand> --help`."
            }
            "TIMEOUT" => {
                "The daemon did not respond in time. Check `workstation doctor` and server logs."
            }
            "BRIDGE_EXIT" | "BRIDGE_UNAVAILABLE" => {
                "The connection to workstation-server closed. Restart with `make install-local` or `bash scripts/run-demo.sh`."
            }
            _ => {
                "Run `workstation doctor` to inspect daemon health or re-run with `--json` for full diagnostics."
            }
        };
        Self {
            code,
            message: err.message.clone(),
            hint: hint.to_string(),
            reason_code: err.reason_code.clone(),
            exit_code: EXIT_RPC,
        }
    }

    pub fn to_json_value(&self) -> Value {
        let mut obj = Map::new();
        obj.insert("ok".to_string(), Value::Bool(false));
        obj.insert("code".to_string(), Value::String(self.code.clone()));
        obj.insert("message".to_string(), Value::String(self.message.clone()));
        obj.insert("hint".to_string(), Value::String(self.hint.clone()));
        if let Some(reason) = &self.reason_code {
            obj.insert("reasonCode".to_string(), Value::String(reason.clone()));
        }
        Value::Object(obj)
    }
}

pub fn format_error(err: &CliError, json_mode: bool) -> String {
    if json_mode {
        serde_json::to_string(&err.to_json_value()).unwrap_or_else(|_| {
            json!({
                "ok": false,
                "code": err.code,
                "message": err.message,
                "hint": err.hint,
            })
            .to_string()
        })
    } else {
        let mut out = format!("Error [{}]: {}", err.code, err.message);
        if let Some(reason) = &err.reason_code
            && !reason.is_empty()
        {
            let _ = write!(out, " (reason: {})", reason);
        }
        if !err.hint.is_empty() {
            let _ = write!(out, "\nHint: {}", err.hint);
        }
        out
    }
}
