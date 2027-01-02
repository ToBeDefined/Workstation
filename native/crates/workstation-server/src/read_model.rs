#[cfg(test)]
use crate::store::OverviewSnapshot;
use crate::types::*;
#[cfg(test)]
use serde_json::json;
use std::future::Future;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const DEFAULT_DEVICE_CACHE_TTL: Duration = Duration::from_secs(15);

mod mission;
mod overview;
mod resources;

#[cfg(test)]
pub(crate) use mission::build_mission_from_snapshot;
pub use mission::{build_mission, build_workflow_graph};
pub use overview::build_overview;
#[cfg(test)]
pub(crate) use overview::build_overview_from_snapshot;
pub(crate) use overview::build_overview_with_filter;
pub(crate) use resources::build_resources;

pub struct DeviceCache {
    ttl: Duration,
    entry: Mutex<Option<(Instant, Vec<DeviceLease>)>>,
}

impl Default for DeviceCache {
    fn default() -> Self {
        Self::new(DEFAULT_DEVICE_CACHE_TTL)
    }
}

impl DeviceCache {
    pub fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            entry: Mutex::new(None),
        }
    }

    pub(crate) async fn get_or_refresh<F, Fut>(&self, probe: F) -> Vec<DeviceLease>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Vec<DeviceLease>>,
    {
        self.get_or_refresh_with(Instant::now, probe).await
    }

    pub(crate) async fn get_or_refresh_with<C, F, Fut>(
        &self,
        clock: C,
        probe: F,
    ) -> Vec<DeviceLease>
    where
        C: Fn() -> Instant,
        F: FnOnce() -> Fut,
        Fut: Future<Output = Vec<DeviceLease>>,
    {
        let now = clock();
        let cached = self.entry.lock().ok().and_then(|g| {
            g.as_ref().and_then(|(at, d)| {
                if now.saturating_duration_since(*at) < self.ttl {
                    Some(d.clone())
                } else {
                    None
                }
            })
        });
        match cached {
            Some(d) => d,
            None => {
                let d = probe().await;
                let stamped_at = clock();
                if let Ok(mut g) = self.entry.lock() {
                    *g = Some((stamped_at, d.clone()));
                }
                d
            }
        }
    }
}

pub(crate) fn phase_text_cn(status: &str) -> &'static str {
    match status {
        "ready" => "就绪",
        "running" => "实现中",
        "repairing" => "自修复中",
        "verifying" => "独立验收中",
        "waiting_gate" => "待审批",
        "queued_lease" => "排队等锁",
        "stagnated" => "停滞待介入",
        "budget_exhausted" => "预算待追加",
        "done" => "已完成",
        "failed" => "失败",
        "cancelled" => "已取消",
        "paused" => "已暂停",
        "interrupted" => "已中断",
        _ => "未知",
    }
}

pub fn phase_text_for_task(status: &str, plan_phase: Option<&str>) -> &'static str {
    match plan_phase {
        Some("awaiting_plan_approval") if status == "waiting_gate" => "等待计划审批",
        Some("planning") if matches!(status, "ready" | "running" | "repairing") => "只读规划中",
        _ => phase_text_cn(status),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    fn sample_task(id: &str, status: &str, archived_at: Option<i64>) -> TaskRecord {
        TaskRecord {
            id: id.into(),
            title: format!("Task {id}"),
            objective: format!("Goal for {id}"),
            status: status.into(),
            mode: "autonomy".into(),
            driver_kind: "omp-rpc".into(),
            cwd: "/tmp/repo".into(),
            effective_cwd: "/tmp/repo".into(),
            workspace_mode: "auto".into(),
            isolation_mode: "auto".into(),
            autonomy_profile: "A2".into(),
            verify_commands: vec![],
            protected_paths: vec![],
            budget_usd: Some(5.0),
            spent_usd: 1.0,
            attempt: 2,
            max_attempts: 4,
            thread_id: Some(format!("th-{id}")),
            active_run_id: None,
            pool_slot_id: None,
            parent_task_id: None,
            last_seq: 1,
            created_at: 1000,
            updated_at: 2000,
            failure_sig: String::new(),
            repeat_fail_count: 0,
            archived_at,
            model: None,
            reasoning_effort: None,
            plan_mode: false,
            plan_phase: None,
            worktree_repo_root: None,
            worktree_path: None,
            pr_provider: None,
            pr_url: None,
            pr_number: None,
            pr_head_sha: None,
            ci_status: None,
            forked_from_task_id: None,
            forked_from_checkpoint_id: None,
        }
    }

    fn sample_gate(id: &str, task_id: Option<&str>, kind: &str, risk: &str) -> GateRecord {
        GateRecord {
            id: id.into(),
            task_id: task_id.map(str::to_string),
            kind: kind.into(),
            status: "open".into(),
            title: format!("Gate {id}"),
            summary: "Needs review".into(),
            risk_class: risk.into(),
            action_digest: "digest-1".into(),
            choices: vec![],
            recommended: None,
            revision: 1,
            choice: None,
            created_at: 1500,
            resolved_at: None,
            is_secret: None,
            prefill: None,
            multiline: None,
        }
    }

    #[tokio::test]
    async fn device_cache_hits_within_ttl_and_refreshes_after_expiry() {
        let cache = DeviceCache::new(Duration::from_secs(15));
        let base = Instant::now();
        let offset_secs = Arc::new(AtomicU64::new(0));
        let probes = Arc::new(AtomicUsize::new(0));

        let clock = {
            let offset_secs = offset_secs.clone();
            move || base + Duration::from_secs(offset_secs.load(Ordering::SeqCst))
        };

        let make_dev = |name: &str| {
            vec![DeviceLease {
                device_id: format!("dev-{name}"),
                platform: "ios".into(),
                name: name.into(),
                state: "idle".into(),
                holder_task_id: None,
                lease_expires_at: None,
            }]
        };

        // Initial miss calls probe
        let d1 = cache
            .get_or_refresh_with(&clock, || {
                let probes = probes.clone();
                let res = make_dev("first");
                async move {
                    probes.fetch_add(1, Ordering::SeqCst);
                    res
                }
            })
            .await;
        assert_eq!(probes.load(Ordering::SeqCst), 1);
        assert_eq!(d1[0].name, "first");

        // At +10s (< 15s TTL), returns cached value without invoking probe
        offset_secs.store(10, Ordering::SeqCst);
        let d2 = cache
            .get_or_refresh_with(&clock, || {
                let probes = probes.clone();
                let res = make_dev("should-not-run");
                async move {
                    probes.fetch_add(1, Ordering::SeqCst);
                    res
                }
            })
            .await;
        assert_eq!(probes.load(Ordering::SeqCst), 1);
        assert_eq!(d2[0].name, "first");

        // At +15s (>= 15s TTL), cache expires and probe refreshes
        offset_secs.store(15, Ordering::SeqCst);
        let d3 = cache
            .get_or_refresh_with(&clock, || {
                let probes = probes.clone();
                let res = make_dev("refreshed");
                async move {
                    probes.fetch_add(1, Ordering::SeqCst);
                    res
                }
            })
            .await;
        assert_eq!(probes.load(Ordering::SeqCst), 2);
        assert_eq!(d3[0].name, "refreshed");
    }

    #[test]
    fn build_overview_from_snapshot_classifies_attention_and_computes_stats() {
        let snap = OverviewSnapshot {
            tasks: vec![
                sample_task("t-run", "running", None),
                sample_task("t-done", "done", None),
                sample_task("t-fail", "failed", None),
                sample_task("t-stag", "stagnated", None),
                sample_task("t-budget", "budget_exhausted", None),
                // Stagnated task that already has an open gate should not duplicate attention
                sample_task("t-gated", "stagnated", None),
                // Archived task should not be counted in stats or attention
                sample_task("t-arch", "stagnated", Some(1900)),
            ],
            open_gates: vec![
                sample_gate("g1", Some("t-gated"), "permission", "critical"),
                sample_gate("g2", None, "workflow_approval", "low"),
            ],
            cost_known_tasks: std::collections::HashSet::new(),
        };

        let ov = build_overview_from_snapshot(&snap, true, 9999);
        assert_eq!(ov["ts"], 9999);
        assert_eq!(ov["stats"]["activeTasks"], 1);
        assert_eq!(ov["stats"]["doneTasks"], 1);
        assert_eq!(ov["stats"]["failedTasks"], 1);
        assert_eq!(ov["stats"]["openGates"], 2);

        let items = ov["attention"]["items"].as_array().unwrap();
        assert_eq!(items.len(), 4);
        assert_eq!(items[0]["kind"], "gate");
        assert_eq!(items[0]["severity"], "critical");
        assert_eq!(items[1]["kind"], "workflow_approval");
        assert_eq!(items[1]["severity"], "medium");
        assert_eq!(items[2]["kind"], "stagnation");
        assert_eq!(items[2]["taskId"], "t-stag");
        assert_eq!(items[3]["kind"], "budget");
        assert_eq!(items[3]["taskId"], "t-budget");
    }

    #[test]
    fn build_mission_from_snapshot_projects_plan_runs_verification_and_bindings() {
        let task = sample_task("t-m1", "verifying", None);
        let snap = MissionSnapshot {
            task: task.clone(),
            hypotheses: vec![],
            decisions: vec![],
            work_units: vec![
                WorkUnitRecord {
                    id: "wu-2".into(),
                    task_id: task.id.clone(),
                    title: "Step 2".into(),
                    status: "pending".into(),
                    updated_at: 2,
                },
                WorkUnitRecord {
                    id: "wu-1".into(),
                    task_id: task.id.clone(),
                    title: "Step 1".into(),
                    status: "done".into(),
                    updated_at: 1,
                },
            ],
            verifications: vec![VerificationRecord {
                id: "v1".into(),
                task_id: task.id.clone(),
                run_id: Some("r1".into()),
                attempt: 2,
                status: "passed".into(),
                commands: vec!["cargo test".into()],
                tree_hash: "tree-abc".into(),
                baseline_tree_hash: "tree-000".into(),
                protected_violations: vec![],
                log_digest: json!({ "summary": "all green" }),
                log_artifact_id: None,
                created_at: 10,
            }],
            runs: vec![RunRecord {
                id: "r1".into(),
                task_id: task.id.clone(),
                attempt: 2,
                kind: "agent".into(),
                status: "done".into(),
                started_at: 1,
                ended_at: Some(2),
                exit_code: Some(0),
                failure_sig: String::new(),
                verify_status: Some("passed".into()),
                tree_hash: "tree-abc".into(),
                cost_usd: 0.2,
                tokens: 50,
                summary: "ok".into(),
                verification: None,
            }],
            open_gates: vec![],
            queued_steer_count: 3,
            checkpoints: vec![],
            child_open_gates: vec![],
            workflow_nodes: vec![],
            mobile_runs: vec![],
            total_tokens: 50,
            cost_known: true,
            context_used: Some(1200),
            context_size: Some(200_000),
        };

        let m = build_mission_from_snapshot(snap, true, true, true, 12345);
        assert_eq!(m["ts"], 12345);
        assert_eq!(m["phaseText"], "独立验收中");
        assert_eq!(m["isGitRepo"], true);
        assert_eq!(m["steerQueue"]["queuedCount"], 3);
        assert_eq!(m["steerQueue"]["turnInFlight"], true);
        assert_eq!(m["plan"][0]["id"], "wu-1");
        assert_eq!(m["plan"][1]["id"], "wu-2");
        assert_eq!(m["runs"][0]["verification"]["treeHash"], "tree-abc");
        assert_eq!(m["bindings"][0]["threadId"], "th-t-m1");
        assert_eq!(m["budget"]["totalTokens"], 50);
        assert_eq!(m["budget"]["costKnown"], true);
        assert_eq!(m["budget"]["contextUsed"], 1200);
        assert_eq!(m["budget"]["contextSize"], 200_000);
    }

    #[tokio::test]
    async fn launch_request_persists_model_and_reasoning_in_sqlite_overview_and_mission() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::Db::open(&dir.path().join("model_rt.db"))
            .await
            .unwrap();
        let hub = std::sync::Arc::new(crate::hub::Hub::new());
        let store = crate::store::Store::new(db, hub);

        let req: LaunchRequest = serde_json::from_value(json!({
            "goal": "Investigate deadlock",
            "driverKind": "codex-acp",
            "model": "gpt-5.3-codex",
            "reasoningEffort": "high"
        }))
        .unwrap();
        let (created, _) = store.create_task(&req, "autonomy").await.unwrap();
        assert_eq!(created.model.as_deref(), Some("gpt-5.3-codex"));
        assert_eq!(created.reasoning_effort.as_deref(), Some("high"));

        let loaded = store.get_task(&created.id).await.unwrap().unwrap();
        assert_eq!(loaded.model.as_deref(), Some("gpt-5.3-codex"));
        assert_eq!(loaded.reasoning_effort.as_deref(), Some("high"));

        let ov_snap = store.get_overview_snapshot(20).await.unwrap();
        let ov = build_overview_from_snapshot(&ov_snap, true, 999);
        assert_eq!(ov["missions"][0]["model"], "gpt-5.3-codex");
        assert_eq!(ov["missions"][0]["reasoningEffort"], "high");

        let m_snap = store
            .get_mission_snapshot(&created.id)
            .await
            .unwrap()
            .unwrap();
        let mission = build_mission_from_snapshot(m_snap, false, false, true, 999);
        assert_eq!(mission["task"]["model"], "gpt-5.3-codex");
        assert_eq!(mission["task"]["reasoningEffort"], "high");

        // Leaving defaults ("default" / None) persists NULL
        let req_default: LaunchRequest = serde_json::from_value(json!({
            "goal": "Routine edit",
            "model": "default",
            "reasoningEffort": "   "
        }))
        .unwrap();
        let (created_def, _) = store.create_task(&req_default, "autonomy").await.unwrap();
        assert_eq!(created_def.model, None);
        assert_eq!(created_def.reasoning_effort, None);
    }
}
