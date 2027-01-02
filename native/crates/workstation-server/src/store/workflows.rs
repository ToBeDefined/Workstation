use super::Store;
use crate::types::*;
use serde_json::Value;

impl Store {
    pub async fn child_runtime_map(
        &self,
        parent_id: &str,
    ) -> std::collections::HashMap<String, (String, i64)> {
        self.repos
            .workflows
            .child_runtime_map(parent_id)
            .await
            .unwrap_or_default()
    }

    pub async fn set_task_mobile_spec(&self, task_id: &str, spec_json: &str) -> RpcResult<()> {
        self.repos
            .workflows
            .set_task_mobile_spec(task_id, spec_json)
            .await
            .map_err(RpcError::from)
    }

    pub async fn get_task_mobile_spec(
        &self,
        task_id: &str,
    ) -> Option<workstation_domain::MobileVerifySpec> {
        self.repos
            .workflows
            .get_task_mobile_spec(task_id)
            .await
            .ok()
            .flatten()
    }

    pub async fn set_task_workflow_spec(&self, task_id: &str, spec_json: &str) -> RpcResult<()> {
        self.repos
            .workflows
            .set_task_workflow_spec(task_id, spec_json)
            .await
            .map_err(RpcError::from)
    }

    pub async fn get_workflow_spec(&self, task_id: &str) -> Option<Value> {
        self.repos
            .workflows
            .get_workflow_spec(task_id)
            .await
            .ok()
            .flatten()
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn insert_mobile_run(
        &self,
        id: &str,
        task_id: &str,
        platform: &str,
        device_id: &str,
        status: &str,
        summary: &str,
        evidence: &Value,
    ) -> RpcResult<()> {
        self.repos
            .workflows
            .insert_mobile_run(
                id,
                task_id,
                platform,
                device_id,
                status,
                summary,
                evidence.clone(),
            )
            .await
            .map_err(RpcError::from)
    }

    pub async fn list_mobile_runs(&self, task_id: Option<String>, limit: i64) -> Vec<Value> {
        self.repos
            .workflows
            .list_mobile_runs(task_id, limit)
            .await
            .unwrap_or_default()
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn upsert_workflow_node(
        &self,
        parent_id: &str,
        node_id: &str,
        title: &str,
        kind: &str,
        status: &str,
        child_task_id: Option<&str>,
        summary: &str,
        attempt: Option<i64>,
    ) -> RpcResult<()> {
        self.repos
            .workflows
            .upsert_workflow_node(
                parent_id,
                node_id,
                title,
                kind,
                status,
                child_task_id.map(str::to_string),
                summary,
                attempt,
            )
            .await
            .map_err(RpcError::from)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn complete_workflow_node_ok(
        &self,
        parent_id: &str,
        node_id: &str,
        title: &str,
        kind: &str,
        child_task_id: Option<&str>,
        summary: &str,
        attempt: i64,
    ) -> RpcResult<Vec<Value>> {
        self.repos
            .workflows
            .complete_workflow_node_ok(
                parent_id,
                node_id,
                title,
                kind,
                child_task_id.map(str::to_string),
                summary,
                attempt,
            )
            .await
            .map_err(RpcError::from)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn create_workflow_child_task(
        &self,
        req: &LaunchRequest,
        parent_id: &str,
        node_id: &str,
        node_title: &str,
        node_kind: &str,
        attempt: i64,
        mark_local_trusted: bool,
    ) -> RpcResult<(TaskRecord, bool)> {
        self.repos
            .workflows
            .create_workflow_child_task(
                req.clone(),
                parent_id,
                node_id,
                node_title,
                node_kind,
                attempt,
                mark_local_trusted,
            )
            .await
            .map_err(RpcError::from)
    }

    pub async fn list_workflow_nodes(&self, parent_id: &str) -> Vec<Value> {
        self.repos
            .workflows
            .list_workflow_nodes(parent_id)
            .await
            .unwrap_or_default()
    }

    pub async fn list_child_open_gates(&self, parent_id: &str) -> Vec<GateRecord> {
        self.repos
            .workflows
            .list_child_open_gates(parent_id)
            .await
            .unwrap_or_default()
    }

    pub async fn sum_child_spent(&self, parent_id: &str) -> f64 {
        self.repos
            .workflows
            .sum_child_spent(parent_id)
            .await
            .unwrap_or(0.0)
    }

    pub(crate) async fn list_child_paused_tasks(&self, parent_id: &str) -> Vec<String> {
        self.repos
            .workflows
            .list_child_paused_tasks(parent_id)
            .await
            .unwrap_or_default()
    }

    pub async fn get_workflow_graph_version(&self, task_id: &str) -> i64 {
        self.repos
            .workflows
            .get_workflow_graph_version(task_id)
            .await
            .unwrap_or(1)
    }

    #[cfg(test)]
    pub(crate) async fn save_workflow_layout(
        &self,
        task_id: &str,
        layout: &Value,
    ) -> RpcResult<i64> {
        self.repos
            .workflows
            .save_workflow_layout(task_id, layout.clone())
            .await
            .map_err(RpcError::from)
    }

    pub async fn get_workflow_layout_and_origin(
        &self,
        task_id: &str,
    ) -> (Value, Option<String>, Option<i64>) {
        self.repos
            .workflows
            .get_workflow_layout_and_origin(task_id)
            .await
            .unwrap_or_else(|_| (serde_json::json!({}), None, None))
    }

    pub async fn set_task_workflow_origin_and_layout(
        &self,
        task_id: &str,
        template_id: Option<&str>,
        template_version: Option<i64>,
        layout: Option<&Value>,
    ) -> RpcResult<()> {
        self.repos
            .workflows
            .set_task_workflow_origin_and_layout(
                task_id,
                template_id.map(str::to_string),
                template_version,
                layout.cloned(),
            )
            .await
            .map_err(RpcError::from)
    }
}

#[cfg(test)]
mod tests {
    use crate::store::{test_launch_req, test_store};
    use serde_json::json;

    #[tokio::test]
    async fn specs_mobile_runs_workflow_nodes_and_layout_round_trip() {
        let (dir, store) = test_store().await;
        let (parent, _) = store
            .create_task(&test_launch_req("workflow parent", dir.path()), "workflow")
            .await
            .unwrap();

        let mobile_spec = json!({
            "platform": "ios",
            "appBundleId": "com.example.app",
            "checks": ["launch"]
        });
        store
            .set_task_mobile_spec(&parent.id, &mobile_spec.to_string())
            .await
            .unwrap();
        let loaded_mobile = store.get_task_mobile_spec(&parent.id).await.unwrap();
        assert_eq!(loaded_mobile.platform, "ios");

        let wf_spec = json!({ "name": "CI", "nodes": [] });
        store
            .set_task_workflow_spec(&parent.id, &wf_spec.to_string())
            .await
            .unwrap();
        assert_eq!(
            store.get_workflow_spec(&parent.id).await.unwrap()["name"],
            "CI"
        );

        store
            .insert_mobile_run(
                "mrun-1",
                &parent.id,
                "ios",
                "sim-1",
                "passed",
                "verified",
                &json!({ "id": "mrun-1", "screenshots": [] }),
            )
            .await
            .unwrap();
        let mruns = store.list_mobile_runs(Some(parent.id.clone()), 10).await;
        assert_eq!(mruns.len(), 1);
        assert_eq!(mruns[0]["id"], "mrun-1");

        store
            .upsert_workflow_node(
                &parent.id,
                "n1",
                "Build",
                "agent",
                "running",
                None,
                "starting",
                Some(1),
            )
            .await
            .unwrap();
        store
            .upsert_workflow_node(
                &parent.id,
                "n1",
                "Build",
                "agent",
                "done",
                None,
                "finished",
                Some(1),
            )
            .await
            .unwrap();
        let nodes = store.list_workflow_nodes(&parent.id).await;
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0]["status"], "done");
        assert_eq!(nodes[0]["summary"], "finished");

        let layout = json!({ "nodes": { "n1": { "x": 10, "y": 20 } } });
        store
            .save_workflow_layout(&parent.id, &layout)
            .await
            .unwrap();
        store
            .set_task_workflow_origin_and_layout(&parent.id, Some("tpl-ci"), Some(2), None)
            .await
            .unwrap();
        let (loaded_layout, tpl_id, tpl_ver) =
            store.get_workflow_layout_and_origin(&parent.id).await;
        assert_eq!(loaded_layout["nodes"]["n1"]["x"], 10);
        assert_eq!(tpl_id.as_deref(), Some("tpl-ci"));
        assert_eq!(tpl_ver, Some(2));
        assert_eq!(store.get_workflow_graph_version(&parent.id).await, 1);
    }

    #[tokio::test]
    async fn child_runtime_map_gates_spent_and_paused_queries_work() {
        let (dir, store) = test_store().await;
        let (parent, _) = store
            .create_task(&test_launch_req("parent", dir.path()), "workflow")
            .await
            .unwrap();

        let mut c1_req = test_launch_req("child 1", dir.path());
        c1_req.parent_task_id = Some(parent.id.clone());
        let (c1, _) = store.create_task(&c1_req, "autonomy").await.unwrap();
        store
            .transition_task_status_with_patch(
                &c1.id,
                workstation_domain::TaskStatus::Paused,
                json!({ "spentUsd": 1.5 }),
                None,
            )
            .await
            .unwrap();

        let mut c2_req = test_launch_req("child 2", dir.path());
        c2_req.parent_task_id = Some(parent.id.clone());
        let (c2, _) = store.create_task(&c2_req, "autonomy").await.unwrap();
        store
            .transition_task_status_with_patch(
                &c2.id,
                workstation_domain::TaskStatus::Running,
                json!({ "spentUsd": 2.25 }),
                None,
            )
            .await
            .unwrap();
        store
            .create_gate(
                Some(c2.id.clone()),
                "permission",
                "Child gate",
                "Approve",
                "low",
                &json!({}),
                vec![],
                None,
                json!({}),
                None,
            )
            .await
            .unwrap();

        let map = store.child_runtime_map(&parent.id).await;
        assert_eq!(map.get(&c1.id), Some(&("paused".to_string(), 0)));
        assert_eq!(map.get(&c2.id), Some(&("waiting_gate".to_string(), 1)));

        let child_gates = store.list_child_open_gates(&parent.id).await;
        assert_eq!(child_gates.len(), 1);
        assert_eq!(child_gates[0].task_id.as_deref(), Some(c2.id.as_str()));

        let total_spent = store.sum_child_spent(&parent.id).await;
        assert!((total_spent - 3.75).abs() < 1e-6);

        let paused = store.list_child_paused_tasks(&parent.id).await;
        assert_eq!(paused.len(), 2);
    }

    #[tokio::test]
    async fn complete_workflow_node_ok_updates_node_prunes_hypotheses_and_emits_two_events() {
        let (dir, store) = test_store().await;
        let (parent, _) = store
            .create_task(&test_launch_req("wf complete", dir.path()), "workflow")
            .await
            .unwrap();

        // Seed initial running node with a child_task_id so we verify COALESCE preserves it.
        store
            .upsert_workflow_node(
                &parent.id,
                "node_build",
                "Build",
                "agent",
                "running",
                Some("child_123"),
                "in progress",
                Some(2),
            )
            .await
            .unwrap();

        let mut ev_rx = store.hub.event_tx.subscribe();
        let rows = store
            .complete_workflow_node_ok(
                &parent.id,
                "node_build",
                "Build",
                "agent",
                None,
                "all checks passed",
                2,
            )
            .await
            .unwrap();

        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["nodeId"], "node_build");
        assert_eq!(rows[0]["status"], "done");
        assert_eq!(rows[0]["summary"], "all checks passed");
        assert_eq!(rows[0]["childTaskId"], "child_123");

        // Verify wf_node_build hypothesis was recorded (205->200 pruning is tested in workstation-infrastructure).
        let hyps = store.list_hypotheses(&parent.id).await.unwrap();
        let wf_hyp = hyps.iter().find(|h| h.id == "wf_node_build");
        assert_eq!(wf_hyp.map(|h| h.status.as_str()), Some("supported"));

        // Verify both events were published on Hub in order.
        let ev1 = ev_rx
            .try_recv()
            .expect("expected hypothesis_recorded event");
        assert_eq!(ev1.kind, "hypothesis_recorded");
        assert_eq!(ev1.task_id.as_deref(), Some(parent.id.as_str()));
        assert_eq!(ev1.payload["id"], "wf_node_build");
        assert_eq!(ev1.payload["status"], "supported");

        let ev2 = ev_rx.try_recv().expect("expected workflow_node_done event");
        assert_eq!(ev2.kind, "workflow_node_done");
        assert_eq!(ev2.task_id.as_deref(), Some(parent.id.as_str()));
        assert_eq!(ev2.payload["nodeId"], "node_build");
        assert_eq!(ev2.payload["attempt"], 2);
        assert_eq!(ev2.payload["summary"], "all checks passed");
    }

    #[tokio::test]
    async fn create_workflow_child_task_handles_validation_trust_tagging_and_idempotency() {
        let (dir, store) = test_store().await;
        let (parent, _) = store
            .create_task(&test_launch_req("wf parent", dir.path()), "workflow")
            .await
            .unwrap();

        // Empty/whitespace goal is rejected without creating a workflow node.
        let mut empty_req = test_launch_req("   ", dir.path());
        empty_req.parent_task_id = Some(parent.id.clone());
        let err = store
            .create_workflow_child_task(&empty_req, &parent.id, "node_bad", "Bad", "agent", 1, true)
            .await
            .unwrap_err();
        assert_eq!(err.code, "INVALID_INPUT");
        assert!(store.list_workflow_nodes(&parent.id).await.is_empty());

        // Create child task with local trust tagging and idempotency key.
        let mut ev_rx = store.hub.event_tx.subscribe();
        let mut req = test_launch_req("run unit tests", dir.path());
        req.parent_task_id = Some(parent.id.clone());
        req.idempotency_key = Some("wf-child-idem-1".into());
        let (child, hit1) = store
            .create_workflow_child_task(&req, &parent.id, "node_test", "Test", "agent", 1, true)
            .await
            .unwrap();
        assert!(!hit1);
        assert_eq!(child.parent_task_id.as_deref(), Some(parent.id.as_str()));
        assert_eq!(child.status, "ready");

        // Published task_created event on Hub
        let ev = ev_rx.try_recv().expect("expected task_created event");
        assert_eq!(ev.kind, "task_created");
        assert_eq!(ev.task_id.as_deref(), Some(child.id.as_str()));

        // Local trust origin persisted in meta table
        let origin_key = format!("task_origin:{}", child.id);
        let origin_val = store.meta_get(&origin_key).await;
        assert_eq!(origin_val.as_deref(), Some("local"));

        // Workflow node upserted with child_task_id and running status
        let nodes = store.list_workflow_nodes(&parent.id).await;
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0]["nodeId"], "node_test");
        assert_eq!(nodes[0]["status"], "running");
        assert_eq!(nodes[0]["childTaskId"], child.id);
        assert_eq!(nodes[0]["attempt"], 1);

        // Idempotency hit returns existing child task, does not emit duplicate task_created, and updates node attempt
        let (child_again, hit2) = store
            .create_workflow_child_task(&req, &parent.id, "node_test", "Test", "agent", 2, false)
            .await
            .unwrap();
        assert!(hit2);
        assert_eq!(child_again.id, child.id);
        assert!(ev_rx.try_recv().is_err());

        let nodes_after = store.list_workflow_nodes(&parent.id).await;
        assert_eq!(nodes_after.len(), 1);
        assert_eq!(nodes_after[0]["attempt"], 2);

        // Child created with mark_local_trusted = false does not set task_origin
        let mut req_untrusted = test_launch_req("remote child", dir.path());
        req_untrusted.parent_task_id = Some(parent.id.clone());
        let (untrusted_child, hit3) = store
            .create_workflow_child_task(
                &req_untrusted,
                &parent.id,
                "node_remote",
                "Remote",
                "agent",
                1,
                false,
            )
            .await
            .unwrap();
        assert!(!hit3);
        let untrusted_key = format!("task_origin:{}", untrusted_child.id);
        let untrusted_origin = store.meta_get(&untrusted_key).await;
        assert_eq!(untrusted_origin, None);
    }
}
