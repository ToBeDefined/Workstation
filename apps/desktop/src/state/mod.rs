use crate::config::DesktopConfig;
use crate::dpop::{DPoPKey, default_dpop_dir};
use crate::notify::{Notifier, default_notifier};
use crate::pty::PtySession;
use crate::rpc::{
    ConnectionEvent, LifecycleCallback, PushCallback, RpcError, RpcTransport, UdsClient, WsClient,
    call_typed,
};
use crate::timeline::{
    append_timeline_events_arc, build_mobile_steps_from_text, build_timeline_arc_with_open_tools,
    check_newer_stream_terminal_event, min_event_seq, split_protected_paths, split_verify_commands,
};
use crate::types::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use nsh_core::prelude::*;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

mod attachments;
mod builder;
mod connection;
mod diff_code;
mod engine;
pub mod feature_runtime;
mod gates;
mod gitlab;
mod intents;
mod launch;
mod mobile_pool;
mod rpc;
mod settings;
mod store_helpers;
pub mod studio_bridge;
pub mod sub_stores;
mod task;
mod terminal;
#[cfg(test)]
mod tests;
mod workflow_edit;
pub mod workflow_studio;

pub use connection::{DesktopPaths, default_local_socket};
pub use gitlab::{DraftMrResult, DraftStepStatus};
pub use intents::{DesktopIntent, DiffTarget};
pub(crate) use rpc::rpc_spawn;
pub use rpc::{now_ms, pty_spawn};
pub use sub_stores::{
    CodeBrowserStore, ConnectionThemeStore, ContextCapsuleStore, DiffReviewStore, GatesRewindStore,
    GitLabMrStore, LaunchComposerStore, MissionStore, MobileStore, NavigationStore, OmniboxStore,
    ResourcesPoolStore, SettingsAuthStore, WindowControlsStore, WorkflowGraphStore,
};
pub use terminal::{
    TerminalCwdState, TerminalService, TerminalStatus, resolve_terminal_cwd_from_parts,
};
pub use workflow_edit::{node_status_zh, remove_bypass_preview, toggle_dep_in_list};
pub use workstation_desktop_core::{
    EventDedup, FALLBACK_POLL_INTERVAL_MS, HEALTHY_PUSH_POLL_INTERVAL_MS,
};

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum LoadState<T> {
    #[default]
    Idle,
    Loading,
    Ready(T),
    Empty,
    Error(String),
}

impl<T> LoadState<T> {
    pub fn is_loading(&self) -> bool {
        matches!(self, Self::Loading)
    }

    pub fn is_error(&self) -> bool {
        matches!(self, Self::Error(_))
    }

    pub fn error_message(&self) -> Option<&str> {
        match self {
            Self::Error(msg) => Some(msg.as_str()),
            _ => None,
        }
    }

    pub fn to_panel_state(&self) -> workstation_ui_kit::patterns::PanelState {
        match self {
            Self::Idle => workstation_ui_kit::patterns::PanelState::Idle,
            Self::Loading => workstation_ui_kit::patterns::PanelState::Loading,
            Self::Ready(_) => workstation_ui_kit::patterns::PanelState::Ready,
            Self::Empty => workstation_ui_kit::patterns::PanelState::Empty,
            Self::Error(msg) => workstation_ui_kit::patterns::PanelState::Error(msg.clone()),
        }
    }
}

pub type PendingGate = workstation_desktop_core::GatePendingAction;

pub struct StoreInfra {
    pub config_dir: std::path::PathBuf,
    pub default_socket: String,
    pub detected_editors_override: Option<Vec<crate::editor::DetectedEditor>>,
    pub transport: Mutex<Option<Arc<dyn RpcTransport>>>,
    pub local_client: Mutex<Option<Arc<UdsClient>>>,
    pub local_socket: Mutex<String>,
    pub dpop: Arc<DPoPKey>,
    pub notifier: Arc<dyn Notifier>,
    pub notified_events: Mutex<EventDedup>,
    pub push_tx: mpsc::Sender<(String, Value)>,
    pub push_rx: Mutex<mpsc::Receiver<(String, Value)>>,
    pub tagged_push_tx: mpsc::Sender<(u64, String, Value)>,
    pub tagged_push_rx: Mutex<mpsc::Receiver<(u64, String, Value)>>,
    pub dirty_overview: AtomicBool,
    pub dirty_mission: AtomicBool,
    pub dirty_timeline: AtomicBool,
    pub dirty_resources: AtomicBool,
    pub first_dirty_ms: AtomicU64,
    pub last_dirty_ms: AtomicU64,
    pub pending_connect_notice: AtomicBool,
    pub toast_expire_ms: AtomicU64,
    pub gates: feature_runtime::GatesRuntime,
    pub reqs: RequestTrackers,
    pub started: AtomicBool,
    pub intervals_started: AtomicBool,
    pub conn_epoch: AtomicU64,
    pub transport_gen: AtomicU64,
    pub domain_sub_epoch: AtomicU64,
    pub domain_push_active_epoch: AtomicU64,
    pub hub_push_active_epoch: AtomicU64,
    pub stream_sub_keys: Mutex<std::collections::HashSet<String>>,
    pub last_poll_ms: AtomicU64,
    pub screenshots: feature_runtime::ScreenshotsRuntime,
    pub last_seen_seq: Arc<std::sync::Mutex<i64>>,
    pub timeline: feature_runtime::TimelineRuntime,
    pub diff: feature_runtime::DiffRuntime,
    pub mention_loaded_key: Mutex<String>,
    pub studio: feature_runtime::StudioRuntime,
    pub omni: feature_runtime::OmniRuntime,
    pub mr_last_poll_ms: AtomicU64,
}

/// Thread-safe desktop wrapper around `workstation_desktop_core::RequestTracker<String>` (`DSK-06`).
#[derive(Default)]
pub struct RequestSlot {
    inner: Mutex<workstation_desktop_core::RequestTracker<String>>,
}

impl RequestSlot {
    pub fn begin(&self, key: impl Into<String>) -> workstation_desktop_core::RequestTicket<String> {
        self.inner.lock().unwrap().begin(key.into())
    }

    pub fn is_current(&self, ticket: &workstation_desktop_core::RequestTicket<String>) -> bool {
        self.inner.lock().unwrap().is_current(ticket)
    }

    pub fn invalidate(&self) {
        self.inner.lock().unwrap().invalidate();
    }
}

#[derive(Default)]
pub struct RequestTrackers {
    pub wf_graph: RequestSlot,
    pub shot: RequestSlot,
    pub all_shot: RequestSlot,
    pub timeline: RequestSlot,
    pub mission: RequestSlot,
    pub diff: RequestSlot,
    pub diff_file: RequestSlot,
    pub studio: RequestSlot,
    pub omni_search: RequestSlot,
}

#[derive(Clone)]
pub struct Store {
    pub infra: Arc<StoreInfra>,

    pub conn: ConnectionThemeStore,
    pub nav: NavigationStore,
    pub mission: MissionStore,
    pub gates: GatesRewindStore,
    pub wf: WorkflowGraphStore,
    pub wf_studio: workflow_studio::WorkflowStudioState,
    pub diff: DiffReviewStore,
    pub pool: ResourcesPoolStore,
    pub mobile: MobileStore,
    pub capsule: ContextCapsuleStore,
    pub launch: LaunchComposerStore,
    pub omni: OmniboxStore,
    pub mr: GitLabMrStore,
    pub code: CodeBrowserStore,
    pub settings: SettingsAuthStore,
    pub windows: WindowControlsStore,
}

macro_rules! readonly_signal_getters {
    ($($sub:ident . $name:ident : $ty:ty),* $(,)?) => {
        impl Store {
            $(
                pub fn $name(&self) -> ReadSignal<$ty> {
                    self.$sub.$name.read_only()
                }
            )*
        }
    };
}

readonly_signal_getters! {
    conn.connected: bool,
    conn.conn_state: workstation_desktop_core::ConnectionState,
    conn.conn_mode: String,
    conn.conn_endpoint: String,
    conn.active_scopes: String,
    conn.capabilities: workstation_desktop_core::CapabilityState,
    conn.last_conn_error: String,
    conn.notice: String,
    conn.notice_tone: String,
    conn.toast_visible: bool,
    conn.theme_epoch: u64,
    conn.theme_modal_open: bool,
    conn.shortcuts_modal_open: bool,
    conn.theme_id: String,

    nav.active_tab: String,
    nav.sidebar_open: bool,
    nav.selected_id: String,
    nav.overview: Arc<Overview>,
    nav.overview_state: LoadState<()>,
    nav.sidebar_search_focus_seq: u64,
    nav.task_filter: String,
    nav.board_filter: String,

    mission.ledger: Arc<Mission>,
    mission.ledger_state: LoadState<()>,
    mission.detail_tab: String,
    mission.timeline: Arc<Vec<Arc<TimelineItem>>>,
    mission.timeline_state: LoadState<()>,
    mission.timeline_has_more: bool,
    mission.timeline_oldest_seq: i64,
    mission.timeline_loading_older: bool,
    mission.highlighted_event_seq: i64,
    mission.stream_text: String,
    mission.stream_thought: String,
    mission.steer_mode: String,
    mission.steer_attachments: Vec<workstation_desktop_core::ComposerAttachment>,
    mission.steer_mention_open: bool,
    mission.mention_files: Vec<String>,
    mission.mention_diffs: Vec<String>,
    mission.mention_loading: bool,
    mission.task_commands: Vec<workstation_desktop_core::SlashCommandMeta>,

    gates.busy_gate: String,
    gates.focused_gate_id: String,
    gates.gate_input_error_id: String,
    gates.gate_input_error: String,
    gates.plan_revise_open: bool,
    gates.cancel_modal_open: bool,
    gates.cancel_target_id: String,
    gates.cancel_target_title: String,
    gates.rewind_modal_open: bool,
    gates.rewind_target_checkpoint: Option<Checkpoint>,
    gates.rewind_busy: bool,
    gates.fork_modal_open: bool,
    gates.fork_target_checkpoint: Option<Checkpoint>,
    gates.fork_busy: bool,
    gates.lifecycle_busy: BTreeMap<String, &'static str>,

    wf.wf_graph_nodes: Vec<NodeViewDto>,
    wf.wf_graph_version: i64,
    wf.wf_max_parallel: String,
    wf.wf_graph_supported: bool,
    wf.wf_graph_error: String,
    wf.wf_node_modal_open: bool,
    wf.wf_edit_target_id: String,
    wf.wf_node_kind: String,
    wf.wf_node_deps: String,
    wf.wf_node_reset_rerun: bool,
    wf.wf_remove_open: bool,
    wf.wf_remove_target_id: String,
    wf.wf_remove_preview: String,
    wf.wf_busy: bool,

    diff.diff_files: Arc<Vec<Arc<DiffFileEntry>>>,
    diff.diff_patch: Arc<String>,
    diff.diff_summary: String,
    diff.diff_sel: usize,
    diff.diff_all_files: bool,
    diff.diff_layout: String,
    diff.diff_loading: bool,
    diff.diff_error: String,
    diff.diff_mutating: bool,
    diff.diff_discard_target: String,
    diff.diff_discard_untracked: bool,
    diff.diff_discard_hunk_header: String,
    diff.diff_discard_hunk_patch: String,
    diff.diff_review_open: bool,
    diff.diff_review_confirm_clear: bool,
    diff.diff_review_queue: Vec<DiffReviewComment>,
    diff.diff_review_sending: bool,
    diff.diff_apply_busy: bool,
    diff.diff_apply_feedback: Option<ApplyToBaseFeedback>,
    diff.workspace_path_menu_open: bool,
    diff.code_path_menu_open: bool,
    diff.detected_editors: Vec<crate::editor::DetectedEditor>,

    pool.resources: Resources,
    pool.resources_state: LoadState<()>,
    pool.pool_subtab: String,

    mobile.mobile_devices: Vec<MobileDevice>,
    mobile.mobile_devices_state: LoadState<()>,
    mobile.mobile_device_busy: BTreeMap<String, &'static str>,
    mobile.mobile_platform_filter: String,
    mobile.mobile_runs: Vec<MobileRun>,
    mobile.mobile_all_runs: Vec<MobileRun>,
    mobile.mobile_all_runs_state: LoadState<()>,
    mobile.mobile_sel_run: usize,
    mobile.mobile_sel_shot: usize,
    mobile.mobile_sel_from_all: bool,
    mobile.mobile_shot_uri: String,
    mobile.mobile_all_sel_run: usize,
    mobile.mobile_all_sel_shot: usize,
    mobile.mobile_all_shot_uri: String,
    mobile.shot_zoom_open: bool,
    mobile.mobile_busy: bool,
    mobile.mobile_runs_state: LoadState<()>,

    capsule.ctx_subtab: String,
    capsule.capsule_driver: String,
    capsule.capsule_md: String,
    capsule.capsule_meta: String,
    capsule.capsule_loading: bool,
    capsule.task_instructions: TaskInstructionsResp,
    capsule.task_instructions_loading: bool,
    capsule.task_instructions_error: String,

    launch.composer_open: bool,
    launch.composer_advanced_open: bool,
    launch.launch_attachments: Vec<workstation_desktop_core::ComposerAttachment>,
    launch.launch_mention_open: bool,
    launch.recent_repos: Vec<String>,
    launch.launch_mode: String,
    launch.launch_plan_mode: bool,
    launch.launch_tpl_choice: String,
    launch.launch_iso: String,
    launch.launch_auto: String,
    launch.launch_driver: String,
    launch.launch_reasoning_effort: String,
    launch.launch_mobile_on: bool,
    launch.launch_mobile_plat: String,
    launch.launch_busy: bool,

    omni.omni_open: bool,
    omni.omni_mode: String,
    omni.omni_warroom: bool,
    omni.omni_dispatch_mode: bool,
    omni.omni_selected_idx: usize,
    omni.omni_remote_tasks: Vec<TaskSearchTaskHit>,
    omni.omni_remote_events: Vec<TaskSearchEventHit>,
    omni.omni_searching: bool,
    omni.omni_attachments: Vec<workstation_desktop_core::ComposerAttachment>,
    omni.omni_mention_open: bool,

    mr.mr_provider: String,
    mr.mr_gh_repo: String,
    mr.mr_gh_auth_error: String,
    mr.mr_checks: Vec<PrCheckItem>,
    mr.mr_checks_loading: bool,
    mr.mr_comments: Vec<PrCommentItem>,
    mr.mr_comments_loading: bool,
    mr.mr_steer_sending: bool,
    mr.mr_state_filter: String,
    mr.mr_list: Vec<MRItem>,
    mr.mr_projects: Vec<GitLabProject>,
    mr.mr_sel: i64,
    mr.mr_detail: MRItem,
    mr.mr_files: Arc<Vec<Arc<DiffFileEntry>>>,
    mr.mr_patch: Arc<String>,
    mr.mr_summary: String,
    mr.mr_all_files: bool,
    mr.mr_diff_sel: usize,
    mr.mr_diff_layout: String,
    mr.mr_diff_loading: bool,
    mr.mr_diff_error: String,
    mr.mr_loading: bool,
    mr.gitlab_config: GitLabConfig,
    mr.mr_draft_open: bool,
    mr.mr_draft_provider: String,
    mr.mr_draft_branch_loading: bool,
    mr.mr_draft_detached: bool,
    mr.mr_draft_dirty_count: i64,
    mr.mr_draft_ahead: i64,
    mr.mr_draft_behind: i64,
    mr.mr_draft_remote_url: String,
    mr.mr_draft_do_commit: bool,
    mr.mr_draft_do_push: bool,
    mr.mr_draft_busy: bool,
    mr.mr_draft_step_status: DraftStepStatus,
    mr.mr_draft_url: String,
    mr.mr_draft_result: DraftMrResult,

    code.code_root: String,
    code.code_subdir: String,
    code.code_entries: Vec<RepoEntry>,
    code.code_sel_path: String,
    code.code_file_content: String,
    code.code_file_info: String,
    code.code_err: String,
    code.code_loading: bool,

    settings.remote_insecure: bool,
    settings.doctor_report: Option<DoctorReport>,
    settings.doctor_health: Option<SystemHealth>,
    settings.doctor_error: String,
    settings.doctor_busy: bool,
    settings.dpop_jwk: String,
    settings.dpop_jkt: String,
    settings.mint_preset: String,
    settings.minted_token: String,
    settings.mint_status: String,
    settings.mint_busy: bool,
    settings.gl_status: String,
    settings.gl_busy: bool,
    settings.policy_rules: Vec<PolicyRuleRecord>,
    settings.policy_rule_scope: String,
    settings.policy_rule_status: String,
    settings.policy_rule_status_tone: String,
    settings.policy_rule_busy: bool,
    settings.settings_section: String,
    settings.settings_advanced_protocol_open: bool,
    settings.mcp_servers: Vec<McpServerEntry>,
    settings.mcp_edit_id: String,
    settings.mcp_transport: String,
    settings.mcp_enabled: bool,
    settings.mcp_status: String,
    settings.mcp_busy: bool,
    settings.step_up_open: bool,
    settings.step_up_error: String,
    settings.step_up_busy: bool,
    settings.dev_diagnostics: bool,
    settings.default_models: BTreeMap<String, String>,
    settings.default_reasoning_efforts: BTreeMap<String, String>,
    settings.settings_model_driver: String,
    settings.settings_default_reasoning: String,
    settings.settings_model_status: String,

    windows.diff_window_open: bool,
    windows.board_window_open: bool,
    windows.term_window_open: bool,
}
