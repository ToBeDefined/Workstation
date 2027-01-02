use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn new_id(prefix: &str) -> String {
    format!("{}_{}", prefix, uuid::Uuid::new_v4().simple())
}

pub use workstation_application::policy::{action_digest, canonical_json, sha256_hex};

pub use workstation_domain::model::truncate_chars;

pub use workstation_protocol::event::EventEnvelope;
pub use workstation_protocol::{
    ArchiveFilter, CapsuleInputs, CheckpointRecord, DecisionRecord, DeviceLease, DiffFileEntry,
    GateChoice, GateRecord, GateResolveRequest, HypothesisRecord, LaunchRequest, MissionSnapshot,
    MobileRunResult, MobileStepResult, OverviewSnapshot, PolicyRuleRecord, PoolSlot,
    PromptAttachment, QueuedSteerItem, RepoBranchInfo, RunRecord, TaskRecord, TaskSearchEventHit,
    TaskSearchResponse, TaskSearchTaskHit, VerificationRecord, WorkUnitRecord,
    WorkflowGraphSnapshot, WorkflowNodesSnapshot,
};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeEntry {
    pub path: String,
    pub repo_root: Option<String>,
    pub task_id: Option<String>,
    pub task_title: Option<String>,
    pub task_status: Option<String>,
    pub orphan: bool,
    pub exists: bool,
    pub dirty_count: i64,
    pub untracked_count: i64,
    pub ahead_of_repo_head: i64,
    pub clean: bool,
    pub branch: Option<String>,
    pub detached: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RepoCommitRequest {
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub repo_path: Option<String>,
    pub message: String,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub stage_all: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RepoCommitResponse {
    pub ok: bool,
    pub branch: String,
    pub commit_sha: String,
    pub short_sha: String,
    pub message: String,
    pub created_branch: bool,
    pub committed_files: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RepoPushRequest {
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub repo_path: Option<String>,
    #[serde(default)]
    pub remote: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub force: Option<bool>,
    #[serde(default)]
    pub force_with_lease: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RepoPushResponse {
    pub ok: bool,
    pub remote: String,
    pub branch: String,
    pub upstream: String,
    pub output: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RepoApplyToBaseRequest {
    #[serde(alias = "id")]
    pub task_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RepoApplyToBaseResponse {
    pub ok: bool,
    pub task_id: String,
    pub worktree_path: String,
    pub base_path: String,
    pub applied_files: Vec<String>,
    pub untracked_files: Vec<String>,
    pub additions: i64,
    pub deletions: i64,
    pub worktree_kept: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GithubCreateDraftPrRequest {
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub repo_path: Option<String>,
    pub source_branch: String,
    #[serde(default)]
    pub target_branch: Option<String>,
    pub title: String,
    #[serde(default, alias = "description")]
    pub body: Option<String>,
    #[serde(default)]
    pub draft: Option<bool>,
    #[serde(default)]
    pub auto_merge: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GithubCreateDraftPrResponse {
    pub number: Option<i64>,
    pub url: String,
    pub draft: bool,
    pub source_branch: String,
    pub target_branch: String,
    pub title: String,
    pub policy_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "camelCase")]
pub struct GithubPrItem {
    pub iid: i64,
    pub number: i64,
    pub title: String,
    pub state: String,
    pub source_branch: String,
    pub target_branch: String,
    pub web_url: String,
    pub author: String,
    pub draft: bool,
    pub description: String,
    pub head_sha: String,
    pub updated_at: String,
    pub ci_status: String,
    pub checks_passed: i64,
    pub checks_failed: i64,
    pub checks_pending: i64,
    pub checks_total: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GithubListPrsResponse {
    pub prs: Vec<GithubPrItem>,
    pub repo: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "camelCase")]
pub struct GithubPrCheckItem {
    pub name: String,
    pub status: String,
    pub raw_state: String,
    pub workflow: String,
    pub description: String,
    pub link: String,
    pub started_at: String,
    pub completed_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "camelCase")]
pub struct GithubPrChecksSummary {
    pub total: i64,
    pub passed: i64,
    pub failed: i64,
    pub pending: i64,
    pub ci_status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GithubPrChecksResponse {
    pub number: i64,
    pub checks: Vec<GithubPrCheckItem>,
    pub summary: GithubPrChecksSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "camelCase")]
pub struct GithubPrCommentItem {
    pub id: String,
    pub kind: String,
    pub author: String,
    pub body: String,
    pub path: Option<String>,
    pub line: Option<i64>,
    pub created_at: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GithubPrCommentsResponse {
    pub number: i64,
    pub comments: Vec<GithubPrCommentItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CapsulePreview {
    pub thread_id: String,
    pub from_driver: String,
    pub target_driver_kind: String,
    pub estimated_tokens: i64,
    pub omitted_count: i64,
    pub summary_markdown: String,
    pub capsule: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PromptSubmitRequest {
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub thread_id: Option<String>,
    pub text: String,
    #[serde(default = "default_auto")]
    pub mode: String,
    #[serde(default)]
    pub attachments: Vec<PromptAttachment>,
}

fn default_auto() -> String {
    "auto".into()
}

#[derive(Debug, Clone)]
pub struct RpcError {
    pub code: String,
    pub message: String,
    pub domain_code: Option<String>,
    pub reason_code: Option<String>,
    pub retryable: bool,
    pub http_status: u16,
    pub details: Option<Box<Value>>,
}

impl RpcError {
    pub fn new(code: &str, msg: impl std::fmt::Display) -> Self {
        Self {
            code: code.to_string(),
            message: msg.to_string(),
            domain_code: None,
            reason_code: None,
            retryable: false,
            http_status: 400,
            details: None,
        }
    }
    pub fn invalid(msg: impl std::fmt::Display) -> Self {
        Self::new("INVALID_INPUT", msg)
    }
    pub fn not_found(msg: impl std::fmt::Display) -> Self {
        let mut e = Self::new("NOT_FOUND", msg);
        e.http_status = 404;
        e
    }
    pub fn conflict(code: &str, msg: impl std::fmt::Display) -> Self {
        let mut e = Self::new(code, msg);
        e.http_status = 409;
        e.retryable = code == "WORKSPACE_BUSY";
        e
    }
    pub fn forbidden(msg: impl std::fmt::Display) -> Self {
        let mut e = Self::new("POLICY_DENIED", msg);
        e.http_status = 403;
        e
    }
    pub fn internal(msg: impl std::fmt::Display) -> Self {
        let mut e = Self::new("INTERNAL_ERROR", msg);
        e.http_status = 500;
        e.retryable = false;
        e
    }
    pub fn transient(code: &str, msg: impl std::fmt::Display) -> Self {
        let mut e = Self::new(code, msg);
        e.http_status = 503;
        e.retryable = true;
        e
    }
    pub fn from_domain(d: &workstation_domain::DomainError) -> Self {
        let w = workstation_protocol::WireErrorPayload::from_domain(d);
        Self {
            code: w.code,
            domain_code: Some(w.domain_code),
            message: w.message,
            reason_code: w.reason_code,
            retryable: w.retryable,
            http_status: d.http_status(),
            details: w.details.map(Box::new),
        }
    }
    pub(crate) fn with_reason(mut self, r: &str) -> Self {
        self.reason_code = Some(r.to_string());
        self
    }
    pub(crate) fn with_details(mut self, details: Value) -> Self {
        self.details = Some(Box::new(details));
        self
    }
    pub fn to_value(&self) -> Value {
        workstation_protocol::WireErrorPayload {
            code: self.code.clone(),
            domain_code: self
                .domain_code
                .clone()
                .unwrap_or_else(|| self.code.clone()),
            message: self.message.clone(),
            reason_code: self.reason_code.clone(),
            retryable: self.retryable,
            details: self.details.as_deref().cloned(),
        }
        .to_value()
    }
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for RpcError {}

impl From<workstation_domain::DomainError> for RpcError {
    fn from(d: workstation_domain::DomainError) -> Self {
        Self::from_domain(&d)
    }
}

impl From<workstation_application::AppError> for RpcError {
    fn from(a: workstation_application::AppError) -> Self {
        match a {
            workstation_application::AppError::Domain(d) => Self::from_domain(&d),
            workstation_application::AppError::Infra {
                code,
                message,
                retryable,
            } => match code.as_str() {
                "GATE_NOT_FOUND" => Self::not_found(message).with_reason("gate_not_found"),
                "POOL_EXHAUSTED" => {
                    Self::conflict("WORKSPACE_BUSY", message).with_reason("pool_exhausted")
                }
                "WORKSPACE_BUSY"
                | "GATE_ALREADY_RESOLVED"
                | "VERSION_CONFLICT"
                | "SLOT_NOT_LEASED" => Self::conflict(&code, message),
                "NOT_FOUND" => Self::not_found(message),
                "POLICY_DENIED" => Self::forbidden(message),
                "INVALID_INPUT" => Self::invalid(message),
                "INTERNAL_ERROR" => Self::internal(message),
                _ => {
                    let mut e = Self::new(&code, message);
                    e.retryable = retryable;
                    e.http_status = if retryable { 503 } else { 400 };
                    e
                }
            },
            workstation_application::AppError::Wire {
                code,
                domain_code,
                message,
                reason_code,
                retryable,
                http_status,
                details,
            } => RpcError {
                code,
                domain_code,
                message,
                reason_code,
                retryable,
                http_status,
                details,
            },
        }
    }
}

pub type RpcResult<T> = Result<T, RpcError>;

pub(crate) fn internal_err<E: std::fmt::Display>(e: E) -> RpcError {
    RpcError::internal(e.to_string())
}

mod schemas;

pub use schemas::export_json_schemas;
