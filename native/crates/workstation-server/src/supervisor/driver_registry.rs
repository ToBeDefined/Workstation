mod switch;

use super::{Supervisor, TaskRuntime};
use crate::drivers::{self, DriverHandle, SpawnDriverSpec};
use crate::types::*;
use serde_json::Value;
use std::collections::HashMap;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
#[cfg(test)]
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};

pub type DriverFuture<'a> = Pin<Box<dyn Future<Output = RpcResult<DriverHandle>> + Send + 'a>>;

/// Extensible backend agent driver descriptor and spawner.
/// New agent runtimes can be registered in `AgentDriverRegistry` without modifying `Supervisor`.
pub trait AgentDriver: Send + Sync {
    /// Canonical driver kind written into `SpawnDriverSpec` (e.g. `"omp-rpc"`, `"acp"`).
    fn canonical_kind(&self) -> &'static str;

    /// Human-readable label shown to clients.
    fn display_label(&self) -> &'static str {
        self.canonical_kind()
    }

    /// Alternate driver kind identifiers accepted by this driver (e.g. `"acp-v1"`).
    fn aliases(&self) -> &'static [&'static str] {
        &[]
    }

    /// Feature/capability tags advertised by this driver.
    fn capabilities(&self) -> &'static [&'static str] {
        &[]
    }

    /// Whether callers can supply a custom executable override for this driver.
    fn supports_custom_command(&self) -> bool {
        false
    }

    /// Builds a typed `DriverDescriptor` reflecting runtime availability on the host.
    fn describe(&self, _default_omp_bin: Option<&str>) -> workstation_protocol::DriverDescriptor {
        workstation_protocol::DriverDescriptor {
            id: self.canonical_kind().to_string(),
            label: self.display_label().to_string(),
            aliases: self.aliases().iter().map(|s| (*s).to_string()).collect(),
            available: true,
            binary_path: None,
            capabilities: self
                .capabilities()
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            supports_custom_command: self.supports_custom_command(),
        }
    }

    /// Returns true if this driver handles the requested `driver_kind` string.
    fn matches_kind(&self, requested_kind: &str) -> bool;

    /// Resolves the command binary override for this driver given task trust and config.
    fn resolve_command(
        &self,
        supervisor: &Supervisor,
        task: &TaskRecord,
        allow_custom: bool,
    ) -> Option<String>;

    /// Spawns a driver process using the prepared `SpawnDriverSpec`.
    fn spawn<'a>(&'a self, spec: &'a SpawnDriverSpec, home: &'a Path) -> DriverFuture<'a>;
}

struct OmpRpcDriver;

impl AgentDriver for OmpRpcDriver {
    fn canonical_kind(&self) -> &'static str {
        "omp-rpc"
    }

    fn display_label(&self) -> &'static str {
        "omp RPC (主力)"
    }

    fn capabilities(&self) -> &'static [&'static str] {
        &["streaming", "steer", "interrupt", "workflow", "session"]
    }

    fn supports_custom_command(&self) -> bool {
        true
    }

    fn describe(&self, default_omp_bin: Option<&str>) -> workstation_protocol::DriverDescriptor {
        let omp = drivers::resolve_omp_bin(default_omp_bin);
        workstation_protocol::DriverDescriptor {
            id: self.canonical_kind().to_string(),
            label: self.display_label().to_string(),
            aliases: self.aliases().iter().map(|s| (*s).to_string()).collect(),
            available: omp.is_ok(),
            binary_path: omp.ok(),
            capabilities: self
                .capabilities()
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            supports_custom_command: self.supports_custom_command(),
        }
    }

    fn matches_kind(&self, requested_kind: &str) -> bool {
        requested_kind == "omp-rpc"
    }

    fn resolve_command(
        &self,
        supervisor: &Supervisor,
        task: &TaskRecord,
        allow_custom: bool,
    ) -> Option<String> {
        if allow_custom {
            let override_cmd = supervisor
                .driver_env_extra
                .lock()
                .unwrap()
                .get(&format!("__task_driver:{}", task.id))
                .cloned();
            if override_cmd.is_some() {
                return override_cmd;
            }
        }
        supervisor.default_omp_bin.clone()
    }

    fn spawn<'a>(&'a self, spec: &'a SpawnDriverSpec, home: &'a Path) -> DriverFuture<'a> {
        Box::pin(async move { drivers::spawn_driver(spec, home).await })
    }
}

struct AcpDriver;

impl AgentDriver for AcpDriver {
    fn canonical_kind(&self) -> &'static str {
        "acp"
    }

    fn display_label(&self) -> &'static str {
        "通用 ACP stdio Agent"
    }

    fn aliases(&self) -> &'static [&'static str] {
        &["acp-v1"]
    }

    fn capabilities(&self) -> &'static [&'static str] {
        &["stdio", "custom_command", "workflow", "session"]
    }

    fn supports_custom_command(&self) -> bool {
        true
    }

    fn matches_kind(&self, requested_kind: &str) -> bool {
        requested_kind.starts_with("acp")
    }

    fn resolve_command(
        &self,
        supervisor: &Supervisor,
        task: &TaskRecord,
        allow_custom: bool,
    ) -> Option<String> {
        if allow_custom {
            let task_acp = supervisor
                .driver_env_extra
                .lock()
                .unwrap()
                .get(&format!("__task_acp:{}", task.id))
                .cloned();
            let suffix = task
                .driver_kind
                .strip_prefix("acp:")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && s != "acp" && s != "acp-v1");
            task_acp
                .or(suffix)
                .or_else(|| Some("claude-code-acp".into()))
        } else {
            Some("claude-code-acp".into())
        }
    }

    fn spawn<'a>(&'a self, spec: &'a SpawnDriverSpec, home: &'a Path) -> DriverFuture<'a> {
        Box::pin(async move { drivers::spawn_driver(spec, home).await })
    }
}

/// Registry of available `AgentDriver` implementations.
pub struct AgentDriverRegistry {
    drivers: Vec<Arc<dyn AgentDriver>>,
    fallback: Arc<dyn AgentDriver>,
}

impl AgentDriverRegistry {
    pub fn new(fallback: Arc<dyn AgentDriver>) -> Self {
        Self {
            drivers: vec![fallback.clone()],
            fallback,
        }
    }

    pub(crate) fn with_builtins() -> Self {
        let omp: Arc<dyn AgentDriver> = Arc::new(OmpRpcDriver);
        let acp: Arc<dyn AgentDriver> = Arc::new(AcpDriver);
        Self {
            drivers: vec![omp.clone(), acp],
            fallback: omp,
        }
    }

    pub(crate) fn default_registry() -> &'static Self {
        static REGISTRY: OnceLock<AgentDriverRegistry> = OnceLock::new();
        REGISTRY.get_or_init(Self::with_builtins)
    }

    pub fn resolve(&self, requested_kind: &str) -> Arc<dyn AgentDriver> {
        self.drivers
            .iter()
            .find(|d| d.matches_kind(requested_kind))
            .cloned()
            .unwrap_or_else(|| self.fallback.clone())
    }

    #[cfg(test)]
    pub(crate) fn registered_kinds(&self) -> Vec<&'static str> {
        self.drivers.iter().map(|d| d.canonical_kind()).collect()
    }

    pub(crate) fn describe_drivers(
        &self,
        default_omp_bin: Option<&str>,
    ) -> Vec<workstation_protocol::DriverDescriptor> {
        self.drivers
            .iter()
            .map(|d| d.describe(default_omp_bin))
            .collect()
    }
}
impl Supervisor {
    #[cfg(test)]
    pub(super) async fn ensure_driver(
        &self,
        task: &TaskRecord,
        rt: &TaskRuntime,
    ) -> RpcResult<DriverHandle> {
        self.ensure_driver_with_mcp(task, rt, Vec::new()).await
    }

    pub(super) async fn resolve_mcp_servers_for_task(
        &self,
        store: &crate::store::Store,
        task: &TaskRecord,
    ) -> Vec<Value> {
        let allow_custom = self.is_local_trusted(&task.id);
        let registry = store.list_mcp_servers_raw().await;
        let overrides = store.get_task_mcp_servers(&task.id).await;
        crate::mcp::resolve_acp_mcp_servers(
            &registry,
            &overrides,
            &task.effective_cwd,
            allow_custom,
        )
    }

    pub(super) async fn ensure_driver_with_mcp(
        &self,
        task: &TaskRecord,
        rt: &TaskRuntime,
        mcp_servers: Vec<Value>,
    ) -> RpcResult<DriverHandle> {
        let mut slot = rt.driver.lock().await;
        if slot.is_some() {
            return Ok(slot.take().unwrap());
        }
        drop(slot);

        let resume_id = if task.thread_id.is_some() && task.attempt == 0 {
            None
        } else {
            task.thread_id.clone()
        };
        let allow_custom = self.is_local_trusted(&task.id);
        if !allow_custom && !drivers::is_allowlisted_driver_kind(&task.driver_kind) {
            return Err(RpcError::forbidden(format!(
                "driverKind '{}' is not permitted for non-local tasks (requires auth.full)",
                task.driver_kind
            ))
            .with_reason("driver_kind_not_allowed"));
        }
        let driver = self.driver_registry.resolve(&task.driver_kind);
        let driver_cmd = driver.resolve_command(self, task, allow_custom);
        let env_extra: HashMap<String, String> = {
            let guard = self.driver_env_extra.lock().unwrap();
            guard
                .iter()
                .filter(|(k, _)| {
                    k.starts_with("WORKSTATION_FAKE_")
                        || k.starts_with("WORKSTATION_TEST_")
                        || !k.starts_with("__")
                })
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        };
        let spec = SpawnDriverSpec {
            driver_kind: driver.canonical_kind().into(),
            cwd: task.effective_cwd.clone(),
            session_dir: self
                .home
                .join("omp-sessions")
                .to_string_lossy()
                .into_owned(),
            resume_thread_id: resume_id,
            model: task.model.clone(),
            thinking_level: task.reasoning_effort.clone(),
            autonomy_profile: task.autonomy_profile.clone(),
            budget_usd: task.budget_usd,
            max_time: None,
            driver_command: driver_cmd,
            env_extra,
            allow_custom_binary: allow_custom,
            server_default_omp: self.default_omp_bin.clone(),
            mcp_servers,
        };
        driver.spawn(&spec, &self.home).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_registry_resolves_omp_and_acp_variants() {
        let reg = AgentDriverRegistry::default_registry();
        assert_eq!(reg.registered_kinds(), vec!["omp-rpc", "acp"]);
        assert_eq!(reg.resolve("omp-rpc").canonical_kind(), "omp-rpc");
        assert_eq!(reg.resolve("acp").canonical_kind(), "acp");
        assert_eq!(reg.resolve("acp:claude-code-acp").canonical_kind(), "acp");
        assert_eq!(reg.resolve("unknown-fallback").canonical_kind(), "omp-rpc");
    }

    #[test]
    fn describe_drivers_reports_metadata_and_availability() {
        let reg = AgentDriverRegistry::default_registry();
        let descs = reg.describe_drivers(Some("/nonexistent/omp-binary-for-test"));
        assert_eq!(descs.len(), 2);

        let omp = descs.iter().find(|d| d.id == "omp-rpc").expect("omp-rpc");
        assert!(!omp.available);
        assert!(omp.binary_path.is_none());
        assert!(omp.supports_custom_command);
        assert!(omp.capabilities.iter().any(|c| c == "streaming"));

        let acp = descs.iter().find(|d| d.id == "acp").expect("acp");
        assert!(acp.available);
        assert!(acp.aliases.iter().any(|a| a == "acp-v1"));
        assert!(acp.supports_custom_command);
        assert!(acp.capabilities.iter().any(|c| c == "stdio"));
    }

    #[tokio::test]
    async fn ensure_driver_resolves_from_injected_registry() {
        use crate::supervisor::clock::test_support::FakeClock;
        use crate::supervisor::test_support::{
            FakeAgentDriver, create_test_task, make_test_state_with,
        };

        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let fake = Arc::new(FakeAgentDriver::new("omp-rpc", |_spec, _cmd_rx, _ev_tx| {}));
        let registry = Arc::new(AgentDriverRegistry::new(fake.clone()));
        let clock = Arc::new(FakeClock::instant_sleep(1_000));
        let supervisor = Arc::new(Supervisor::with_registry_and_clock(
            dir.path().to_path_buf(),
            None,
            registry,
            clock,
        ));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "session", &ws_dir, "omp-rpc").await;
        let rt = supervisor.get_or_create_rt(&task.id).await;

        let handle = supervisor.ensure_driver(&task, &rt).await.unwrap();
        assert_eq!(handle.driver_kind, "omp-rpc");
        assert_eq!(handle.thread_id, "fake_thread_1");
        assert_eq!(fake.spawn_count.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn switch_driver_times_out_fast_with_fake_clock() {
        use crate::supervisor::clock::test_support::FakeClock;
        use crate::supervisor::test_support::{create_test_task, make_test_state_with};

        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let clock = Arc::new(FakeClock::auto_advance(1_000));
        let supervisor =
            Arc::new(Supervisor::new(dir.path().to_path_buf(), None).with_clock(clock.clone()));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "session", &ws_dir, "omp-rpc").await;
        let rt = supervisor.get_or_create_rt(&task.id).await;
        rt.flags.loop_running.store(true, Ordering::SeqCst);

        let err = supervisor
            .switch_driver(&state, &task.id, "omp-rpc", Some("/bin/sh".into()), true)
            .await
            .unwrap_err();
        assert_eq!(err.code, "SWITCH_BUSY");
        assert!(!clock.recorded_sleeps().is_empty());
    }
}
