use serde::{Deserialize, Serialize};

pub const ALGORITHM_VERSION: &str = "rust-log-digest-1";

fn default_max_diagnostics() -> usize {
    100
}
fn default_max_failures() -> usize {
    100
}
fn default_tail_lines() -> usize {
    30
}
fn default_context_lines() -> usize {
    5
}
fn default_max_line_bytes() -> usize {
    16 * 1024
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DigestLimits {
    #[serde(default = "default_max_diagnostics", alias = "max_diagnostics")]
    pub max_diagnostics: usize,
    #[serde(default = "default_max_failures", alias = "max_failures")]
    pub max_failures: usize,
    #[serde(default = "default_tail_lines", alias = "tail_lines")]
    pub tail_lines: usize,
    #[serde(default = "default_context_lines", alias = "context_lines")]
    pub context_lines: usize,
    #[serde(default = "default_max_line_bytes", alias = "max_line_bytes")]
    pub max_line_bytes: usize,
}

impl Default for DigestLimits {
    fn default() -> Self {
        Self {
            max_diagnostics: default_max_diagnostics(),
            max_failures: default_max_failures(),
            tail_lines: default_tail_lines(),
            context_lines: default_context_lines(),
            max_line_bytes: default_max_line_bytes(),
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LogDiagnostic {
    pub severity: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LogFailure {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RootCauseGroup {
    pub signature: String,
    pub sample_message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ErrorContextWindow {
    pub before: Vec<String>,
    pub line: String,
    pub after: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogDigestResult {
    pub diagnostics: Vec<LogDiagnostic>,
    pub failures: Vec<LogFailure>,
    pub tail: Vec<String>,
    pub total_lines: u64,
    pub summary: String,
    pub signature_hash: String,
    pub algorithm_version: String,
    pub error_count: u64,
    pub warning_count: u64,
    pub root_causes: Vec<RootCauseGroup>,
    pub first_error_context: ErrorContextWindow,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exception_class: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_error_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_error_file_relative: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_stack_symbol: Option<String>,
    pub bytes_read: u64,
    pub io_error: Option<String>,
    pub extra_markers: Vec<String>,
}
