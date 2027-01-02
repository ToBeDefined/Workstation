use super::*;

impl Store {
    pub fn new(default_socket: String) -> Self {
        let mut paths = DesktopPaths::from_env();
        if paths.socket_override.is_some() {
            paths.socket_override = Some(default_socket.clone());
        }
        paths.default_socket = default_socket;
        Self::from_paths(paths)
    }

    pub fn from_paths(paths: DesktopPaths) -> Self {
        Self::build(paths, None, default_notifier())
    }

    pub fn with_transport(transport: Arc<dyn RpcTransport>) -> Self {
        Self::with_transport_and_paths(transport, DesktopPaths::from_env())
    }

    pub fn with_transport_and_paths(transport: Arc<dyn RpcTransport>, paths: DesktopPaths) -> Self {
        Self::build(paths, Some(transport), default_notifier())
    }

    pub fn with_transport_and_notifier(
        transport: Arc<dyn RpcTransport>,
        notifier: Arc<dyn Notifier>,
    ) -> Self {
        Self::with_transport_notifier_and_paths(transport, notifier, DesktopPaths::from_env())
    }

    pub fn with_transport_notifier_and_paths(
        transport: Arc<dyn RpcTransport>,
        notifier: Arc<dyn Notifier>,
        paths: DesktopPaths,
    ) -> Self {
        Self::build(paths, Some(transport), notifier)
    }

    fn build(
        paths: DesktopPaths,
        preset_transport: Option<Arc<dyn RpcTransport>>,
        notifier: Arc<dyn Notifier>,
    ) -> Self {
        let (push_tx, push_rx) = mpsc::channel();
        let (tagged_push_tx, tagged_push_rx) = mpsc::channel();
        let dpop_dir = &paths.config_dir;
        let (dpop, dpop_ephemeral_warning) = match DPoPKey::load_or_create(dpop_dir) {
            Ok(key) => (Arc::new(key), None),
            Err(e) => {
                log::warn!(
                    "failed to load or persist DPoP key in {:?}: {e}; using ephemeral session key",
                    dpop_dir
                );
                (
                    Arc::new(DPoPKey::generate_ephemeral()),
                    Some(format!(
                        "设备 DPoP 密钥无法持久化，已改用临时会话密钥（重启后已签发的远程 Token 将失效）: {e}"
                    )),
                )
            }
        };
        let persisted = DesktopConfig::load_from_dir(&paths.config_dir);
        let local_socket = if let Some(ov) = paths
            .socket_override
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
        {
            ov.to_string()
        } else if !persisted.local_socket_path.trim().is_empty() {
            persisted.local_socket_path.clone()
        } else {
            paths.default_socket.clone()
        };
        let dpop_jwk = dpop.public_jwk_json();
        let dpop_jkt = dpop.thumbprint();
        let infra = Arc::new(StoreInfra {
            config_dir: paths.config_dir,
            default_socket: paths.default_socket,
            detected_editors_override: paths.detected_editors_override,
            transport: Mutex::new(preset_transport),
            local_client: Mutex::new(None),
            local_socket: Mutex::new(local_socket.clone()),
            dpop,
            notifier,
            notified_events: Mutex::new(EventDedup::default()),
            push_tx,
            push_rx: Mutex::new(push_rx),
            tagged_push_tx,
            tagged_push_rx: Mutex::new(tagged_push_rx),
            dirty_overview: AtomicBool::new(true),
            dirty_mission: AtomicBool::new(true),
            dirty_timeline: AtomicBool::new(true),
            dirty_resources: AtomicBool::new(false),
            first_dirty_ms: AtomicU64::new(now_ms()),
            last_dirty_ms: AtomicU64::new(now_ms()),
            pending_connect_notice: AtomicBool::new(false),
            toast_expire_ms: AtomicU64::new(0),
            gates: Default::default(),
            reqs: RequestTrackers::default(),
            started: AtomicBool::new(false),
            intervals_started: AtomicBool::new(false),
            conn_epoch: AtomicU64::new(1),
            transport_gen: AtomicU64::new(1),
            domain_sub_epoch: AtomicU64::new(0),
            domain_push_active_epoch: AtomicU64::new(0),
            hub_push_active_epoch: AtomicU64::new(0),
            stream_sub_keys: Mutex::new(std::collections::HashSet::new()),
            last_poll_ms: AtomicU64::new(0),
            screenshots: Default::default(),
            last_seen_seq: Arc::new(std::sync::Mutex::new(0)),
            timeline: Default::default(),
            diff: Default::default(),
            mention_loaded_key: Mutex::new(String::new()),
            studio: Default::default(),
            omni: Default::default(),
            mr_last_poll_ms: AtomicU64::new(0),
        });
        let store = Self {
            infra,
            conn: ConnectionThemeStore {
                connected: signal(false),
                conn_state: signal(workstation_desktop_core::ConnectionState::Connecting),
                conn_mode: signal("uds".to_string()),
                conn_endpoint: signal(local_socket.clone()),
                active_scopes: signal("本机全权 (local UDS)".to_string()),
                capabilities: signal(workstation_desktop_core::CapabilityState::default()),
                last_conn_error: signal(String::new()),
                notice: signal(String::new()),
                notice_tone: signal("info".to_string()),
                toast_visible: signal(false),
                theme_epoch: signal(0_u64),
                theme_modal_open: signal(false),
                shortcuts_modal_open: signal(false),
                theme_id: signal(crate::theme::active_id().to_string()),
            },
            nav: NavigationStore {
                active_tab: signal("task".to_string()),
                sidebar_open: signal(true),
                selected_id: signal(String::new()),
                overview: signal(Arc::new(Overview::default())),
                overview_state: signal(LoadState::Idle),
                task_search: signal(String::new()),
                sidebar_search_focus_seq: signal(0_u64),
                task_filter: signal("all".to_string()),
                board_filter: signal("all".to_string()),
            },
            mission: MissionStore {
                ledger: signal(Arc::new(Mission::default())),
                ledger_state: signal(LoadState::Idle),
                detail_tab: signal("session".to_string()),
                timeline: signal(Arc::new(Vec::<Arc<TimelineItem>>::new())),
                timeline_state: signal(LoadState::Idle),
                timeline_has_more: signal(false),
                timeline_oldest_seq: signal(0_i64),
                timeline_loading_older: signal(false),
                highlighted_event_seq: signal(0_i64),
                stream_text: signal(String::new()),
                stream_thought: signal(String::new()),
                steer_text: signal(String::new()),
                steer_mode: signal("auto".to_string()),
                steer_attachments: signal(Vec::new()),
                steer_mention_open: signal(false),
                mention_files: signal(Vec::new()),
                mention_diffs: signal(Vec::new()),
                mention_loading: signal(false),
                task_commands: signal(Vec::new()),
            },
            gates: GatesRewindStore {
                busy_gate: signal(String::new()),
                focused_gate_id: signal(String::new()),
                gate_input_error_id: signal(String::new()),
                gate_input_error: signal(String::new()),
                plan_revise_open: signal(false),
                cancel_modal_open: signal(false),
                cancel_target_id: signal(String::new()),
                cancel_target_title: signal(String::new()),
                rewind_modal_open: signal(false),
                rewind_target_checkpoint: signal(None),
                rewind_busy: signal(false),
                fork_modal_open: signal(false),
                fork_target_checkpoint: signal(None),
                fork_title: signal(String::new()),
                fork_prompt: signal(String::new()),
                fork_busy: signal(false),
                lifecycle_busy: signal(BTreeMap::new()),
            },
            wf: WorkflowGraphStore {
                wf_graph_nodes: signal(Vec::new()),
                wf_graph_version: signal(0),
                wf_max_parallel: signal("3".to_string()),
                wf_graph_supported: signal(false),
                wf_graph_error: signal(String::new()),
                wf_node_modal_open: signal(false),
                wf_edit_target_id: signal(String::new()),
                wf_node_id: signal(String::new()),
                wf_node_title: signal(String::new()),
                wf_node_kind: signal("command".to_string()),
                wf_node_goal: signal(String::new()),
                wf_node_command: signal(String::new()),
                wf_node_deps: signal(String::new()),
                wf_node_reset_rerun: signal(false),
                wf_remove_open: signal(false),
                wf_remove_target_id: signal(String::new()),
                wf_remove_preview: signal(String::new()),
                wf_busy: signal(false),
            },
            wf_studio: workflow_studio::WorkflowStudioState::new(),
            diff: DiffReviewStore {
                diff_files: signal(Arc::new(Vec::<Arc<DiffFileEntry>>::new())),
                diff_patch: signal(Arc::new(String::new())),
                diff_summary: signal(String::new()),
                diff_sel: signal(0_usize),
                diff_all_files: signal(false),
                diff_layout: signal("split".to_string()),
                diff_loading: signal(false),
                diff_error: signal(String::new()),
                diff_mutating: signal(false),
                diff_discard_target: signal(String::new()),
                diff_discard_untracked: signal(false),
                diff_discard_hunk_header: signal(String::new()),
                diff_discard_hunk_patch: signal(String::new()),
                diff_review_open: signal(false),
                diff_review_confirm_clear: signal(false),
                diff_review_line_range: signal(String::new()),
                diff_review_input: signal(String::new()),
                diff_review_queue: signal(Vec::<DiffReviewComment>::new()),
                diff_review_sending: signal(false),
                diff_apply_busy: signal(false),
                diff_apply_feedback: signal(None),
                workspace_path_menu_open: signal(false),
                code_path_menu_open: signal(false),
                detected_editors: signal(Vec::new()),
            },
            pool: ResourcesPoolStore {
                resources: signal(Resources::default()),
                resources_state: signal(LoadState::Idle),
                pool_path: signal(String::new()),
                pool_subtab: signal("pool".to_string()),
            },
            mobile: MobileStore {
                mobile_devices: signal(Vec::<MobileDevice>::new()),
                mobile_devices_state: signal(LoadState::Idle),
                mobile_device_busy: signal(BTreeMap::new()),
                mobile_platform_filter: signal("ios".to_string()),
                mobile_runs: signal(Vec::<MobileRun>::new()),
                mobile_all_runs: signal(Vec::<MobileRun>::new()),
                mobile_all_runs_state: signal(LoadState::Idle),
                mobile_sel_run: signal(0_usize),
                mobile_sel_shot: signal(0_usize),
                mobile_sel_from_all: signal(false),
                mobile_shot_uri: signal(String::new()),
                mobile_all_sel_run: signal(0_usize),
                mobile_all_sel_shot: signal(0_usize),
                mobile_all_shot_uri: signal(String::new()),
                shot_zoom_open: signal(false),
                mobile_busy: signal(false),
                mobile_runs_state: signal(LoadState::Idle),
            },
            capsule: ContextCapsuleStore {
                ctx_subtab: signal("plan".to_string()),
                capsule_driver: signal("omp-rpc".to_string()),
                capsule_md: signal(String::new()),
                capsule_meta: signal(String::new()),
                capsule_loading: signal(false),
                task_instructions: signal(TaskInstructionsResp::default()),
                task_instructions_loading: signal(false),
                task_instructions_error: signal(String::new()),
            },
            launch: LaunchComposerStore {
                composer_open: signal(false),
                composer_advanced_open: signal(false),
                launch_goal: signal(String::new()),
                launch_cwd: signal(String::new()),
                launch_attachments: signal(Vec::new()),
                launch_mention_open: signal(false),
                recent_repos: signal(persisted.recent_repos.clone()),
                launch_verify: signal(String::new()),
                launch_protected: signal(String::new()),
                launch_mode: signal("autonomy".to_string()),
                launch_plan_mode: signal(false),
                launch_tpl_choice: signal(String::new()),
                launch_iso: signal("auto".to_string()),
                launch_auto: signal("A2".to_string()),
                launch_driver: signal("omp-rpc".to_string()),
                launch_acp_cmd: signal(String::new()),
                launch_model: signal(persisted.default_model_for("omp-rpc")),
                launch_reasoning_effort: signal(persisted.default_reasoning_for("omp-rpc")),
                launch_max_attempts: signal("4".to_string()),
                launch_budget: signal(String::new()),
                launch_mobile_on: signal(false),
                launch_mobile_plat: signal("ios".to_string()),
                launch_mobile_assert: signal(String::new()),
                launch_busy: signal(false),
            },
            omni: OmniboxStore {
                omni_open: signal(false),
                omni_goal: signal(String::new()),
                omni_mode: signal("autonomy".to_string()),
                omni_warroom: signal(false),
                omni_query: signal(String::new()),
                omni_dispatch_mode: signal(false),
                omni_selected_idx: signal(0_usize),
                omni_remote_tasks: signal(Vec::new()),
                omni_remote_events: signal(Vec::new()),
                omni_searching: signal(false),
                omni_attachments: signal(Vec::new()),
                omni_mention_open: signal(false),
            },
            mr: GitLabMrStore {
                mr_provider: signal("github".to_string()),
                mr_gh_repo: signal(String::new()),
                mr_gh_auth_error: signal(String::new()),
                mr_checks: signal(Vec::<PrCheckItem>::new()),
                mr_checks_loading: signal(false),
                mr_comments: signal(Vec::<PrCommentItem>::new()),
                mr_comments_loading: signal(false),
                mr_steer_sending: signal(false),
                mr_project_id: signal(String::new()),
                mr_state_filter: signal("opened".to_string()),
                mr_search: signal(String::new()),
                mr_list: signal(Vec::<MRItem>::new()),
                mr_projects: signal(Vec::<GitLabProject>::new()),
                mr_sel: signal(0_i64),
                mr_detail: signal(MRItem::default()),
                mr_files: signal(Arc::new(Vec::<Arc<DiffFileEntry>>::new())),
                mr_patch: signal(Arc::new(String::new())),
                mr_summary: signal(String::new()),
                mr_all_files: signal(false),
                mr_diff_sel: signal(0_usize),
                mr_diff_layout: signal("split".to_string()),
                mr_diff_loading: signal(false),
                mr_diff_error: signal(String::new()),
                mr_loading: signal(false),
                gitlab_config: signal(GitLabConfig::default()),
                mr_draft_open: signal(false),
                mr_draft_provider: signal("gitlab".to_string()),
                mr_draft_branch_loading: signal(false),
                mr_draft_detached: signal(false),
                mr_draft_dirty_count: signal(0_i64),
                mr_draft_ahead: signal(0_i64),
                mr_draft_behind: signal(0_i64),
                mr_draft_remote_url: signal(String::new()),
                mr_draft_source: signal(String::new()),
                mr_draft_target: signal("main".to_string()),
                mr_draft_commit_msg: signal(String::new()),
                mr_draft_do_commit: signal(true),
                mr_draft_do_push: signal(true),
                mr_draft_title: signal(String::new()),
                mr_draft_desc: signal(String::new()),
                mr_draft_busy: signal(false),
                mr_draft_step_status: signal(DraftStepStatus::Idle),
                mr_draft_url: signal(String::new()),
                mr_draft_result: signal(DraftMrResult::Idle),
            },
            code: CodeBrowserStore {
                code_root: signal(String::new()),
                code_root_input: signal(String::new()),
                code_subdir: signal(String::new()),
                code_entries: signal(Vec::<RepoEntry>::new()),
                code_sel_path: signal(String::new()),
                code_file_content: signal(String::new()),
                code_file_info: signal(String::new()),
                code_err: signal(String::new()),
                code_loading: signal(false),
            },
            settings: SettingsAuthStore {
                local_socket_input: signal(local_socket),
                remote_url: signal(persisted.remote_url.clone()),
                remote_token: signal(String::new()),
                remote_ca_path: signal(persisted.remote_ca_path.clone()),
                remote_insecure: signal(persisted.remote_insecure),
                doctor_report: signal(None),
                doctor_health: signal(None),
                doctor_error: signal(String::new()),
                doctor_busy: signal(false),
                dpop_jwk: signal(dpop_jwk),
                dpop_jkt: signal(dpop_jkt),
                mint_preset: signal("operator".to_string()),
                minted_token: signal(String::new()),
                mint_status: signal(String::new()),
                mint_busy: signal(false),
                gl_base_url: signal(String::new()),
                gl_token: signal(String::new()),
                gl_status: signal(String::new()),
                gl_busy: signal(false),
                policy_rules: signal(Vec::new()),
                policy_rule_scope: signal("workspace".to_string()),
                policy_rule_workspace: signal(String::new()),
                policy_rule_command: signal(String::new()),
                policy_rule_status: signal(String::new()),
                policy_rule_status_tone: signal("muted".to_string()),
                policy_rule_busy: signal(false),
                settings_section: signal("connection".to_string()),
                settings_advanced_protocol_open: signal(false),
                mcp_servers: signal(Vec::new()),
                mcp_edit_id: signal(String::new()),
                mcp_name: signal(String::new()),
                mcp_transport: signal("stdio".to_string()),
                mcp_command: signal(String::new()),
                mcp_args: signal(String::new()),
                mcp_env: signal(String::new()),
                mcp_url: signal(String::new()),
                mcp_headers: signal(String::new()),
                mcp_workspace: signal(String::new()),
                mcp_enabled: signal(true),
                mcp_status: signal(String::new()),
                mcp_busy: signal(false),
                step_up_open: signal(false),
                step_up_code: signal(String::new()),
                step_up_error: signal(String::new()),
                step_up_busy: signal(false),
                dev_diagnostics: signal(persisted.dev_diagnostics),
                default_models: signal(persisted.default_models.clone()),
                default_reasoning_efforts: signal(persisted.default_reasoning_efforts.clone()),
                settings_model_driver: signal("omp-rpc".to_string()),
                settings_default_model: signal(persisted.default_model_for("omp-rpc")),
                settings_default_reasoning: signal(persisted.default_reasoning_for("omp-rpc")),
                settings_model_status: signal(String::new()),
            },
            windows: WindowControlsStore {
                diff_window_open: signal(false),
                board_window_open: signal(false),
                term_window_open: signal(false),
            },
        };
        if let Some(warning) = dpop_ephemeral_warning {
            store.set_notice(warning, "warn");
        }
        store
    }
}
