mod checkpoints;
mod events;
mod gates;
mod leases;
mod policy_rules;
mod task_patch;
mod tasks;
mod workflows;

pub use workstation_protocol::{
    ArchiveFilter, CapsuleInputs, LaunchTaskBundle, LaunchWorkflowNodeSeed, MissionSnapshot,
    OverviewSnapshot, WorkflowGraphSnapshot, WorkflowNodesSnapshot,
};

use crate::app_runtime::HubEventBroadcaster;
use crate::db::Db;
use crate::hub::Hub;
use crate::types::*;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use workstation_infrastructure::SqliteRepositories;

pub type StatusChangeHook = Arc<dyn Fn(&str, &str) + Send + Sync>;

#[derive(Clone)]
pub struct Store {
    pub db: Db,
    pub hub: Arc<Hub>,
    pub(crate) repos: Arc<SqliteRepositories>,
    status_hook: Arc<parking_lot::Mutex<Option<StatusChangeHook>>>,
    pool_roots_generation: Arc<AtomicU64>,
}

impl Store {
    pub fn new(db: Db, hub: Arc<Hub>) -> Self {
        let broadcaster = Arc::new(HubEventBroadcaster(hub.clone()));
        Self {
            repos: Arc::new(SqliteRepositories::new(db.clone(), broadcaster)),
            db,
            hub,
            status_hook: Arc::new(parking_lot::Mutex::new(None)),
            pool_roots_generation: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn pool_roots_generation(&self) -> u64 {
        self.pool_roots_generation.load(Ordering::Acquire)
    }

    pub(super) fn bump_pool_roots_generation(&self) {
        self.pool_roots_generation.fetch_add(1, Ordering::Release);
    }

    pub(crate) fn set_status_hook(&self, hook: StatusChangeHook) {
        *self.status_hook.lock() = Some(hook);
    }

    pub(super) fn notify_status_change(&self, task_id: &str, status: &str) {
        let hook = self.status_hook.lock().clone();
        if let Some(cb) = hook {
            cb(task_id, status);
        }
    }

    pub async fn get_overview_snapshot(&self, limit: i64) -> RpcResult<OverviewSnapshot> {
        self.get_overview_snapshot_with_filter(limit, ArchiveFilter::ActiveOnly)
            .await
    }

    pub(crate) async fn get_overview_snapshot_with_filter(
        &self,
        limit: i64,
        archive_filter: ArchiveFilter,
    ) -> RpcResult<OverviewSnapshot> {
        self.repos
            .tasks
            .get_overview_snapshot(limit, archive_filter)
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn get_mission_snapshot(
        &self,
        task_id: &str,
    ) -> RpcResult<Option<MissionSnapshot>> {
        self.repos
            .tasks
            .get_mission_snapshot(task_id)
            .await
            .map_err(RpcError::from)
    }

    pub async fn get_workflow_graph_snapshot(
        &self,
        task_id: &str,
    ) -> RpcResult<Option<WorkflowGraphSnapshot>> {
        self.repos
            .tasks
            .get_workflow_graph_snapshot(task_id)
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn get_workflow_nodes_snapshot(
        &self,
        task_id: &str,
    ) -> RpcResult<WorkflowNodesSnapshot> {
        self.repos
            .tasks
            .get_workflow_nodes_snapshot(task_id)
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn get_capsule_inputs(&self, task_id: &str) -> RpcResult<CapsuleInputs> {
        self.repos
            .tasks
            .get_capsule_inputs(task_id)
            .await
            .map_err(RpcError::from)
    }

    pub async fn sweep_storage(&self, max_events_per_task: i64) -> RpcResult<u64> {
        let (total_deleted, screenshot_paths) = self
            .repos
            .maintenance
            .sweep_storage(max_events_per_task)
            .await
            .map_err(RpcError::from)?;

        if !screenshot_paths.is_empty() {
            let _ = tokio::task::spawn_blocking(move || {
                for p in screenshot_paths {
                    let _ = std::fs::remove_file(p);
                }
            })
            .await;
        }
        Ok(total_deleted)
    }

    pub async fn db_stats(&self) -> Value {
        self.repos
            .maintenance
            .db_stats()
            .await
            .unwrap_or_else(|_| json!({}))
    }

    pub async fn recover_after_restart(&self) -> RpcResult<Value> {
        let interrupted = self
            .repos
            .tasks
            .recover_after_restart_tx()
            .await
            .map_err(RpcError::from)?;

        let mut gates_created = 0usize;
        for (tid, _mode, needs_gate) in &interrupted {
            if *needs_gate
                && let Ok((g, created)) = self
                    .create_gate(
                        Some(tid.clone()),
                        "interrupted",
                        "服务重启导致任务中断",
                        "后台服务进程重启，正在执行的轮次已安全停止；已完成的工作流节点与代码改动均已保留。",
                        "medium",
                        &json!({ "kind": "interrupted", "reason": "server_restart" }),
                        vec![
                            GateChoice {
                                id: "resume_interrupted".into(),
                                label: "恢复继续执行".into(),
                                rule_prefixes: Vec::new(),
                            },
                            GateChoice {
                                id: "abort".into(),
                                label: "终止任务".into(),
                                rule_prefixes: Vec::new(),
                            },
                        ],
                        Some("resume_interrupted".into()),
                        json!({ "reason": "server_restart" }),
                        None,
                    )
                    .await
                && created
            {
                gates_created += 1;
                self.transition_task_status(
                    tid,
                    workstation_domain::TaskStatus::WaitingGate,
                    None,
                )
                .await
                .ok();
                self.hub.publish_push(
                    "overview",
                    json!({ "reason": "recovery_gate_opened", "taskId": tid, "gateId": g.id }),
                );
            }
        }
        Ok(json!({ "interruptedTasks": interrupted.len(), "recoveryGatesCreated": gates_created }))
    }

    pub async fn meta_get(&self, key: &str) -> Option<String> {
        self.repos.meta.meta_get(key).await.ok().flatten()
    }

    pub async fn meta_set(&self, key: &str, value: &str) -> RpcResult<()> {
        self.repos
            .meta
            .meta_set(key, value)
            .await
            .map_err(RpcError::from)
    }

    pub async fn list_mcp_servers_raw(&self) -> Vec<crate::mcp::McpServerRecord> {
        let Some(raw) = self.meta_get(crate::mcp::MCP_REGISTRY_META_KEY).await else {
            return Vec::new();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub async fn save_mcp_servers_raw(
        &self,
        servers: &[crate::mcp::McpServerRecord],
    ) -> RpcResult<()> {
        let raw = serde_json::to_string(servers).map_err(internal_err)?;
        self.meta_set(crate::mcp::MCP_REGISTRY_META_KEY, &raw).await
    }

    pub async fn set_task_mcp_servers(&self, task_id: &str, servers: &[Value]) -> RpcResult<()> {
        let key = format!("{}{}", crate::mcp::TASK_MCP_META_PREFIX, task_id);
        let raw = serde_json::to_string(servers).map_err(internal_err)?;
        self.meta_set(&key, &raw).await
    }

    pub async fn get_task_mcp_servers(&self, task_id: &str) -> Vec<Value> {
        let key = format!("{}{}", crate::mcp::TASK_MCP_META_PREFIX, task_id);
        let Some(raw) = self.meta_get(&key).await else {
            return Vec::new();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub(crate) async fn list_local_trusted_task_ids(&self) -> Vec<String> {
        self.repos
            .meta
            .list_local_trusted_task_ids()
            .await
            .unwrap_or_default()
    }

    pub fn artifacts_dir(&self) -> PathBuf {
        self.db
            .path()
            .parent()
            .map(|p| p.join("artifacts"))
            .unwrap_or_else(|| PathBuf::from("/tmp/workstation-artifacts"))
    }
}

#[allow(dead_code)] // Retained for Guard 4 DomainError downcast contract verification.
pub(crate) fn map_anyhow_err(e: anyhow::Error) -> RpcError {
    if let Some(d) = e.downcast_ref::<workstation_domain::DomainError>() {
        return RpcError::from_domain(d);
    }
    if let Some(a) = e.downcast_ref::<workstation_application::AppError>() {
        return RpcError::from(a.clone());
    }
    let s = e.to_string();
    if let Some((code, msg)) = s.split_once(':') {
        match code {
            "INVALID_INPUT" => return RpcError::invalid(msg),
            "NOT_FOUND" => return RpcError::not_found(msg),
            "GATE_NOT_FOUND" => return RpcError::not_found(msg).with_reason("gate_not_found"),
            "GATE_ALREADY_RESOLVED" => return RpcError::conflict("GATE_ALREADY_RESOLVED", msg),
            "VERSION_CONFLICT" => return RpcError::conflict("VERSION_CONFLICT", msg),
            "WORKSPACE_BUSY" => return RpcError::conflict("WORKSPACE_BUSY", msg),
            _ => {}
        }
    }
    RpcError::internal(s)
}

#[cfg(test)]
pub(crate) async fn test_store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().expect("create tempdir");
    let db = Db::open(&dir.path().join("test.db"))
        .await
        .expect("open test db");
    let hub = Arc::new(Hub::new());
    (dir, Store::new(db, hub))
}

#[cfg(test)]
pub(crate) fn test_launch_req(goal: &str, cwd: &std::path::Path) -> LaunchRequest {
    serde_json::from_value(json!({
        "goal": goal,
        "cwd": cwd.to_string_lossy().to_string(),
    }))
    .expect("valid test LaunchRequest")
}

#[cfg(test)]
mod tests {
    use super::*;
    use workstation_infrastructure::extract_input_gate_metadata;

    #[test]
    fn extract_input_gate_metadata_handles_secret_editor_and_non_input_kinds() {
        assert_eq!(
            extract_input_gate_metadata("permission", r#"{"prefill":"abc"}"#),
            (None, None, None)
        );
        assert_eq!(
            extract_input_gate_metadata(
                "input_request",
                r#"{"isSecret":true,"prefill":"top-secret","multiline":false}"#,
            ),
            (Some(true), None, Some(false))
        );
        assert_eq!(
            extract_input_gate_metadata(
                "input_request",
                r#"{"method":"editor","prefill":"initial text"}"#,
            ),
            (Some(false), Some("initial text".to_string()), Some(true))
        );
        assert_eq!(
            extract_input_gate_metadata("input_request", "not-json"),
            (Some(false), None, Some(false))
        );
    }

    #[test]
    fn map_anyhow_err_maps_known_prefixes_and_domain_errors() {
        assert_eq!(
            map_anyhow_err(anyhow::anyhow!("INVALID_INPUT:bad field")).code,
            "INVALID_INPUT"
        );
        assert_eq!(
            map_anyhow_err(anyhow::anyhow!("NOT_FOUND:missing")).code,
            "NOT_FOUND"
        );
        let gate_nf = map_anyhow_err(anyhow::anyhow!("GATE_NOT_FOUND:gone"));
        assert_eq!(gate_nf.code, "NOT_FOUND");
        assert_eq!(gate_nf.reason_code.as_deref(), Some("gate_not_found"));
        assert_eq!(
            map_anyhow_err(anyhow::anyhow!("GATE_ALREADY_RESOLVED:done")).code,
            "GATE_ALREADY_RESOLVED"
        );
        assert_eq!(
            map_anyhow_err(anyhow::anyhow!("VERSION_CONFLICT:stale")).code,
            "VERSION_CONFLICT"
        );
        assert_eq!(
            map_anyhow_err(anyhow::anyhow!("WORKSPACE_BUSY:locked")).code,
            "WORKSPACE_BUSY"
        );
        assert_eq!(
            map_anyhow_err(anyhow::anyhow!("unexpected failure")).code,
            "INTERNAL_ERROR"
        );
    }

    #[tokio::test]
    async fn meta_and_trusted_task_ids_round_trip() {
        let (_dir, store) = test_store().await;
        assert_eq!(store.meta_get("missing.key").await, None);
        store.meta_set("ui.defaultTab", "missions").await.unwrap();
        assert_eq!(
            store.meta_get("ui.defaultTab").await.as_deref(),
            Some("missions")
        );
        store.meta_set("ui.defaultTab", "overview").await.unwrap();
        assert_eq!(
            store.meta_get("ui.defaultTab").await.as_deref(),
            Some("overview")
        );

        store
            .meta_set("task_origin:t-local", "local")
            .await
            .unwrap();
        store
            .meta_set("task_origin:t-remote", "remote")
            .await
            .unwrap();
        let trusted = store.list_local_trusted_task_ids().await;
        assert_eq!(trusted, vec!["t-local".to_string()]);
    }

    #[tokio::test]
    async fn snapshots_and_db_stats_aggregate_task_data() {
        let (dir, store) = test_store().await;
        let (task, _) = store
            .create_task(&test_launch_req("snapshot goal", dir.path()), "autonomy")
            .await
            .unwrap();
        store
            .upsert_hypothesis(&task.id, "h1", "use wal", "supported", "fast")
            .await
            .unwrap();
        store
            .add_decision(&task.id, "keep sqlite", "zero external deps")
            .await
            .unwrap();
        store
            .upsert_work_unit(&task.id, "wu1", "write tests", "done")
            .await
            .unwrap();
        let (gate, _) = store
            .create_gate(
                Some(task.id.clone()),
                "permission",
                "Approve command",
                "Run cargo test",
                "low",
                &json!({ "cmd": "cargo test" }),
                vec![GateChoice {
                    id: "allow".into(),
                    label: "Allow".into(),
                    rule_prefixes: Vec::new(),
                }],
                Some("allow".into()),
                json!({}),
                None,
            )
            .await
            .unwrap();

        let overview = store.get_overview_snapshot(20).await.unwrap();
        assert_eq!(overview.tasks.len(), 1);
        assert_eq!(overview.open_gates.len(), 1);
        assert_eq!(overview.open_gates[0].id, gate.id);

        let mission = store.get_mission_snapshot(&task.id).await.unwrap().unwrap();
        assert_eq!(mission.task.id, task.id);
        assert_eq!(mission.hypotheses.len(), 1);
        assert_eq!(mission.decisions.len(), 1);
        assert_eq!(mission.work_units.len(), 1);
        assert_eq!(mission.open_gates.len(), 1);
        assert!(
            store
                .get_mission_snapshot("missing-id")
                .await
                .unwrap()
                .is_none()
        );

        let capsule = store.get_capsule_inputs(&task.id).await.unwrap();
        assert_eq!(capsule.hypotheses.len(), 1);
        assert_eq!(capsule.decisions.len(), 1);
        assert_eq!(capsule.work_units.len(), 1);
        assert!(capsule.event_count >= 2);

        let stats = store.db_stats().await;
        assert_eq!(stats["openGates"].as_i64(), Some(1));
        assert!(stats["eventsMaxSeq"].as_i64().unwrap_or(0) >= 2);
        assert!(store.artifacts_dir().ends_with("artifacts"));
    }

    #[tokio::test]
    async fn recover_after_restart_cancels_orphan_gates_and_pauses_running_tasks() {
        let (dir, store) = test_store().await;
        let (task, _) = store
            .create_task(&test_launch_req("running task", dir.path()), "autonomy")
            .await
            .unwrap();
        store
            .transition_task_status(&task.id, workstation_domain::TaskStatus::Running, None)
            .await
            .unwrap();
        let (perm_gate, _) = store
            .create_gate(
                Some(task.id.clone()),
                "permission",
                "Orphan dialog",
                "Waiting on driver",
                "medium",
                &json!({ "op": "exec" }),
                vec![GateChoice {
                    id: "allow".into(),
                    label: "Allow".into(),
                    rule_prefixes: Vec::new(),
                }],
                None,
                json!({}),
                None,
            )
            .await
            .unwrap();

        let summary = store.recover_after_restart().await.unwrap();
        assert_eq!(summary["interruptedTasks"].as_u64(), Some(1));

        let cancelled = store.get_gate(&perm_gate.id).await.unwrap().unwrap();
        assert_eq!(cancelled.status, "cancelled");

        let recovered_task = store.get_task(&task.id).await.unwrap().unwrap();
        assert_eq!(recovered_task.status, "paused");

        let open_gates = store
            .list_gates(Some("open".into()), Some(task.id.clone()), 10)
            .await
            .unwrap();
        assert_eq!(open_gates.len(), 1);
        assert_eq!(open_gates[0].kind, "interrupted");
    }
}
