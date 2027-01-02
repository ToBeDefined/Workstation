use super::Store;
use crate::types::*;
use serde_json::{Value, json};
use workstation_domain::TaskStatus;

pub use workstation_protocol::{ArchiveFilter, LaunchTaskBundle};

impl Store {
    pub async fn create_task(
        &self,
        req: &LaunchRequest,
        mode: &str,
    ) -> RpcResult<(TaskRecord, bool)> {
        self.repos
            .tasks
            .create_task(req.clone(), mode.to_string())
            .await
            .map_err(RpcError::from)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn record_task_forked(
        &self,
        task_id: &str,
        effective_cwd: &str,
        worktree_repo_root: &str,
        forked_from_task_id: &str,
        forked_from_checkpoint_id: &str,
        checkpoint_attempt: i64,
        tree_oid: &str,
    ) -> RpcResult<TaskRecord> {
        self.repos
            .tasks
            .record_task_forked(
                task_id,
                effective_cwd,
                worktree_repo_root,
                forked_from_task_id,
                forked_from_checkpoint_id,
                checkpoint_attempt,
                tree_oid,
            )
            .await
            .map_err(RpcError::from)
    }

    pub async fn create_launched_task_bundle(
        &self,
        bundle: LaunchTaskBundle,
    ) -> RpcResult<(TaskRecord, bool)> {
        self.repos
            .tasks
            .create_launched_task_bundle(bundle)
            .await
            .map_err(RpcError::from)
    }

    pub async fn get_task(&self, id: &str) -> RpcResult<Option<TaskRecord>> {
        self.repos.tasks.get_task(id).await.map_err(RpcError::from)
    }

    pub(crate) async fn get_task_by_thread(
        &self,
        thread_id: &str,
    ) -> RpcResult<Option<TaskRecord>> {
        self.repos
            .tasks
            .get_task_by_thread(thread_id)
            .await
            .map_err(RpcError::from)
    }

    pub async fn list_tasks(
        &self,
        status: Option<String>,
        limit: i64,
        cursor_updated_at: Option<i64>,
        cursor_id: Option<String>,
    ) -> RpcResult<Vec<TaskRecord>> {
        self.list_tasks_with_archive(
            status,
            ArchiveFilter::ActiveOnly,
            limit,
            cursor_updated_at,
            cursor_id,
        )
        .await
    }

    pub(crate) async fn list_tasks_with_archive(
        &self,
        status: Option<String>,
        archive_filter: ArchiveFilter,
        limit: i64,
        cursor_updated_at: Option<i64>,
        cursor_id: Option<String>,
    ) -> RpcResult<Vec<TaskRecord>> {
        self.repos
            .tasks
            .list_tasks(status, archive_filter, limit, cursor_updated_at, cursor_id)
            .await
            .map_err(RpcError::from)
    }

    pub async fn transition_task_status(
        &self,
        id: &str,
        to: TaskStatus,
        emit_kind: Option<&str>,
    ) -> RpcResult<TaskRecord> {
        let res = self
            .repos
            .tasks
            .transition_task_status(id, to, emit_kind.map(str::to_string))
            .await
            .map_err(RpcError::from)?;
        self.notify_status_change(&res.id, &res.status);
        Ok(res)
    }

    pub async fn transition_task_status_with_patch(
        &self,
        id: &str,
        to: TaskStatus,
        patch: Value,
        emit_kind: Option<&str>,
    ) -> RpcResult<TaskRecord> {
        let res = self
            .repos
            .tasks
            .transition_task_status_with_patch(
                id,
                to,
                super::task_patch::decode_transition(patch)?,
                emit_kind.map(str::to_string),
            )
            .await
            .map_err(RpcError::from)?;
        self.notify_status_change(&res.id, &res.status);
        Ok(res)
    }

    pub async fn append_task_done(
        &self,
        task_id: &str,
        run_id: Option<String>,
        payload: workstation_protocol::TaskDonePayload,
    ) -> RpcResult<EventEnvelope> {
        self.record_domain_event(
            Some(task_id.to_string()),
            run_id,
            workstation_protocol::event::TASK_DONE_KIND,
            payload.to_value(),
        )
        .await
    }

    pub(crate) async fn record_mobile_adhoc_done(
        &self,
        task_id: &str,
        passed: bool,
    ) -> RpcResult<EventEnvelope> {
        self.record_domain_event(
            Some(task_id.to_string()),
            None,
            "mobile_adhoc_done",
            json!({ "passed": passed }),
        )
        .await
    }

    pub(crate) async fn patch_task(&self, id: &str, patch: Value) -> RpcResult<TaskRecord> {
        let res = self
            .repos
            .tasks
            .patch_task(id, super::task_patch::decode(patch)?)
            .await
            .map_err(RpcError::from)?;
        Ok(res)
    }

    pub async fn insert_run(
        &self,
        id: &str,
        task_id: &str,
        attempt: i64,
        kind: &str,
        status: &str,
    ) -> RpcResult<RunRecord> {
        self.repos
            .tasks
            .insert_run(id, task_id, attempt, kind, status)
            .await
            .map_err(RpcError::from)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn finish_run(
        &self,
        run_id: &str,
        status: &str,
        exit_code: Option<i64>,
        summary: &str,
        tree_hash: &str,
        failure_sig: &str,
        verify_status: Option<&str>,
        cost_usd: f64,
        tokens: i64,
    ) -> RpcResult<()> {
        self.repos
            .tasks
            .finish_run(
                run_id,
                status,
                exit_code,
                summary,
                tree_hash,
                failure_sig,
                verify_status.map(str::to_string),
                cost_usd,
                tokens,
            )
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn task_total_tokens(&self, task_id: &str) -> i64 {
        self.repos
            .tasks
            .task_total_tokens(task_id)
            .await
            .unwrap_or(0)
    }

    pub(crate) async fn recent_runs(&self, task_id: &str, limit: i64) -> RpcResult<Vec<RunRecord>> {
        self.repos
            .tasks
            .recent_runs(task_id, limit)
            .await
            .map_err(RpcError::from)
    }

    pub async fn upsert_hypothesis(
        &self,
        task_id: &str,
        id: &str,
        statement: &str,
        status: &str,
        evidence: &str,
    ) -> RpcResult<()> {
        self.repos
            .tasks
            .upsert_hypothesis(task_id, id, statement, status, evidence)
            .await
            .map_err(RpcError::from)
    }

    pub async fn add_decision(&self, task_id: &str, title: &str, rationale: &str) -> RpcResult<()> {
        self.repos
            .tasks
            .add_decision(task_id, title, rationale)
            .await
            .map_err(RpcError::from)
    }

    pub async fn upsert_work_unit(
        &self,
        task_id: &str,
        id: &str,
        title: &str,
        status: &str,
    ) -> RpcResult<()> {
        self.repos
            .tasks
            .upsert_work_unit(task_id, id, title, status)
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn upsert_work_units_batch(
        &self,
        task_id: &str,
        units: Vec<(String, String, String)>,
    ) -> RpcResult<()> {
        self.repos
            .tasks
            .upsert_work_units_batch(task_id, units)
            .await
            .map_err(RpcError::from)
    }

    pub async fn save_verification(&self, v: &VerificationRecord) -> RpcResult<()> {
        self.repos
            .tasks
            .save_verification(v.clone())
            .await
            .map_err(RpcError::from)
    }

    pub async fn list_verifications(
        &self,
        task_id: &str,
        limit: i64,
    ) -> RpcResult<Vec<VerificationRecord>> {
        self.repos
            .tasks
            .list_verifications(task_id, limit)
            .await
            .map_err(RpcError::from)
    }

    pub async fn set_task_pr_link(
        &self,
        task_id: &str,
        provider: &str,
        url: &str,
        number: Option<i64>,
        head_sha: Option<&str>,
        ci_status: Option<&str>,
    ) -> RpcResult<Option<TaskRecord>> {
        self.repos
            .tasks
            .set_task_pr_link(
                task_id,
                provider,
                url,
                number,
                head_sha.map(str::to_string),
                ci_status.map(str::to_string),
            )
            .await
            .map_err(RpcError::from)
    }

    pub async fn set_task_ci_status(
        &self,
        task_id: &str,
        ci_status: &str,
        head_sha: Option<&str>,
    ) -> RpcResult<bool> {
        self.repos
            .tasks
            .set_task_ci_status(task_id, ci_status, head_sha.map(str::to_string))
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn set_task_archived(
        &self,
        task_id: &str,
        archived: bool,
    ) -> RpcResult<TaskRecord> {
        self.repos
            .tasks
            .set_task_archived(task_id, archived)
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn archive_or_delete_task(
        &self,
        task_id: &str,
        delete: bool,
    ) -> RpcResult<()> {
        self.repos
            .tasks
            .archive_or_delete_task(task_id, delete)
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn list_hypotheses(&self, task_id: &str) -> RpcResult<Vec<HypothesisRecord>> {
        self.repos
            .tasks
            .list_hypotheses(task_id)
            .await
            .map_err(RpcError::from)
    }

    pub async fn list_decisions(&self, task_id: &str) -> RpcResult<Vec<DecisionRecord>> {
        self.repos
            .tasks
            .list_decisions(task_id)
            .await
            .map_err(RpcError::from)
    }

    pub async fn list_work_units(&self, task_id: &str) -> RpcResult<Vec<WorkUnitRecord>> {
        self.repos
            .tasks
            .list_work_units(task_id)
            .await
            .map_err(RpcError::from)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn save_capsule(
        &self,
        task_id: &str,
        from_driver: &str,
        to_driver: &str,
        summary_md: &str,
        est_tokens: i64,
        omitted: i64,
        capsule: &Value,
    ) -> RpcResult<String> {
        self.repos
            .tasks
            .save_capsule(
                task_id,
                from_driver,
                to_driver,
                summary_md,
                est_tokens,
                omitted,
                capsule.clone(),
            )
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn set_task_driver_kind(
        &self,
        task_id: &str,
        driver_kind: &str,
    ) -> RpcResult<()> {
        self.repos
            .tasks
            .set_task_driver_kind(task_id, driver_kind)
            .await
            .map_err(RpcError::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{test_launch_req, test_store};

    #[test]
    fn archive_filter_parses_rpc_params() {
        assert_eq!(
            ArchiveFilter::from_rpc_params(&json!({})),
            ArchiveFilter::ActiveOnly
        );
        assert_eq!(
            ArchiveFilter::from_rpc_params(&json!({ "includeArchived": true })),
            ArchiveFilter::IncludeAll
        );
        assert_eq!(
            ArchiveFilter::from_rpc_params(&json!({ "archivedOnly": true })),
            ArchiveFilter::ArchivedOnly
        );
        assert_eq!(
            ArchiveFilter::from_rpc_params(&json!({ "archived": true, "includeArchived": true })),
            ArchiveFilter::ArchivedOnly
        );
    }

    #[tokio::test]
    async fn create_task_validates_goal_and_honors_idempotency() {
        let (dir, store) = test_store().await;
        let empty = test_launch_req("   ", dir.path());
        let err = store.create_task(&empty, "autonomy").await.unwrap_err();
        assert_eq!(err.code, "INVALID_INPUT");

        let mut req = test_launch_req("ship unit tests", dir.path());
        req.idempotency_key = Some("idem-1".into());
        let (t1, dedup1) = store.create_task(&req, "autonomy").await.unwrap();
        assert!(!dedup1);
        assert_eq!(t1.status, "ready");

        let (t2, dedup2) = store.create_task(&req, "autonomy").await.unwrap();
        assert!(dedup2);
        assert_eq!(t1.id, t2.id);
    }

    #[tokio::test]
    async fn patch_archive_filter_and_delete_task_lifecycle() {
        let (dir, store) = test_store().await;
        let (t1, _) = store
            .create_task(&test_launch_req("task one", dir.path()), "autonomy")
            .await
            .unwrap();
        let (t2, _) = store
            .create_task(&test_launch_req("task two", dir.path()), "autonomy")
            .await
            .unwrap();

        let patched = store
            .transition_task_status_with_patch(
                &t1.id,
                TaskStatus::Running,
                json!({
                    "title": "Renamed One",
                    "threadId": "thread-1",
                    "attempt": 2,
                    "spentUsd": 1.25,
                    "verifyCommands": ["cargo test"],
                    "protectedPaths": ["Cargo.lock"],
                }),
                None,
            )
            .await
            .unwrap();
        assert_eq!(patched.title, "Renamed One");
        assert_eq!(patched.status, "running");
        assert_eq!(patched.thread_id.as_deref(), Some("thread-1"));
        assert_eq!(patched.verify_commands, vec!["cargo test"]);
        assert_eq!(patched.protected_paths, vec!["Cargo.lock"]);

        // patch_task must reject untyped status writes while allowing metadata patches.
        let status_err = store
            .patch_task(&t1.id, json!({ "status": "done" }))
            .await
            .unwrap_err();
        assert_eq!(status_err.code, "INVALID_INPUT");
        let meta_only = store
            .patch_task(&t1.id, json!({ "spentUsd": 2.5 }))
            .await
            .unwrap();
        assert_eq!(meta_only.spent_usd, 2.5);
        assert_eq!(meta_only.status, "running");

        let by_thread = store.get_task_by_thread("thread-1").await.unwrap().unwrap();
        assert_eq!(by_thread.id, t1.id);

        let archived = store.set_task_archived(&t1.id, true).await.unwrap();
        assert!(archived.archived_at.is_some());

        let active = store
            .list_tasks_with_archive(None, ArchiveFilter::ActiveOnly, 20, None, None)
            .await
            .unwrap();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].id, t2.id);

        let only_archived = store
            .list_tasks_with_archive(None, ArchiveFilter::ArchivedOnly, 20, None, None)
            .await
            .unwrap();
        assert_eq!(only_archived.len(), 1);
        assert_eq!(only_archived[0].id, t1.id);

        let all = store
            .list_tasks_with_archive(None, ArchiveFilter::IncludeAll, 20, None, None)
            .await
            .unwrap();
        assert_eq!(all.len(), 2);

        store.archive_or_delete_task(&t1.id, true).await.unwrap();
        assert!(store.get_task(&t1.id).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn runs_verifications_hypotheses_decisions_and_work_units_persist() {
        let (dir, store) = test_store().await;
        let (task, _) = store
            .create_task(&test_launch_req("records test", dir.path()), "autonomy")
            .await
            .unwrap();

        let run = store
            .insert_run("run-1", &task.id, 1, "agent", "running")
            .await
            .unwrap();
        assert_eq!(run.id, "run-1");
        store
            .finish_run(
                "run-1",
                "done",
                Some(0),
                "completed cleanly",
                "tree123",
                "",
                Some("passed"),
                0.42,
                1250,
            )
            .await
            .unwrap();
        let runs = store.recent_runs(&task.id, 10).await.unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].status, "done");
        assert_eq!(runs[0].exit_code, Some(0));
        assert_eq!(runs[0].verify_status.as_deref(), Some("passed"));
        assert_eq!(runs[0].tokens, 1250);

        let ver = VerificationRecord {
            id: "ver-1".into(),
            task_id: task.id.clone(),
            run_id: Some("run-1".into()),
            attempt: 1,
            status: "passed".into(),
            commands: vec!["cargo test".into()],
            tree_hash: "abc123".into(),
            baseline_tree_hash: "abc000".into(),
            protected_violations: vec![],
            log_digest: json!({ "summary": "all green" }),
            log_artifact_id: None,
            created_at: now_ms(),
        };
        store.save_verification(&ver).await.unwrap();
        let vers = store.list_verifications(&task.id, 10).await.unwrap();
        assert_eq!(vers.len(), 1);
        assert_eq!(vers[0].status, "passed");

        store
            .upsert_hypothesis(&task.id, "h1", "initial", "open", "pending")
            .await
            .unwrap();
        store
            .upsert_hypothesis(&task.id, "h1", "initial", "rejected", "failed test")
            .await
            .unwrap();
        let hyps = store.list_hypotheses(&task.id).await.unwrap();
        assert_eq!(hyps.len(), 1);
        assert_eq!(hyps[0].status, "rejected");

        store
            .add_decision(&task.id, "Use pure builder", "Easier to test")
            .await
            .unwrap();
        assert_eq!(store.list_decisions(&task.id).await.unwrap().len(), 1);

        store
            .upsert_work_unit(&task.id, "wu-1", "Add tests", "in_progress")
            .await
            .unwrap();
        store
            .upsert_work_unit(&task.id, "wu-1", "Add tests", "done")
            .await
            .unwrap();
        let wus = store.list_work_units(&task.id).await.unwrap();
        assert_eq!(wus.len(), 1);
        assert_eq!(wus[0].status, "done");

        let cap_id = store
            .save_capsule(
                &task.id,
                "omp-rpc",
                "codex-rpc",
                "# Summary",
                42,
                3,
                &json!({ "ok": true }),
            )
            .await
            .unwrap();
        assert!(cap_id.starts_with("cap_"));

        let linked = store
            .set_task_pr_link(
                &task.id,
                "github",
                "https://github.com/ToBeDefined/Workstation/pull/142",
                Some(142),
                Some("deadbeef"),
                Some("pending"),
            )
            .await
            .unwrap()
            .expect("task should exist");
        assert_eq!(linked.pr_provider.as_deref(), Some("github"));
        assert_eq!(
            linked.pr_url.as_deref(),
            Some("https://github.com/ToBeDefined/Workstation/pull/142")
        );
        assert_eq!(linked.pr_number, Some(142));
        assert_eq!(linked.pr_head_sha.as_deref(), Some("deadbeef"));
        assert_eq!(linked.ci_status.as_deref(), Some("pending"));

        assert!(
            store
                .set_task_ci_status(&task.id, "fail", None)
                .await
                .unwrap()
        );
        let reloaded = store.get_task(&task.id).await.unwrap().unwrap();
        assert_eq!(reloaded.ci_status.as_deref(), Some("fail"));
        assert_eq!(reloaded.pr_head_sha.as_deref(), Some("deadbeef"));
    }

    #[tokio::test]
    async fn transition_task_status_enforces_domain_rules_and_rejects_invalid_jumps() {
        let (dir, store) = test_store().await;
        let (task, _) = store
            .create_task(&test_launch_req("transition guard", dir.path()), "autonomy")
            .await
            .unwrap();
        assert_eq!(task.status, "ready");

        // Ready -> Done is invalid (must run / verify first).
        let err = store
            .transition_task_status(&task.id, TaskStatus::Done, None)
            .await
            .unwrap_err();
        assert_eq!(err.code, "INVALID_INPUT");
        assert_eq!(
            store.get_task(&task.id).await.unwrap().unwrap().status,
            "ready"
        );

        // Ready -> Running -> Verifying -> Done is valid.
        let t = store
            .transition_task_status(&task.id, TaskStatus::Running, None)
            .await
            .unwrap();
        assert_eq!(t.status, "running");
        let t = store
            .transition_task_status(&task.id, TaskStatus::Verifying, None)
            .await
            .unwrap();
        assert_eq!(t.status, "verifying");
        let t = store
            .transition_task_status(&task.id, TaskStatus::Done, None)
            .await
            .unwrap();
        assert_eq!(t.status, "done");

        // Done -> Running is invalid; must go Done -> Ready first.
        let err = store
            .transition_task_status(&task.id, TaskStatus::Running, None)
            .await
            .unwrap_err();
        assert_eq!(err.code, "INVALID_INPUT");

        // Reactivation Done -> Ready -> Running succeeds.
        let t = store
            .transition_task_status(&task.id, TaskStatus::Ready, None)
            .await
            .unwrap();
        assert_eq!(t.status, "ready");
        let t = store
            .transition_task_status(&task.id, TaskStatus::Running, None)
            .await
            .unwrap();
        assert_eq!(t.status, "running");
    }
}
