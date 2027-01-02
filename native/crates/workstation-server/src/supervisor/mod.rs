pub(crate) mod clock;
mod driver_registry;
mod engine;
pub(crate) mod helpers;
mod lifecycle;
mod runtime;
mod ui_gates;
mod workflow_ops;

pub use clock::{Clock, SleepFuture, SystemClock};
pub use driver_registry::{AgentDriver, AgentDriverRegistry};
pub use lifecycle::{ForkTaskOptions, WorktreeCleanupOptions};
pub(in crate::supervisor) use runtime::LoopGuard;
pub use runtime::{LoopLifecycle, RuntimeFlags, TaskRuntime};

use crate::store::Store;
use crate::types::*;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use tokio::sync::{Mutex, broadcast, watch};
use workstation_application::policy;

pub struct Supervisor {
    pub runtimes: Mutex<HashMap<String, Arc<TaskRuntime>>>,
    rt_index: parking_lot::Mutex<HashMap<String, Weak<TaskRuntime>>>,
    pub gate_tx: broadcast::Sender<GateRecord>,
    pub home: PathBuf,
    pub default_omp_bin: Option<String>,
    pub driver_registry: Arc<AgentDriverRegistry>,
    pub clock: Arc<dyn Clock>,
    pub driver_env_extra: std::sync::Mutex<HashMap<String, String>>,
    pub local_trusted_tasks: std::sync::Mutex<std::collections::HashSet<String>>,
    pub gate_timeout_ms: u64,
    pub checkpoint_retention_limit: AtomicUsize,
    pub ephemeral_secret_inputs: parking_lot::Mutex<HashMap<String, String>>,
}

impl Supervisor {
    pub fn new(home: PathBuf, default_omp_bin: Option<String>) -> Self {
        Self::with_registry(
            home,
            default_omp_bin,
            Arc::new(AgentDriverRegistry::with_builtins()),
        )
    }

    pub(crate) fn with_registry(
        home: PathBuf,
        default_omp_bin: Option<String>,
        driver_registry: Arc<AgentDriverRegistry>,
    ) -> Self {
        Self::with_registry_and_clock(
            home,
            default_omp_bin,
            driver_registry,
            Arc::new(SystemClock),
        )
    }

    pub(crate) fn with_registry_and_clock(
        home: PathBuf,
        default_omp_bin: Option<String>,
        driver_registry: Arc<AgentDriverRegistry>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        let (gate_tx, _) = broadcast::channel(4096);
        let default_retention = std::env::var("WORKSTATION_CHECKPOINT_RETENTION")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|&n| n > 0)
            .unwrap_or(50);
        Self {
            runtimes: Mutex::new(HashMap::new()),
            rt_index: parking_lot::Mutex::new(HashMap::new()),
            gate_tx,
            home,
            default_omp_bin,
            driver_registry,
            clock,
            driver_env_extra: std::sync::Mutex::new(HashMap::new()),
            local_trusted_tasks: std::sync::Mutex::new(std::collections::HashSet::new()),
            gate_timeout_ms: 15 * 60_000,
            checkpoint_retention_limit: AtomicUsize::new(default_retention),
            ephemeral_secret_inputs: parking_lot::Mutex::new(HashMap::new()),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    pub(crate) fn store_ephemeral_secret_input(&self, gate_id: &str, value: String) {
        self.ephemeral_secret_inputs
            .lock()
            .insert(gate_id.to_string(), value);
    }

    pub fn take_ephemeral_secret_input(&self, gate_id: &str) -> Option<String> {
        self.ephemeral_secret_inputs.lock().remove(gate_id)
    }

    pub(crate) fn authorize_local_task(&self, task_id: &str) {
        self.local_trusted_tasks
            .lock()
            .unwrap()
            .insert(task_id.to_string());
    }

    pub(crate) fn is_local_trusted(&self, task_id: &str) -> bool {
        self.local_trusted_tasks.lock().unwrap().contains(task_id)
    }

    pub(crate) fn effective_verify_policy_profile<'a>(
        &self,
        task_id: &str,
        task_profile: &'a str,
    ) -> &'a str {
        if self.is_local_trusted(task_id) && policy::autonomy_rank(task_profile) < 3 {
            "A3"
        } else {
            task_profile
        }
    }

    pub fn set_checkpoint_retention_limit(&self, limit: usize) {
        self.checkpoint_retention_limit
            .store(limit.max(1), Ordering::SeqCst);
    }

    pub(crate) fn notify_gate_resolved(&self, gate: GateRecord) {
        let _ = self.gate_tx.send(gate);
    }

    pub(crate) async fn is_turn_in_flight(&self, task_id: &str) -> bool {
        let map = self.runtimes.lock().await;
        map.get(task_id)
            .map(|r| {
                r.flags.turn_in_flight.load(Ordering::SeqCst)
                    || r.flags.loop_running.load(Ordering::SeqCst)
            })
            .unwrap_or(false)
    }

    pub(crate) fn publish_task_status(&self, task_id: &str, status: &str) {
        let rt_opt = self.rt_index.lock().get(task_id).and_then(|w| w.upgrade());
        if let Some(rt) = rt_opt {
            rt.publish_status(status);
        }
    }

    pub async fn get_or_create_rt(&self, task_id: &str) -> Arc<TaskRuntime> {
        let mut map = self.runtimes.lock().await;
        if let Some(r) = map.get(task_id) {
            return r.clone();
        }
        let (cancel_tx, _) = watch::channel(false);
        let (status_tx, _) = watch::channel(String::new());
        let rt = Arc::new(TaskRuntime {
            task_id: task_id.to_string(),
            flags: Arc::new(RuntimeFlags {
                turn_in_flight: AtomicBool::new(false),
                loop_running: AtomicBool::new(false),
                cancel_requested: AtomicBool::new(false),
                interrupt_requested: AtomicBool::new(false),
                pause_requested: AtomicBool::new(false),
                rewind_requested: AtomicBool::new(false),
            }),
            loop_lifecycle: parking_lot::Mutex::new(LoopLifecycle::default()),
            driver: Mutex::new(None),
            active_driver_tx: parking_lot::Mutex::new(None),
            workspace: parking_lot::Mutex::new(None),
            allowed_signatures: parking_lot::Mutex::new(HashSet::new()),
            cancel_signal: Arc::new(AtomicBool::new(false)),
            cancel_tx,
            status_tx,
            wf_notify: tokio::sync::Notify::new(),
            node_cancels: parking_lot::Mutex::new(HashMap::new()),
        });
        map.insert(task_id.to_string(), rt.clone());
        self.rt_index
            .lock()
            .insert(task_id.to_string(), Arc::downgrade(&rt));
        rt
    }

    pub(super) async fn store_task(&self, store: &Store, task_id: &str) -> RpcResult<TaskRecord> {
        store
            .get_task(task_id)
            .await?
            .ok_or_else(|| RpcError::not_found("task not found"))
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::driver_registry::DriverFuture;
    use super::*;
    use crate::AppState;
    use crate::ServerConfig;
    use crate::auth::AuthManager;
    use crate::db::Db;
    use crate::drivers::{AgentEvent, DriverCmd, DriverHandle, SpawnDriverSpec};
    use crate::gitlab::GitlabClient;
    use crate::hub::Hub;
    use serde_json::{Value, json};
    use std::path::Path;
    use tokio::sync::mpsc;

    pub(crate) type SpawnFactory = Box<
        dyn Fn(
                &SpawnDriverSpec,
                mpsc::UnboundedReceiver<DriverCmd>,
                mpsc::UnboundedSender<AgentEvent>,
            ) + Send
            + Sync,
    >;

    /// In-memory fake `AgentDriver` backed by `DriverHandle` mpsc channels.
    /// Spawns zero external OS processes.
    pub(crate) struct FakeAgentDriver {
        pub(crate) kind: &'static str,
        pub(crate) spawn_count: Arc<AtomicUsize>,
        factory: SpawnFactory,
    }

    impl FakeAgentDriver {
        pub(crate) fn new<F>(kind: &'static str, factory: F) -> Self
        where
            F: Fn(
                    &SpawnDriverSpec,
                    mpsc::UnboundedReceiver<DriverCmd>,
                    mpsc::UnboundedSender<AgentEvent>,
                ) + Send
                + Sync
                + 'static,
        {
            Self {
                kind,
                spawn_count: Arc::new(AtomicUsize::new(0)),
                factory: Box::new(factory),
            }
        }
    }

    impl AgentDriver for FakeAgentDriver {
        fn canonical_kind(&self) -> &'static str {
            self.kind
        }

        fn matches_kind(&self, requested_kind: &str) -> bool {
            requested_kind == self.kind
        }

        fn resolve_command(
            &self,
            _supervisor: &Supervisor,
            _task: &TaskRecord,
            _allow_custom: bool,
        ) -> Option<String> {
            None
        }

        fn spawn<'a>(&'a self, spec: &'a SpawnDriverSpec, _home: &'a Path) -> DriverFuture<'a> {
            let count = self.spawn_count.fetch_add(1, Ordering::SeqCst) + 1;
            let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
            let (ev_tx, ev_rx) = mpsc::unbounded_channel();
            (self.factory)(spec, cmd_rx, ev_tx);
            let handle = DriverHandle {
                tx: cmd_tx,
                events: ev_rx,
                pgid: 0,
                thread_id: format!("fake_thread_{}", count),
                driver_kind: self.kind.to_string(),
                closing: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            };
            Box::pin(async move { Ok(handle) })
        }
    }

    pub(crate) async fn make_test_state_with(
        dir: &Path,
        supervisor: Arc<Supervisor>,
    ) -> Arc<AppState> {
        let db = Db::open(&dir.join("test.db")).await.unwrap();
        let hub = Arc::new(Hub::new());
        let store = Store::new(db, hub.clone());
        let auth = AuthManager::load_or_init(store.clone(), dir);
        let cfg = ServerConfig {
            home: dir.to_path_buf(),
            socket_path: dir.join("workstation.sock"),
            ..Default::default()
        };
        let (shutdown_tx, _) = tokio::sync::watch::channel(false);
        let workspace_roots_cache = crate::workspace::WorkspaceRootsCache::new(&cfg);
        let gitlab = GitlabClient::from_env();
        let workspace_roots_cache = Arc::new(workspace_roots_cache);
        Arc::new(AppState {
            app_runtime: Arc::new(crate::app_runtime::AppRuntime::new(
                &cfg,
                &gitlab,
                workspace_roots_cache.clone(),
                store.clone(),
            )),
            config: cfg,
            store,
            hub,
            supervisor,
            gitlab,
            auth,
            workspace_roots_cache,
            started_at: now_ms(),
            shutdown_tx,
        })
    }

    pub(crate) async fn create_test_task(
        state: &AppState,
        mode: &str,
        cwd: &Path,
        driver_kind: &str,
    ) -> TaskRecord {
        create_test_task_with(
            state,
            json!({
                "mode": mode,
                "cwd": cwd.to_string_lossy(),
                "driverKind": driver_kind,
            }),
        )
        .await
    }

    pub(crate) async fn create_test_task_with(state: &AppState, overrides: Value) -> TaskRecord {
        let mut base = json!({
            "goal": "unit test goal",
            "mode": "task",
            "cwd": ".",
            "driverKind": "omp-rpc",
            "isolationMode": "in_place",
            "autonomyProfile": "A2",
            "maxAttempts": 3,
            "autoStart": false
        });
        if let (Some(dst), Some(src)) = (base.as_object_mut(), overrides.as_object()) {
            for (k, v) in src {
                dst.insert(k.clone(), v.clone());
            }
        }
        let mode = base
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or("task")
            .to_string();
        let req: LaunchRequest = serde_json::from_value(base).unwrap();
        let (task, _) = state.store.create_task(&req, &mode).await.unwrap();
        task
    }

    pub(crate) async fn create_open_gate(
        state: &AppState,
        task_id: Option<&str>,
        kind: &str,
        risk_class: &str,
        choices: Vec<GateChoice>,
        context: Value,
    ) -> GateRecord {
        let (gate, _) = state
            .store
            .create_gate(
                task_id.map(str::to_string),
                kind,
                &format!("test gate {}", kind),
                "unit test gate summary",
                risk_class,
                &json!({ "kind": kind }),
                choices,
                None,
                context,
                None,
            )
            .await
            .unwrap();
        gate
    }

    pub(crate) fn make_ui_responder() -> (
        crate::drivers::UiResponder,
        mpsc::UnboundedReceiver<DriverCmd>,
    ) {
        let (tx, rx) = mpsc::unbounded_channel();
        (crate::drivers::UiResponder { tx }, rx)
    }

    pub(crate) fn make_supervisor_with_driver_and_clock(
        dir: &Path,
        driver: Arc<FakeAgentDriver>,
        clock: Arc<dyn Clock>,
    ) -> Arc<Supervisor> {
        let reg = Arc::new(AgentDriverRegistry::new(driver));
        Arc::new(Supervisor::with_registry_and_clock(
            dir.to_path_buf(),
            None,
            reg,
            clock,
        ))
    }

    pub(crate) async fn wait_for_open_gate(state: &AppState, task_id: &str) -> GateRecord {
        for _ in 0..400 {
            let gates = state
                .store
                .list_gates(Some("open".into()), Some(task_id.to_string()), 10)
                .await
                .unwrap();
            if let Some(g) = gates.into_iter().next() {
                return g;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        panic!("timed out waiting for open gate for task {}", task_id);
    }
}
