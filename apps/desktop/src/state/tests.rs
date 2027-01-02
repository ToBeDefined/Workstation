use super::*;
use crate::views::task_nav::{filter_missions, has_matching_mission};
use crate::views::task_workspace::{current_task_lifecycle_state, pipeline_now};
use nsh_core::element::Size;
use nsh_engine::{Clock, EngineConfig, Root};
use nsh_testing::Headless;
use std::sync::OnceLock;
use std::sync::atomic::AtomicUsize;

fn make_large_overview(mission_count: usize) -> Overview {
    let missions = (0..mission_count)
        .map(|i| TaskSummary {
            id: format!("task_{i:03}"),
            title: format!("Autonomous mission #{i}"),
            objective: format!("Refactor subsystem {i} with full verification"),
            status: if i % 5 == 0 {
                "waiting_gate".to_string()
            } else if i % 3 == 0 {
                "running".to_string()
            } else {
                "done".to_string()
            },
            mode: "autonomy".to_string(),
            driver_kind: "omp-rpc".to_string(),
            autonomy_profile: "A2".to_string(),
            spent_usd: 0.05 * (i as f64),
            attempt: 1,
            max_attempts: 4,
            updated_at: 10_000 + i as i64,
            cwd: format!("/workspace/repo_{i}"),
            effective_cwd: format!("/workspace/repo_{i}"),
            phase_text: "running checks".to_string(),
            archived_at: if i >= mission_count.saturating_sub(5) {
                Some(12_000)
            } else {
                None
            },
            ..TaskSummary::default()
        })
        .collect();
    Overview {
        attention: AttentionBlock::default(),
        missions,
        open_gates: Vec::new(),
        stats: OverviewStats {
            active_tasks: 30,
            open_gates: 20,
            done_tasks: 50,
            failed_tasks: 0,
            attention_count: 20,
        },
    }
}

fn make_large_mission(task_id: &str, checkpoint_count: usize) -> Mission {
    let checkpoints = (0..checkpoint_count)
        .map(|i| Checkpoint {
            id: format!("cp_{i:03}"),
            task_id: task_id.to_string(),
            run_id: format!("run_{i:03}"),
            attempt: (i + 1) as i64,
            tree_oid: format!("oid_{i:03}"),
            tree_hash: format!("hash_{i:03}"),
            ref_name: format!("refs/workstation/{i}"),
            created_at: 20_000 + i as i64,
        })
        .collect();
    Mission {
        task: TaskRecord {
            id: task_id.to_string(),
            title: "Large 50-checkpoint mission".to_string(),
            objective: "Benchmark Arc signal sharing".to_string(),
            status: "running".to_string(),
            mode: "autonomy".to_string(),
            driver_kind: "omp-rpc".to_string(),
            cwd: "/workspace/repo_0".to_string(),
            effective_cwd: "/workspace/repo_0".to_string(),
            isolation_mode: "in-place".to_string(),
            autonomy_profile: "A2".to_string(),
            attempt: 2,
            max_attempts: 4,
            ..TaskRecord::default()
        },
        mode: "autonomy".to_string(),
        phase_text: "Executing verification".to_string(),
        is_git_repo: true,
        checkpoints,
        mobile_runs: vec![MobileRun {
            id: "mrun_1".to_string(),
            task_id: task_id.to_string(),
            platform: "ios".to_string(),
            status: "passed".to_string(),
            passed: true,
            summary: "iOS smoke passed".to_string(),
            ..MobileRun::default()
        }],
        ..Mission::default()
    }
}

struct StaticFixtureTransport {
    overview_json: Value,
    mission_json: Value,
}

impl RpcTransport for StaticFixtureTransport {
    fn call(&self, method: &str, _params: Value, _timeout: Duration) -> Result<Value, RpcError> {
        match method {
            "workstation.overview" => Ok(self.overview_json.clone()),
            "workstation.mission" => Ok(self.mission_json.clone()),
            "context.events" => Ok(json!({"events": []})),
            "bridge.subscribe" | "live.subscribe" => Ok(json!({"ok": true})),
            _ => Ok(json!({})),
        }
    }
    fn is_connected(&self) -> bool {
        true
    }
    fn kind_label(&self) -> String {
        "static-fixture".to_string()
    }
    fn endpoint_label(&self) -> String {
        "mock://static-fixture".to_string()
    }
    fn close(&self) {}
}

#[derive(Default)]
struct PerfCounters {
    ov_writes: AtomicUsize,
    ov_state_writes: AtomicUsize,
    ledger_writes: AtomicUsize,
    ledger_state_writes: AtomicUsize,
    mobile_writes: AtomicUsize,
    lifecycle_fires: AtomicUsize,
}

type StoreAction = Box<dyn FnOnce(&Store) + Send + 'static>;

fn perf_counters() -> &'static PerfCounters {
    static COUNTERS: OnceLock<PerfCounters> = OnceLock::new();
    COUNTERS.get_or_init(PerfCounters::default)
}

fn perf_action_slot() -> &'static Mutex<Option<StoreAction>> {
    static SLOT: OnceLock<Mutex<Option<StoreAction>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

#[component]
fn PerfRoot() -> impl IntoElement {
    let ov_fixture = make_large_overview(100);
    let mission_fixture = make_large_mission("task_000", 50);
    let transport = Arc::new(StaticFixtureTransport {
        overview_json: serde_json::to_value(&ov_fixture).unwrap(),
        mission_json: serde_json::to_value(&mission_fixture).unwrap(),
    });
    let st = Store::with_transport(transport);
    let c = perf_counters();

    let st_ov = st.clone();
    effect(move || {
        let _ = st_ov.nav.overview.get();
        c.ov_writes.fetch_add(1, Ordering::SeqCst);
    });
    let st_ovs = st.clone();
    effect(move || {
        let _ = st_ovs.nav.overview_state.get();
        c.ov_state_writes.fetch_add(1, Ordering::SeqCst);
    });
    let st_l = st.clone();
    effect(move || {
        let _ = st_l.mission.ledger.get();
        c.ledger_writes.fetch_add(1, Ordering::SeqCst);
    });
    let st_ls = st.clone();
    effect(move || {
        let _ = st_ls.mission.ledger_state.get();
        c.ledger_state_writes.fetch_add(1, Ordering::SeqCst);
    });
    let st_m = st.clone();
    effect(move || {
        let _ = st_m.mobile.mobile_runs.get();
        c.mobile_writes.fetch_add(1, Ordering::SeqCst);
    });
    let st_lc = st.clone();
    effect(move || {
        let _ = current_task_lifecycle_state(&st_lc);
        c.lifecycle_fires.fetch_add(1, Ordering::SeqCst);
    });

    let st_act = st.clone();
    view().w_full().h_full().child(
        nsh_base::button()
            .test_id("btn-perf-action")
            .on_press(move || {
                if let Some(act) = perf_action_slot().lock().unwrap().take() {
                    act(&st_act);
                }
            })
            .child(text("run")),
    )
}

fn run_on_perf(app: &mut Headless, f: impl FnOnce(&Store) + Send + 'static) {
    *perf_action_slot().lock().unwrap() = Some(Box::new(f));
    app.press("id:btn-perf-action")
        .expect("press perf action button");
    app.settle();
}

fn pump_perf(app: &mut Headless) {
    for _ in 0..8 {
        app.run_for(Duration::from_millis(40)).ok();
        app.settle();
        std::thread::sleep(Duration::from_millis(12));
    }
}

fn perf_serial_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

#[test]
fn arc_signals_eq_guards_and_view_helpers_avoid_clone_churn() {
    let _serial = perf_serial_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = EngineConfig::new(Root::of::<PerfRoot>());
    cfg.viewport = Size::new(px(800.0), px(600.0));
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    let mut app = Headless::start(cfg).expect("start headless instrumentation harness");
    app.first_render().expect("first render");

    // Initial load transitions Idle -> Loading -> Ready and populates Arc snapshots.
    run_on_perf(&mut app, |st| {
        st.nav.selected_id.set("task_000".to_string());
        st.refresh_overview();
        st.refresh_ledger();
    });
    pump_perf(&mut app);

    let ov_arc_slot: Arc<Mutex<Option<Arc<Overview>>>> = Arc::new(Mutex::new(None));
    let ledger_arc_slot: Arc<Mutex<Option<Arc<Mission>>>> = Arc::new(Mutex::new(None));
    let ov_s = ov_arc_slot.clone();
    let l_s = ledger_arc_slot.clone();
    run_on_perf(&mut app, move |st| {
        assert_eq!(st.nav.overview.get_untracked().missions.len(), 100);
        assert_eq!(st.mission.ledger.get_untracked().checkpoints.len(), 50);
        assert_eq!(st.nav.overview_state.get_untracked(), LoadState::Ready(()));
        assert_eq!(
            st.mission.ledger_state.get_untracked(),
            LoadState::Ready(())
        );
        *ov_s.lock().unwrap() = Some(st.nav.overview.get_untracked());
        *l_s.lock().unwrap() = Some(st.mission.ledger.get_untracked());
    });

    let c = perf_counters();
    let base_ov_writes = c.ov_writes.load(Ordering::SeqCst);
    let base_ov_state_writes = c.ov_state_writes.load(Ordering::SeqCst);
    let base_ledger_writes = c.ledger_writes.load(Ordering::SeqCst);
    let base_ledger_state_writes = c.ledger_state_writes.load(Ordering::SeqCst);
    let base_mobile_writes = c.mobile_writes.load(Ordering::SeqCst);

    // Repeat 5 identical polls: zero signal writes and identical Arc allocations.
    for _ in 0..5 {
        run_on_perf(&mut app, |st| {
            st.refresh_overview();
            st.refresh_ledger();
        });
        pump_perf(&mut app);
    }

    let ov_before = ov_arc_slot.lock().unwrap().clone().unwrap();
    let ledger_before = ledger_arc_slot.lock().unwrap().clone().unwrap();

    let ov_chk = ov_before.clone();
    let l_chk = ledger_before.clone();
    run_on_perf(&mut app, move |st| {
        assert!(Arc::ptr_eq(&st.nav.overview.get_untracked(), &ov_chk));
        assert!(Arc::ptr_eq(&st.mission.ledger.get_untracked(), &l_chk));

        // Verify O(1) Arc handle sharing across repeated reads and helpers.
        for _ in 0..25 {
            let ov_read = st.nav.overview.get_untracked();
            let ledger_read = st.mission.ledger.get_untracked();
            assert!(Arc::ptr_eq(&ov_read, &ov_chk));
            assert!(Arc::ptr_eq(&ledger_read, &l_chk));
            let stages = pipeline_now(st);
            assert_eq!(stages[0], crate::store_logic::StageState::Done);
            assert!(st.checkpoint_by_id("cp_049").is_some());
        }

        // Verify has_matching_mission matches !filter_missions().is_empty() across filters and search queries.
        for filter in ["all", "active", "gates", "archived"] {
            st.nav.task_filter.set(filter.to_string());
            for query in ["", "mission #42", "nonexistent-xyz-query"] {
                st.nav.task_search.set(query.to_string());
                assert_eq!(
                    has_matching_mission(st),
                    !filter_missions(st).is_empty(),
                    "has_matching_mission mismatch for filter={filter} query={query}"
                );
            }
        }
    });

    assert_eq!(c.ov_writes.load(Ordering::SeqCst), base_ov_writes);
    assert_eq!(
        c.ov_state_writes.load(Ordering::SeqCst),
        base_ov_state_writes
    );
    assert_eq!(c.ledger_writes.load(Ordering::SeqCst), base_ledger_writes);
    assert_eq!(
        c.ledger_state_writes.load(Ordering::SeqCst),
        base_ledger_state_writes
    );
    assert_eq!(c.mobile_writes.load(Ordering::SeqCst), base_mobile_writes);

    // Verify current_task_lifecycle_state does NOT subscribe to st.overview when ledger matches selected_id.
    let lc_before_unrelated_ov = c.lifecycle_fires.load(Ordering::SeqCst);
    let ov_clone_base = ov_before.clone();
    run_on_perf(&mut app, move |st| {
        let mut modified_ov = (*ov_clone_base).clone();
        modified_ov.stats.active_tasks += 1;
        st.nav.overview.set(Arc::new(modified_ov));
    });
    app.settle();
    assert_eq!(
        c.lifecycle_fires.load(Ordering::SeqCst),
        lc_before_unrelated_ov,
        "current_task_lifecycle_state should not re-run on unrelated overview updates when ledger has selected task"
    );
}

struct FailingBridgeTransport {
    last_err: Option<String>,
}

impl RpcTransport for FailingBridgeTransport {
    fn call(&self, method: &str, _params: Value, _timeout: Duration) -> Result<Value, RpcError> {
        Err(RpcError::new(
            "BRIDGE_UNAVAILABLE",
            format!("{method}: WSS 尚未连接或正在重连"),
        ))
    }

    fn is_connected(&self) -> bool {
        false
    }

    fn kind_label(&self) -> String {
        "远程 WSS".to_string()
    }

    fn endpoint_label(&self) -> String {
        "wss://test.local/ws".to_string()
    }

    fn last_error(&self) -> Option<String> {
        self.last_err.clone()
    }

    fn close(&self) {}
}

#[test]
fn refresh_overview_bridge_unavailable_preserves_exact_transport_error() {
    let _serial = perf_serial_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = EngineConfig::new(Root::of::<PerfRoot>());
    cfg.viewport = Size::new(px(800.0), px(600.0));
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    let mut app = Headless::start(cfg).expect("start headless harness");
    app.first_render().expect("first render");

    // Case 1: transport.last_error() holds the exact WSS auth.login failure while
    // workstation.overview returns generic BRIDGE_UNAVAILABLE during backoff.
    run_on_perf(&mut app, |st| {
        st.infra
            .transport
            .lock()
            .unwrap()
            .replace(Arc::new(FailingBridgeTransport {
                last_err: Some("WSS auth.login failed: invalid token".to_string()),
            }));
        st.conn.last_conn_error.set(String::new());
        st.refresh_overview();
    });
    pump_perf(&mut app);
    run_on_perf(&mut app, |st| {
        assert_eq!(
            st.conn.last_conn_error.get_untracked(),
            "WSS auth.login failed: invalid token",
            "BRIDGE_UNAVAILABLE must surface transport.last_error() instead of generic reconnecting message"
        );
    });

    // Case 2: transport.last_error() is None, but last_conn_error already holds an exact error.
    run_on_perf(&mut app, |st| {
        st.infra
            .transport
            .lock()
            .unwrap()
            .replace(Arc::new(FailingBridgeTransport { last_err: None }));
        st.conn
            .last_conn_error
            .set("WSS auth.login failed: existing".to_string());
        st.refresh_overview();
    });
    pump_perf(&mut app);
    run_on_perf(&mut app, |st| {
        assert_eq!(
            st.conn.last_conn_error.get_untracked(),
            "WSS auth.login failed: existing",
            "BRIDGE_UNAVAILABLE must not clobber existing last_conn_error"
        );
    });
}

#[test]
fn dispatch_shell_window_and_modal_intents() {
    let _serial = perf_serial_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = EngineConfig::new(Root::of::<PerfRoot>());
    cfg.viewport = Size::new(px(800.0), px(600.0));
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    let mut app = Headless::start(cfg).expect("start headless harness");
    app.first_render().expect("first render");

    run_on_perf(&mut app, |st| {
        // Sidebar toggle
        let initial_sidebar = st.sidebar_open().get_untracked();
        st.dispatch(DesktopIntent::ToggleSidebar);
        assert_eq!(st.sidebar_open().get_untracked(), !initial_sidebar);
        st.dispatch(DesktopIntent::ToggleSidebar);
        assert_eq!(st.sidebar_open().get_untracked(), initial_sidebar);

        // OpenOmni clears omni_goal and opens modal; CloseOmni closes it
        st.omni.omni_goal.set("stale goal".to_string());
        st.dispatch(DesktopIntent::OpenOmni);
        assert!(st.omni_open().get_untracked());
        assert!(st.omni.omni_goal.get_untracked().is_empty());
        st.dispatch(DesktopIntent::CloseOmni);
        assert!(!st.omni_open().get_untracked());

        // ToggleOmni closes composer when opening omni
        st.launch.composer_open.set(true);
        st.dispatch(DesktopIntent::ToggleOmni);
        assert!(st.omni_open().get_untracked());
        assert!(!st.composer_open().get_untracked());
        st.dispatch(DesktopIntent::ToggleOmni);
        assert!(!st.omni_open().get_untracked());

        // Theme modal close
        st.conn.theme_modal_open.set(true);
        st.dispatch(DesktopIntent::CloseThemeModal);
        assert!(!st.theme_modal_open().get_untracked());

        // HandleShellEscape respects modal priority
        st.conn.theme_modal_open.set(true);
        st.omni.omni_open.set(true);
        st.settings.step_up_open.set(true);
        st.mr.mr_draft_open.set(true);
        st.mobile.shot_zoom_open.set(true);
        st.wf.wf_node_modal_open.set(true);

        st.dispatch(DesktopIntent::HandleShellEscape);
        assert!(!st.theme_modal_open().get_untracked());
        assert!(st.omni_open().get_untracked());

        st.dispatch(DesktopIntent::HandleShellEscape);
        assert!(!st.omni_open().get_untracked());
        assert!(st.step_up_open().get_untracked());

        st.dispatch(DesktopIntent::HandleShellEscape);
        assert!(!st.step_up_open().get_untracked());
        assert!(st.mr_draft_open().get_untracked());

        st.dispatch(DesktopIntent::HandleShellEscape);
        assert!(!st.mr_draft_open().get_untracked());
        assert!(st.shot_zoom_open().get_untracked());

        st.dispatch(DesktopIntent::HandleShellEscape);
        assert!(!st.shot_zoom_open().get_untracked());
        assert!(st.wf_node_modal_open().get_untracked());

        st.dispatch(DesktopIntent::HandleShellEscape);
        assert!(!st.wf_node_modal_open().get_untracked());

        // Detached windows
        st.dispatch(DesktopIntent::SetDiffWindowOpen(true));
        assert!(st.diff_window_open().get_untracked());
        st.dispatch(DesktopIntent::SetDiffWindowOpen(false));
        assert!(!st.diff_window_open().get_untracked());

        st.dispatch(DesktopIntent::SetTermWindowOpen(true));
        assert!(st.term_window_open().get_untracked());
        st.dispatch(DesktopIntent::SetBoardWindowOpen(true));
        assert!(st.board_window_open().get_untracked());
        st.dispatch(DesktopIntent::SetStudioWindowOpen(true));
        assert!(st.wf_studio.window_open.get_untracked());
        st.dispatch(DesktopIntent::SetStudioWindowOpen(false));
        assert!(!st.wf_studio.window_open.get_untracked());

        st.dispatch(DesktopIntent::OpenStudioWindow);
        assert_eq!(st.active_tab().get_untracked(), "workflow_studio");
        assert!(st.wf_studio.window_open.get_untracked());

        // Composer / Omni / Draft MR / WF Node / Shot Zoom modal controls
        st.dispatch(DesktopIntent::SetLaunchMode("workflow".into()));
        assert_eq!(st.launch_mode().get_untracked(), "workflow");
        st.dispatch(DesktopIntent::ToggleComposerAdvanced);
        assert!(st.composer_advanced_open().get_untracked());
        st.dispatch(DesktopIntent::SetLaunchIso("worktree".into()));
        assert_eq!(st.launch_iso().get_untracked(), "worktree");
        st.dispatch(DesktopIntent::SetLaunchAuto("A3".into()));
        assert_eq!(st.launch_auto().get_untracked(), "A3");
        st.settings.default_models.update(|m| {
            m.insert("codex-acp".to_string(), "gpt-5.3-codex".to_string());
        });
        st.settings.default_reasoning_efforts.update(|m| {
            m.insert("codex-acp".to_string(), "high".to_string());
        });
        st.dispatch(DesktopIntent::SetLaunchDriver("codex-acp".into()));
        assert_eq!(st.launch_driver().get_untracked(), "codex-acp");
        assert_eq!(st.launch.launch_model.get_untracked(), "gpt-5.3-codex");
        assert_eq!(st.launch_reasoning_effort().get_untracked(), "high");
        st.dispatch(DesktopIntent::SetLaunchDriver("omp-rpc".into()));
        assert_eq!(st.launch_driver().get_untracked(), "omp-rpc");
        st.dispatch(DesktopIntent::ToggleLaunchMobile);
        assert!(st.launch_mobile_on().get_untracked());
        st.dispatch(DesktopIntent::SetLaunchMobilePlatform("android".into()));
        assert_eq!(st.launch_mobile_plat().get_untracked(), "android");

        st.dispatch(DesktopIntent::SetOmniMode("session".into()));
        assert_eq!(st.omni_mode().get_untracked(), "session");
        st.dispatch(DesktopIntent::ToggleOmniWarroom);
        assert!(st.omni_warroom().get_untracked());

        st.mr.mr_draft_open.set(true);
        st.dispatch(DesktopIntent::SetMrDraftProvider("gitlab".into()));
        assert_eq!(st.mr_draft_provider().get_untracked(), "gitlab");
        let commit_before = st.mr_draft_do_commit().get_untracked();
        st.dispatch(DesktopIntent::ToggleMrDraftDoCommit);
        assert_eq!(st.mr_draft_do_commit().get_untracked(), !commit_before);
        let push_before = st.mr_draft_do_push().get_untracked();
        st.dispatch(DesktopIntent::ToggleMrDraftDoPush);
        assert_eq!(st.mr_draft_do_push().get_untracked(), !push_before);
        st.dispatch(DesktopIntent::CloseMrDraft);
        assert!(!st.mr_draft_open().get_untracked());

        st.wf.wf_node_modal_open.set(true);
        st.dispatch(DesktopIntent::SetWfNodeKind("agent".into()));
        assert_eq!(st.wf_node_kind().get_untracked(), "agent");
        let rerun_before = st.wf_node_reset_rerun().get_untracked();
        st.dispatch(DesktopIntent::ToggleWfNodeResetRerun);
        assert_eq!(st.wf_node_reset_rerun().get_untracked(), !rerun_before);
        st.dispatch(DesktopIntent::CloseWfNodeModal);
        assert!(!st.wf_node_modal_open().get_untracked());

        // OpenShotZoom only opens when a screenshot URI is present for the requested scope
        st.dispatch(DesktopIntent::OpenShotZoom { from_all: false });
        assert!(!st.shot_zoom_open().get_untracked());
        st.mobile
            .mobile_shot_uri
            .set("data:image/png;base64,iVBORw0KGgo=".to_string());
        st.dispatch(DesktopIntent::OpenShotZoom { from_all: false });
        assert!(st.shot_zoom_open().get_untracked());
        assert!(!st.mobile_sel_from_all().get_untracked());
        st.dispatch(DesktopIntent::CloseShotZoom);
        assert!(!st.shot_zoom_open().get_untracked());

        st.dispatch(DesktopIntent::OpenShotZoom { from_all: true });
        assert!(!st.shot_zoom_open().get_untracked());
        st.mobile
            .mobile_all_shot_uri
            .set("data:image/png;base64,iVBORw0KGgo=".to_string());
        st.dispatch(DesktopIntent::OpenShotZoom { from_all: true });
        assert!(st.shot_zoom_open().get_untracked());
        assert!(st.mobile_sel_from_all().get_untracked());
        st.dispatch(DesktopIntent::CloseShotZoom);
        assert!(!st.shot_zoom_open().get_untracked());
    });
}

#[test]
fn dispatch_diff_filter_and_settings_intents() {
    let _serial = perf_serial_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = EngineConfig::new(Root::of::<PerfRoot>());
    cfg.viewport = Size::new(px(800.0), px(600.0));
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    let mut app = Headless::start(cfg).expect("start headless harness");
    app.first_render().expect("first render");

    run_on_perf(&mut app, |st| {
        // Diff controls: Task target
        st.dispatch(DesktopIntent::SetDiffShowAll {
            target: DiffTarget::Task,
            show_all: true,
        });
        assert!(st.diff_all_files().get_untracked());
        st.dispatch(DesktopIntent::SetDiffLayout {
            target: DiffTarget::Task,
            layout: "split".into(),
        });
        assert_eq!(st.diff_layout().get_untracked(), "split");
        st.dispatch(DesktopIntent::SelectDiffFile {
            target: DiffTarget::Task,
            index: 3,
        });
        assert!(!st.diff_all_files().get_untracked());
        assert_eq!(st.diff_sel().get_untracked(), 3);

        // Diff controls: MR target
        st.dispatch(DesktopIntent::SetDiffShowAll {
            target: DiffTarget::Mr,
            show_all: true,
        });
        assert!(st.mr_all_files().get_untracked());
        st.dispatch(DesktopIntent::SetDiffLayout {
            target: DiffTarget::Mr,
            layout: "unified".into(),
        });
        assert_eq!(st.mr_diff_layout().get_untracked(), "unified");
        st.dispatch(DesktopIntent::SelectDiffFile {
            target: DiffTarget::Mr,
            index: 2,
        });
        assert!(!st.mr_all_files().get_untracked());
        assert_eq!(st.mr_diff_sel().get_untracked(), 2);

        st.diff.diff_review_open.set(true);
        st.dispatch(DesktopIntent::CloseDiffReview);
        assert!(!st.diff_review_open().get_untracked());

        // Filters & subtabs
        st.dispatch(DesktopIntent::SetBoardFilter("failed".into()));
        assert_eq!(st.board_filter().get_untracked(), "failed");
        st.dispatch(DesktopIntent::SetCtxSubtab("capsule".into()));
        assert_eq!(st.ctx_subtab().get_untracked(), "capsule");
        st.dispatch(DesktopIntent::SetCapsuleDriver("codex".into()));
        assert_eq!(st.capsule_driver().get_untracked(), "codex");
        st.dispatch(DesktopIntent::SetMrStateFilter("merged".into()));
        assert_eq!(st.mr_state_filter().get_untracked(), "merged");
        st.dispatch(DesktopIntent::SetPoolSubtab("devices".into()));
        assert_eq!(st.pool_subtab().get_untracked(), "devices");
        st.dispatch(DesktopIntent::SetMobilePlatformFilter("ios".into()));
        assert_eq!(st.mobile_platform_filter().get_untracked(), "ios");
        st.dispatch(DesktopIntent::SetSteerMode("followup".into()));
        assert_eq!(st.steer_mode().get_untracked(), "followup");

        // Settings & security
        let insecure_before = st.remote_insecure().get_untracked();
        st.dispatch(DesktopIntent::ToggleRemoteInsecure);
        assert_eq!(st.remote_insecure().get_untracked(), !insecure_before);
        st.dispatch(DesktopIntent::SetMintPreset("admin".into()));
        assert_eq!(st.mint_preset().get_untracked(), "admin");
        st.settings.step_up_open.set(true);
        st.dispatch(DesktopIntent::CloseStepUp);
        assert!(!st.step_up_open().get_untracked());
        st.dispatch(DesktopIntent::SetPolicyRuleScope("workspace".into()));
        assert_eq!(st.policy_rule_scope().get_untracked(), "workspace");
    });
}

#[test]
fn draft_status_enums_and_messages() {
    assert_eq!(DraftStepStatus::Idle.message(), "");
    assert_eq!(
        DraftStepStatus::InProgress("正在提交…".into()).message(),
        "正在提交…"
    );
    assert_eq!(
        DraftStepStatus::Succeeded("✓ 已推送".into()).message(),
        "✓ 已推送"
    );
    assert_eq!(
        DraftStepStatus::Failed("推送失败: denied".into()).message(),
        "推送失败: denied"
    );

    assert_eq!(DraftMrResult::Idle.message(), "");
    assert_eq!(
        DraftMrResult::Succeeded("已创建 Draft PR: https://example/pr/1".into()).message(),
        "已创建 Draft PR: https://example/pr/1"
    );
    assert_eq!(
        DraftMrResult::Failed("创建失败: auth".into()).message(),
        "创建失败: auth"
    );
}

#[test]
fn resolve_terminal_cwd_priority_and_home_fallback() {
    let _serial = perf_serial_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = EngineConfig::new(Root::of::<PerfRoot>());
    cfg.viewport = Size::new(px(800.0), px(600.0));
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    let mut app = Headless::start(cfg).expect("start headless harness");
    app.first_render().expect("first render");

    run_on_perf(&mut app, |st| {
        // 1. Explicit override wins over ledger/overview/HOME.
        assert_eq!(
            st.resolve_terminal_cwd(Some("/tmp/override")),
            "/tmp/override"
        );

        // 2. Empty override falls back to matching ledger effective_cwd / cwd.
        let mut mission = Mission::default();
        mission.task.id = "task-1".to_string();
        mission.task.effective_cwd = "/workspace/effective".to_string();
        mission.task.cwd = "/workspace/raw".to_string();
        st.nav.selected_id.set("task-1".to_string());
        st.mission.ledger.set(Arc::new(mission));
        assert_eq!(st.resolve_terminal_cwd(Some("")), "/workspace/effective");
        assert_eq!(st.resolve_terminal_cwd(None), "/workspace/effective");

        // 3. When ledger has no cwd, falls back to HOME (or "/").
        st.mission.ledger.set(Arc::new(Mission::default()));
        st.nav.selected_id.set(String::new());
        let expected_home = std::env::var("HOME").unwrap_or_else(|_| "/".to_string());
        assert_eq!(st.resolve_terminal_cwd(None), expected_home);
    });
}

#[test]
fn lifecycle_busy_guards_duplicates_isolates_tasks_and_clears_on_error() {
    let _serial = perf_serial_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = EngineConfig::new(Root::of::<PerfRoot>());
    cfg.viewport = Size::new(px(800.0), px(600.0));
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    let mut app = Headless::start(cfg).expect("start headless harness");
    app.first_render().expect("first render");

    // 1. Per-task busy acquisition, duplicate rejection, and multi-task isolation
    run_on_perf(&mut app, |st| {
        assert!(st.try_begin_lifecycle_action("task_a", "verify"));
        assert!(!st.try_begin_lifecycle_action("task_a", "pause"));
        assert_eq!(st.task_lifecycle_busy_action("task_a"), Some("verify"));
        assert!(st.is_task_lifecycle_busy("task_a"));

        // Different task is independent
        assert!(st.try_begin_lifecycle_action("task_b", "pause"));
        assert_eq!(st.task_lifecycle_busy_action("task_b"), Some("pause"));

        st.finish_lifecycle_action("task_a");
        assert!(!st.is_task_lifecycle_busy("task_a"));
        assert_eq!(st.task_lifecycle_busy_action("task_b"), Some("pause"));
        st.finish_lifecycle_action("task_b");
        assert!(!st.is_task_lifecycle_busy("task_b"));
    });

    // 2. Error-path cleanup when transport fails (BRIDGE_UNAVAILABLE / RPC error)
    run_on_perf(&mut app, |st| {
        st.infra
            .transport
            .lock()
            .unwrap()
            .replace(Arc::new(FailingBridgeTransport { last_err: None }));
        st.run_verify("task_err");
    });
    pump_perf(&mut app);
    run_on_perf(&mut app, |st| {
        assert!(
            !st.is_task_lifecycle_busy("task_err"),
            "lifecycle_busy must clear on RPC error"
        );
    });

    // 3. Error-path cleanup when no transport is configured
    run_on_perf(&mut app, |st| {
        st.infra.transport.lock().unwrap().take();
        st.interrupt_turn("task_none");
        st.pause_or_resume_task("task_none", true);
        st.retry_task("task_none");
        st.set_task_archived("task_none", true);
        assert!(
            !st.is_task_lifecycle_busy("task_none"),
            "lifecycle_busy must clear immediately when transport is absent"
        );
    });
}

#[test]
fn mobile_load_state_errors_scoped_selection_and_device_busy_guards() {
    let _serial = perf_serial_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = EngineConfig::new(Root::of::<PerfRoot>());
    cfg.viewport = Size::new(px(800.0), px(600.0));
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    let mut app = Headless::start(cfg).expect("start headless harness");
    app.first_render().expect("first render");

    // 1. RPC failures record LoadState::Error for both mobile_devices and mobile_all_runs
    run_on_perf(&mut app, |st| {
        st.infra
            .transport
            .lock()
            .unwrap()
            .replace(Arc::new(FailingBridgeTransport { last_err: None }));
        st.mobile.mobile_devices.set(Vec::new());
        st.mobile.mobile_all_runs.set(Vec::new());
        st.load_mobile_devices();
        st.load_recent_mobile_runs();
    });
    pump_perf(&mut app);
    run_on_perf(&mut app, |st| {
        assert!(
            st.mobile.mobile_devices_state.get_untracked().is_error(),
            "mobile_devices_state must record Error on RPC failure"
        );
        assert!(
            st.mobile.mobile_all_runs_state.get_untracked().is_error(),
            "mobile_all_runs_state must record Error on RPC failure"
        );
    });

    // 2. Scoped screenshot selection stays isolated between Task Verify and Pool
    run_on_perf(&mut app, |st| {
        st.mobile
            .mobile_shot_uri
            .set("file:///tmp/task-shot.png".into());
        st.mobile.mobile_sel_run.set(1);
        st.mobile.mobile_sel_shot.set(2);

        st.mobile
            .mobile_all_shot_uri
            .set("file:///tmp/pool-shot.png".into());
        st.mobile.mobile_all_sel_run.set(0);
        st.mobile.mobile_all_sel_shot.set(0);

        // Reconciling empty task runs clears only Task Verify state, leaving Pool intact
        st.reconcile_mobile_selection(false, &[]);
        assert!(st.mobile.mobile_shot_uri.get_untracked().is_empty());
        assert_eq!(st.mobile.mobile_sel_run.get_untracked(), 0);
        assert_eq!(st.mobile.mobile_sel_shot.get_untracked(), 0);
        assert_eq!(
            st.mobile.mobile_all_shot_uri.get_untracked(),
            "file:///tmp/pool-shot.png"
        );
    });

    // 3. Per-device busy guard rejects duplicates and clears on error
    run_on_perf(&mut app, |st| {
        assert!(st.try_begin_mobile_device_action("ios:UDID-1", "boot"));
        assert!(!st.try_begin_mobile_device_action("ios:UDID-1", "shutdown"));
        assert!(st.try_begin_mobile_device_action("ios:UDID-2", "shutdown"));
        st.finish_mobile_device_action("ios:UDID-1");
        st.finish_mobile_device_action("ios:UDID-2");

        st.infra.transport.lock().unwrap().take();
        st.boot_mobile("ios:UDID-1");
        st.shutdown_mobile("ios:UDID-2");
        assert!(st.mobile_device_busy_action("ios:UDID-1").is_none());
        assert!(st.mobile_device_busy_action("ios:UDID-2").is_none());
    });
}

struct RecordingRpcTransport {
    calls: Arc<Mutex<Vec<String>>>,
    inflight: Arc<AtomicUsize>,
    max_concurrent: Arc<AtomicUsize>,
    delay_ms: u64,
    tpl_head_version: Arc<AtomicUsize>,
    tpl_returned_versions: Arc<AtomicUsize>,
    instance_supported: Arc<AtomicBool>,
    mission_mode: Arc<Mutex<String>>,
    history_delay_by_task: Arc<Mutex<std::collections::HashMap<String, u64>>>,
}

impl RecordingRpcTransport {
    fn new(delay_ms: u64) -> Self {
        Self {
            calls: Arc::new(Mutex::new(Vec::new())),
            inflight: Arc::new(AtomicUsize::new(0)),
            max_concurrent: Arc::new(AtomicUsize::new(0)),
            delay_ms,
            tpl_head_version: Arc::new(AtomicUsize::new(10)),
            tpl_returned_versions: Arc::new(AtomicUsize::new(10)),
            instance_supported: Arc::new(AtomicBool::new(true)),
            mission_mode: Arc::new(Mutex::new("workflow".to_string())),
            history_delay_by_task: Arc::new(Mutex::new(std::collections::HashMap::new())),
        }
    }

    fn record(&self, method: &str) {
        self.calls.lock().unwrap().push(method.to_string());
    }
}

impl RpcTransport for RecordingRpcTransport {
    fn call(&self, method: &str, params: Value, _timeout: Duration) -> Result<Value, RpcError> {
        self.record(method);
        let cur = self.inflight.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_concurrent.fetch_max(cur, Ordering::SeqCst);
        let extra_delay = if method == "workflow.history" {
            let tid = params
                .get("taskId")
                .and_then(Value::as_str)
                .unwrap_or_default();
            self.history_delay_by_task
                .lock()
                .unwrap()
                .get(tid)
                .copied()
                .unwrap_or(self.delay_ms)
        } else {
            self.delay_ms
        };
        if extra_delay > 0 {
            std::thread::sleep(Duration::from_millis(extra_delay));
        }
        self.inflight.fetch_sub(1, Ordering::SeqCst);

        match method {
            "workflow.getTemplate" => {
                let hv = self.tpl_head_version.load(Ordering::SeqCst) as i64;
                let ret = self.tpl_returned_versions.load(Ordering::SeqCst) as i64;
                let versions: Vec<Value> = (1..=ret)
                    .rev()
                    .map(|v| json!({ "version": v, "note": format!("v{v}"), "createdAt": 1000 + v, "nodeCount": 1 }))
                    .collect();
                Ok(json!({
                    "template": {
                        "id": params.get("id").and_then(Value::as_str).unwrap_or("tpl-1"),
                        "name": "Template One",
                        "description": "",
                        "category": "custom",
                        "tags": [],
                        "builtin": false,
                        "headVersion": hv,
                        "updatedAt": 2000,
                        "publishedSpec": {
                            "name": "Template One",
                            "maxParallel": 3,
                            "nodes": [{ "id": "n1", "title": "N1", "kind": "command", "command": "echo hi" }]
                        },
                        "layout": {}
                    },
                    "versions": versions
                }))
            }
            "workflow.listTemplateVersions" => {
                let hv = self.tpl_head_version.load(Ordering::SeqCst) as i64;
                let versions: Vec<Value> = (1..=hv)
                    .rev()
                    .map(|v| json!({ "version": v, "note": format!("v{v}"), "createdAt": 1000 + v, "nodeCount": 1 }))
                    .collect();
                Ok(json!({ "versions": versions }))
            }
            "workflow.getGraph" => {
                let tid = params
                    .get("taskId")
                    .and_then(Value::as_str)
                    .unwrap_or("task-1");
                let supported = self.instance_supported.load(Ordering::SeqCst);
                let resp = GetGraphResp {
                    task_id: tid.to_string(),
                    mode: if supported {
                        "workflow".to_string()
                    } else {
                        "autonomy".to_string()
                    },
                    supported,
                    graph_version: 3,
                    max_parallel: 3,
                    name: "Live Flow".to_string(),
                    nodes: if supported {
                        vec![NodeViewDto {
                            node_id: "n1".to_string(),
                            id: "n1".to_string(),
                            title: "N1".to_string(),
                            kind: "command".to_string(),
                            status: "pending".to_string(),
                            ..NodeViewDto::default()
                        }]
                    } else {
                        Vec::new()
                    },
                    ..GetGraphResp::default()
                };
                Ok(serde_json::to_value(resp).expect("serialize GetGraphResp"))
            }
            "workflow.history" => {
                let tid = params
                    .get("taskId")
                    .and_then(Value::as_str)
                    .unwrap_or("task-1");
                Ok(json!({
                    "versions": [{
                        "graphVersion": if tid == "task-a" { 1 } else { 2 },
                        "reason": format!("history-for-{tid}"),
                        "createdAt": 1000
                    }]
                }))
            }
            "workstation.mission" => {
                let tid = params
                    .get("taskId")
                    .and_then(Value::as_str)
                    .unwrap_or("task-wf");
                let mode = self.mission_mode.lock().unwrap().clone();
                let task = TaskRecord {
                    id: tid.to_string(),
                    title: "WF Mission".to_string(),
                    objective: "obj".to_string(),
                    status: "running".to_string(),
                    mode: mode.clone(),
                    driver_kind: "omp-rpc".to_string(),
                    cwd: "/tmp".to_string(),
                    effective_cwd: "/tmp".to_string(),
                    isolation_mode: "in-place".to_string(),
                    autonomy_profile: "A2".to_string(),
                    attempt: 1,
                    max_attempts: 4,
                    ..TaskRecord::default()
                };
                Ok(json!({
                    "task": task,
                    "mode": mode,
                    "phaseText": "running"
                }))
            }
            "context.events" => Ok(json!({"events": []})),
            "bridge.subscribe" | "live.subscribe" => Ok(json!({"ok": true})),
            _ => Ok(json!({})),
        }
    }

    fn is_connected(&self) -> bool {
        true
    }
    fn kind_label(&self) -> String {
        "recording-mock".into()
    }
    fn endpoint_label(&self) -> String {
        "mock://recording".into()
    }
    fn close(&self) {}
}

fn read_on_perf<R: Send + 'static>(
    app: &mut Headless,
    f: impl FnOnce(&Store) -> R + Send + 'static,
) -> R {
    let out: Arc<Mutex<Option<R>>> = Arc::new(Mutex::new(None));
    let out_c = out.clone();
    run_on_perf(app, move |st| {
        *out_c.lock().unwrap() = Some(f(st));
    });
    out.lock().unwrap().take().expect("read_on_perf ran")
}

fn pump_until(app: &mut Headless, max_ms: u64, cond: impl FnMut(&Store) -> bool + Send + 'static) {
    // Poll using small sleeps and pump_perf until condition is met or timeout.
    let start = Instant::now();
    let cond = Arc::new(Mutex::new(cond));
    while start.elapsed() < Duration::from_millis(max_ms) {
        pump_perf(app);
        let c = cond.clone();
        let done = read_on_perf(app, move |st| (c.lock().unwrap())(st));
        if done {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn workflow_studio_rpc_dedup_and_parallel_scheduling() {
    let _serial = perf_serial_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = EngineConfig::new(Root::of::<PerfRoot>());
    cfg.viewport = Size::new(px(800.0), px(600.0));
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    let mut app = Headless::start(cfg).expect("start headless harness");
    app.first_render().expect("first render");

    let tr = Arc::new(RecordingRpcTransport::new(10));
    let tr_clone = tr.clone();
    run_on_perf(&mut app, move |st| {
        st.infra.transport.lock().unwrap().replace(tr_clone);
    });

    // 1. Template load with 10 versions (<= 20): 1 RPC (workflow.getTemplate), 0 listTemplateVersions.
    tr.calls.lock().unwrap().clear();
    tr.tpl_head_version.store(10, Ordering::SeqCst);
    tr.tpl_returned_versions.store(10, Ordering::SeqCst);
    let t0 = Instant::now();
    run_on_perf(&mut app, |st| st.load_studio_template("tpl-10"));
    pump_until(&mut app, 500, |st| {
        st.wf_studio.versions.get_untracked().len() == 10 && !st.wf_studio.busy.get_untracked()
    });
    let tpl_10_ms = t0.elapsed().as_millis();
    let calls_10 = tr.calls.lock().unwrap().clone();
    assert_eq!(
        calls_10,
        vec!["workflow.getTemplate".to_string()],
        "template with <=20 versions must not issue workflow.listTemplateVersions"
    );

    // 1b. studio_refresh_head_version_only with 10 versions: 1 RPC, populates versions.
    tr.calls.lock().unwrap().clear();
    run_on_perf(&mut app, |st| {
        st.wf_studio.versions.set(Vec::new());
        st.studio_refresh_head_version_only();
    });
    pump_until(&mut app, 500, |st| {
        st.wf_studio.versions.get_untracked().len() == 10
    });
    assert_eq!(
        *tr.calls.lock().unwrap(),
        vec!["workflow.getTemplate".to_string()],
        "head sync with <=20 versions must populate versions without listTemplateVersions"
    );

    // 2. Template load with 25 versions (> 20 returned): dispatches listTemplateVersions.
    tr.calls.lock().unwrap().clear();
    tr.tpl_head_version.store(25, Ordering::SeqCst);
    tr.tpl_returned_versions.store(20, Ordering::SeqCst);
    run_on_perf(&mut app, |st| st.load_studio_template("tpl-25"));
    pump_until(&mut app, 500, |st| {
        st.wf_studio.versions.get_untracked().len() == 25
    });
    assert_eq!(
        *tr.calls.lock().unwrap(),
        vec![
            "workflow.getTemplate".to_string(),
            "workflow.listTemplateVersions".to_string()
        ],
        "template with >20 versions must fetch extended versions"
    );

    // 3. load_studio_instance dispatches workflow.getGraph and workflow.history concurrently in 1 RTT.
    tr.calls.lock().unwrap().clear();
    tr.max_concurrent.store(0, Ordering::SeqCst);
    tr.instance_supported.store(true, Ordering::SeqCst);
    let t_inst = Instant::now();
    run_on_perf(&mut app, |st| st.load_studio_instance("task-inst-1"));
    pump_until(&mut app, 500, |st| {
        !st.wf_studio.busy.get_untracked() && !st.wf_studio.graph_history.get_untracked().is_empty()
    });
    let inst_ms = t_inst.elapsed().as_millis();
    assert!(
        tr.max_concurrent.load(Ordering::SeqCst) >= 2,
        "load_studio_instance must dispatch workflow.getGraph and workflow.history concurrently"
    );

    // 3b. Rapid instance switch ignores stale slower history response.
    tr.history_delay_by_task
        .lock()
        .unwrap()
        .insert("task-a".to_string(), 60);
    tr.history_delay_by_task
        .lock()
        .unwrap()
        .insert("task-b".to_string(), 5);
    run_on_perf(&mut app, |st| {
        st.load_studio_instance("task-a");
        st.load_studio_instance("task-b");
    });
    std::thread::sleep(Duration::from_millis(90));
    pump_perf(&mut app);
    run_on_perf(&mut app, |st| {
        let hist = st.wf_studio.graph_history.get_untracked();
        assert_eq!(hist.len(), 1);
        assert_eq!(hist[0].reason, "history-for-task-b");
    });

    // 3c. supported == false clears graph_history.
    tr.history_delay_by_task.lock().unwrap().clear();
    tr.instance_supported.store(false, Ordering::SeqCst);
    run_on_perf(&mut app, |st| st.load_studio_instance("task-unsupported"));
    pump_until(&mut app, 500, |st| {
        !st.wf_studio.busy.get_untracked() && !st.wf_studio.instance_supported.get_untracked()
    });
    run_on_perf(&mut app, |st| {
        assert!(
            st.wf_studio.graph_history.get_untracked().is_empty(),
            "graph_history must be cleared when workflow.getGraph returns supported=false"
        );
    });

    // 4. Cached workflow task switch dispatches workstation.mission + workflow.getGraph concurrently (1 graph RPC).
    tr.calls.lock().unwrap().clear();
    tr.max_concurrent.store(0, Ordering::SeqCst);
    tr.instance_supported.store(true, Ordering::SeqCst);
    *tr.mission_mode.lock().unwrap() = "workflow".to_string();
    let t_wf = Instant::now();
    run_on_perf(&mut app, |st| {
        let mut ov = Overview::default();
        ov.missions.push(TaskSummary {
            id: "task-wf-cached".to_string(),
            mode: "workflow".to_string(),
            ..TaskSummary::default()
        });
        st.nav.overview.set(Arc::new(ov));
        st.nav.selected_id.set("task-wf-cached".to_string());
        st.wf.wf_graph_nodes.set(Vec::new());
        st.wf.wf_graph_supported.set(false);
        st.refresh_ledger();
    });
    pump_until(&mut app, 500, |st| {
        st.wf.wf_graph_supported.get_untracked()
            && st.mission.ledger.get_untracked().task.id == "task-wf-cached"
    });
    let wf_ms = t_wf.elapsed().as_millis();
    let wf_calls = tr.calls.lock().unwrap().clone();
    assert_eq!(
        wf_calls
            .iter()
            .filter(|m| m.as_str() == "workflow.getGraph")
            .count(),
        1,
        "cached workflow task switch must issue exactly 1 workflow.getGraph RPC, got {wf_calls:?}"
    );
    assert!(
        tr.max_concurrent.load(Ordering::SeqCst) >= 2,
        "cached workflow task switch must run workstation.mission and workflow.getGraph concurrently"
    );

    // 4b. Uncached workflow task still falls back to loading workflow.getGraph in mission callback.
    tr.calls.lock().unwrap().clear();
    run_on_perf(&mut app, |st| {
        st.nav.overview.set(Arc::new(Overview::default()));
        st.nav.selected_id.set("task-wf-uncached".to_string());
        st.wf.wf_graph_nodes.set(Vec::new());
        st.wf.wf_graph_supported.set(false);
        st.refresh_ledger();
    });
    pump_until(&mut app, 500, |st| {
        st.wf.wf_graph_supported.get_untracked()
            && st.mission.ledger.get_untracked().task.id == "task-wf-uncached"
    });
    assert_eq!(
        tr.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|m| m.as_str() == "workflow.getGraph")
            .count(),
        1,
        "uncached workflow task must fall back to loading workflow.getGraph"
    );

    // 4c. Stale cached workflow task whose mode changed to non-workflow clears wf_graph_supported & wf_graph_nodes.
    *tr.mission_mode.lock().unwrap() = "autonomy".to_string();
    run_on_perf(&mut app, |st| {
        let mut ov = Overview::default();
        ov.missions.push(TaskSummary {
            id: "task-mode-changed".to_string(),
            mode: "workflow".to_string(),
            ..TaskSummary::default()
        });
        st.nav.overview.set(Arc::new(ov));
        st.nav.selected_id.set("task-mode-changed".to_string());
        st.wf.wf_graph_nodes.set(Vec::new());
        st.wf.wf_graph_supported.set(false);
        st.refresh_ledger();
    });
    pump_until(&mut app, 500, |st| {
        st.mission.ledger.get_untracked().task.id == "task-mode-changed"
    });
    run_on_perf(&mut app, |st| {
        assert!(!st.wf.wf_graph_supported.get_untracked());
        assert!(st.wf.wf_graph_nodes.get_untracked().is_empty());
    });

    println!(
        "RPC BENCHMARK (10ms/RPC mock): tpl_10_ms={tpl_10_ms}ms inst_load_ms={inst_ms}ms wf_task_switch_ms={wf_ms}ms"
    );
}

struct ShotMockTransport {
    rpc_calls: Arc<AtomicUsize>,
    payloads: Arc<Mutex<std::collections::HashMap<String, (String, u64)>>>,
}

impl RpcTransport for ShotMockTransport {
    fn call(&self, method: &str, params: Value, _timeout: Duration) -> Result<Value, RpcError> {
        if method == "mobile.artifact" {
            self.rpc_calls.fetch_add(1, Ordering::SeqCst);
            let path = params
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let entry = self.payloads.lock().unwrap().get(&path).cloned();
            if let Some((b64, delay_ms)) = entry {
                if delay_ms > 0 {
                    std::thread::sleep(Duration::from_millis(delay_ms));
                }
                return Ok(json!({ "path": path, "base64": b64 }));
            }
            return Err(RpcError::new("NOT_FOUND", "shot missing"));
        }
        Ok(json!({}))
    }
    fn is_connected(&self) -> bool {
        true
    }
    fn kind_label(&self) -> String {
        "shot-mock".into()
    }
    fn endpoint_label(&self) -> String {
        "mock://shot".into()
    }
    fn close(&self) {}
}

#[test]
fn mobile_screenshot_off_thread_decode_cache_and_stale_guard() {
    let _serial = perf_serial_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = EngineConfig::new(Root::of::<PerfRoot>());
    cfg.viewport = Size::new(px(800.0), px(600.0));
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    let mut app = Headless::start(cfg).expect("start headless harness");
    app.first_render().expect("first render");

    let rpc_calls = Arc::new(AtomicUsize::new(0));
    let payloads = Arc::new(Mutex::new(std::collections::HashMap::new()));

    // 1. 12 MB payload for off-thread decode + timing check.
    let big_bytes = vec![0x89u8; 12 * 1024 * 1024];
    let big_b64 = STANDARD.encode(&big_bytes);
    let small_a_b64 = STANDARD.encode(b"fake-png-bytes-alpha-unique-1");
    let small_b_b64 = STANDARD.encode(b"fake-png-bytes-beta-unique-2");

    {
        let mut p = payloads.lock().unwrap();
        p.insert("shots/big.png".to_string(), (big_b64, 0));
        p.insert("shots/slow_a.png".to_string(), (small_a_b64, 60));
        p.insert("shots/fast_b.png".to_string(), (small_b_b64, 0));
        p.insert(
            "shots/bad.png".to_string(),
            ("!!!not-valid-base64!!!".to_string(), 0),
        );
    }

    let tr = Arc::new(ShotMockTransport {
        rpc_calls: rpc_calls.clone(),
        payloads: payloads.clone(),
    });
    run_on_perf(&mut app, move |st| {
        st.infra.transport.lock().unwrap().replace(tr);
        st.infra.screenshots.paths.lock().unwrap().clear();
        st.mobile.mobile_shot_uri.set(String::new());
    });

    // Dispatch on UI thread must return immediately (off-thread decode).
    let ui_dispatch_us = read_on_perf(&mut app, |st| {
        let t0 = Instant::now();
        st.select_mobile_shot("shots/big.png");
        t0.elapsed().as_micros()
    });
    pump_until(&mut app, 3000, |st| {
        !st.mobile.mobile_shot_uri.get_untracked().is_empty()
    });
    let first_uri = read_on_perf(&mut app, |st| st.mobile.mobile_shot_uri.get_untracked());
    assert!(first_uri.starts_with("file://"));
    assert_eq!(rpc_calls.load(Ordering::SeqCst), 1);
    let first_file = std::path::PathBuf::from(first_uri.trim_start_matches("file://"));
    assert!(first_file.exists());
    let mtime_before = std::fs::metadata(&first_file).unwrap().modified().unwrap();
    println!(
        "SCREENSHOT 12MB OFF-THREAD BENCHMARK: ui_dispatch_us={ui_dispatch_us}us file={}",
        first_file.display()
    );

    // 2. Second selection hits memory cache with ZERO RPC calls.
    run_on_perf(&mut app, |st| {
        st.mobile.mobile_shot_uri.set(String::new());
        st.select_mobile_shot("shots/big.png");
    });
    pump_until(&mut app, 1000, |st| {
        !st.mobile.mobile_shot_uri.get_untracked().is_empty()
    });
    assert_eq!(
        rpc_calls.load(Ordering::SeqCst),
        1,
        "second selection of cached screenshot must issue 0 RPC calls"
    );

    // 3. Clearing memory cache still hits disk cache and skips std::fs::write (mtime unchanged).
    std::thread::sleep(Duration::from_millis(20));
    run_on_perf(&mut app, |st| {
        st.infra.screenshots.paths.lock().unwrap().clear();
        st.mobile.mobile_shot_uri.set(String::new());
        st.select_mobile_shot("shots/big.png");
    });
    pump_until(&mut app, 3000, |st| {
        !st.mobile.mobile_shot_uri.get_untracked().is_empty()
    });
    let mtime_after = std::fs::metadata(&first_file).unwrap().modified().unwrap();
    assert_eq!(
        mtime_before, mtime_after,
        "disk cache hit must skip rewriting existing shot-<hash>.png"
    );

    // 4. Rapid selection drops stale slow response.
    run_on_perf(&mut app, |st| {
        st.mobile.mobile_shot_uri.set(String::new());
        st.select_mobile_shot("shots/slow_a.png");
        st.select_mobile_shot("shots/fast_b.png");
    });
    std::thread::sleep(Duration::from_millis(90));
    pump_perf(&mut app);
    let expected_b_hash = hex::encode(&Sha256::digest(b"fake-png-bytes-beta-unique-2")[..8]);
    let final_uri = read_on_perf(&mut app, |st| st.mobile.mobile_shot_uri.get_untracked());
    assert!(
        final_uri.contains(&expected_b_hash),
        "rapid selection must display latest shot_b, got {final_uri}"
    );

    // 5. Invalid base64 sets exact notice.
    run_on_perf(&mut app, |st| {
        st.conn.notice.set(String::new());
        st.select_mobile_shot("shots/bad.png");
    });
    pump_until(&mut app, 1000, |st| {
        !st.conn.notice.get_untracked().is_empty()
    });
    let bad_notice = read_on_perf(&mut app, |st| st.conn.notice.get_untracked());
    assert_eq!(bad_notice, "截图 base64 解码失败");

    // 6. Missing transport preserves BRIDGE_UNAVAILABLE error code and exact notice.
    run_on_perf(&mut app, |st| {
        st.infra.transport.lock().unwrap().take();
        st.infra.screenshots.paths.lock().unwrap().clear();
        st.conn.notice.set(String::new());
        st.select_mobile_shot("shots/uncached.png");
    });
    pump_until(&mut app, 1000, |st| {
        !st.conn.notice.get_untracked().is_empty()
    });
    let missing_notice = read_on_perf(&mut app, |st| st.conn.notice.get_untracked());
    assert_eq!(
        missing_notice, "加载截图失败: 未连接",
        "missing transport must preserve exact rpc_silent notice"
    );
    match crate::state::mobile_pool::resolve_mobile_shot_blocking(
        "shots/uncached.png",
        None,
        None,
        &std::env::temp_dir(),
    ) {
        Err(crate::state::mobile_pool::ShotLoadError::Rpc(err)) => {
            assert_eq!(err.code, "BRIDGE_UNAVAILABLE");
            assert_eq!(err.message, "未连接");
        }
        other => panic!("expected BRIDGE_UNAVAILABLE Rpc error, got {other:?}"),
    }

    let _ = std::fs::remove_file(&first_file);
}
