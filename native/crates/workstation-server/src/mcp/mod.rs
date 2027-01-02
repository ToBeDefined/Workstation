use crate::types::{RpcError, RpcResult, new_id, now_ms};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashSet};
use std::path::{Component, Path, PathBuf};

pub const MCP_REGISTRY_META_KEY: &str = "mcp.servers.v1";
pub const TASK_MCP_META_PREFIX: &str = "task.mcp.";
pub const REDACTED_SECRET: &str = "••••••••";
pub const MAX_PREVIEW_BYTES_PER_FILE: usize = 16 * 1024;
pub const MAX_TOTAL_PREVIEW_BYTES: usize = 128 * 1024;
pub const MAX_COMMAND_TEMPLATE_BYTES: usize = 16 * 1024;
const MAX_INSTRUCTION_SCAN_DEPTH: usize = 2;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct McpServerRecord {
    pub id: String,
    pub name: String,
    pub transport: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_root: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct McpServerView {
    pub id: String,
    pub name: String,
    pub transport: String,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_root: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    pub has_secrets: bool,
    pub secret_count: usize,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct McpServerSummary {
    pub id: String,
    pub name: String,
    pub transport: String,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_root: Option<String>,
    pub target: String,
    pub secret_count: usize,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct McpServerUpsertInput {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub transport: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub workspace_root: Option<String>,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InstructionFileEntry {
    pub relative_path: String,
    pub kind: String,
    pub size_bytes: u64,
    pub truncated: bool,
    pub preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SlashCommandEntry {
    pub name: String,
    pub command: String,
    pub description: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
}

impl McpServerRecord {
    pub fn redacted_view(&self) -> McpServerView {
        let env: BTreeMap<String, String> = self
            .env
            .keys()
            .map(|k| (k.clone(), REDACTED_SECRET.to_string()))
            .collect();
        let headers: BTreeMap<String, String> = self
            .headers
            .keys()
            .map(|k| (k.clone(), REDACTED_SECRET.to_string()))
            .collect();
        let secret_count = env.len() + headers.len();
        McpServerView {
            id: self.id.clone(),
            name: self.name.clone(),
            transport: self.transport.clone(),
            enabled: self.enabled,
            workspace_root: self.workspace_root.clone(),
            command: self.command.clone(),
            args: self.args.clone(),
            env,
            url: self.url.clone(),
            headers,
            has_secrets: secret_count > 0,
            secret_count,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }

    pub fn summary(&self, source: &str) -> McpServerSummary {
        let target = if self.transport == "stdio" {
            let cmd = self.command.as_deref().unwrap_or_default();
            if self.args.is_empty() {
                cmd.to_string()
            } else {
                format!("{} {}", cmd, self.args.join(" "))
            }
        } else {
            self.url.clone().unwrap_or_default()
        };
        McpServerSummary {
            id: self.id.clone(),
            name: self.name.clone(),
            transport: self.transport.clone(),
            enabled: self.enabled,
            workspace_root: self.workspace_root.clone(),
            target,
            secret_count: self.env.len() + self.headers.len(),
            source: source.to_string(),
        }
    }

    pub fn matches_workspace(&self, effective_cwd: &str) -> bool {
        let Some(ws) = self
            .workspace_root
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return true;
        };
        let cwd_trim = effective_cwd.trim();
        if cwd_trim.is_empty() {
            return false;
        }
        let ws_canon = std::fs::canonicalize(ws).unwrap_or_else(|_| PathBuf::from(ws));
        let cwd_canon = std::fs::canonicalize(cwd_trim).unwrap_or_else(|_| PathBuf::from(cwd_trim));
        cwd_canon == ws_canon || cwd_canon.starts_with(&ws_canon)
    }

    /// Convert to Agent Client Protocol v1 `mcpServers` wire entry.
    pub fn to_acp_v1_wire(&self) -> Value {
        match self.transport.as_str() {
            "stdio" => {
                let env: Vec<Value> = self
                    .env
                    .iter()
                    .map(|(k, v)| json!({ "name": k, "value": v }))
                    .collect();
                json!({
                    "name": self.name,
                    "command": self.command.as_deref().unwrap_or_default(),
                    "args": self.args,
                    "env": env,
                })
            }
            "http" | "sse" => {
                let headers: Vec<Value> = self
                    .headers
                    .iter()
                    .map(|(k, v)| json!({ "name": k, "value": v }))
                    .collect();
                json!({
                    "type": self.transport,
                    "name": self.name,
                    "url": self.url.as_deref().unwrap_or_default(),
                    "headers": headers,
                })
            }
            other => json!({
                "type": other,
                "name": self.name,
            }),
        }
    }
}

mod acp;
mod commands;
mod instructions;
mod validate;

pub use acp::{is_stdio_acp_entry, resolve_acp_mcp_servers, summarize_acp_entry};
pub use commands::{builtin_slash_commands, discover_commands};
pub use instructions::discover_instructions;
pub(in crate::mcp) use instructions::read_confined_file;
pub use validate::{normalize_transport, validate_and_build_record};

#[cfg(test)]
mod tests;
