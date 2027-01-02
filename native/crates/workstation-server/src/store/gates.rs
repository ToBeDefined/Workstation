use super::Store;
use crate::types::*;
use serde_json::Value;
use workstation_protocol::CreateGateInput;

impl Store {
    #[allow(clippy::too_many_arguments)]
    pub async fn create_gate(
        &self,
        task_id: Option<String>,
        kind: &str,
        title: &str,
        summary: &str,
        risk_class: &str,
        action: &Value,
        choices: Vec<GateChoice>,
        recommended: Option<String>,
        context: Value,
        idempotency_key: Option<String>,
    ) -> RpcResult<(GateRecord, bool)> {
        let input = CreateGateInput {
            task_id,
            kind: kind.to_string(),
            title: title.to_string(),
            summary: summary.to_string(),
            risk_class: risk_class.to_string(),
            action: action.clone(),
            choices,
            recommended,
            context,
            idempotency_key,
        };
        let (g, deduped, updated_waiting_gate) = self
            .repos
            .gates
            .create_gate(input)
            .await
            .map_err(RpcError::from)?;
        if updated_waiting_gate && let Some(tid) = g.task_id.as_deref() {
            self.notify_status_change(tid, "waiting_gate");
        }
        Ok((g, deduped))
    }

    pub async fn resolve_gate(&self, req: &GateResolveRequest) -> RpcResult<GateRecord> {
        self.resolve_gate_with_transition(req).await.map(|(g, _)| g)
    }

    pub(crate) async fn resolve_gate_with_transition(
        &self,
        req: &GateResolveRequest,
    ) -> RpcResult<(GateRecord, bool)> {
        self.repos
            .gates
            .resolve_gate_with_transition(req.clone())
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn cancel_gate_from_driver(
        &self,
        gate_id: &str,
    ) -> RpcResult<Option<GateRecord>> {
        self.repos
            .gates
            .cancel_gate_from_driver(gate_id)
            .await
            .map_err(RpcError::from)
    }

    pub async fn get_gate_note(&self, gate_id: &str) -> Option<String> {
        self.repos.gates.get_gate_note(gate_id).await.ok().flatten()
    }

    pub async fn get_gate(&self, gate_id: &str) -> RpcResult<Option<GateRecord>> {
        self.repos
            .gates
            .get_gate(gate_id)
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn get_gate_context(
        &self,
        gate_id: &str,
    ) -> workstation_application::ports::GateContext {
        self.repos
            .gates
            .get_gate_context(gate_id)
            .await
            .unwrap_or_default()
    }

    pub async fn list_gates(
        &self,
        status: Option<String>,
        task_id: Option<String>,
        limit: i64,
    ) -> RpcResult<Vec<GateRecord>> {
        self.repos
            .gates
            .list_gates(status, task_id, limit)
            .await
            .map_err(RpcError::from)
    }

    pub async fn enqueue_steer(&self, task_id: &str, text: &str, mode: &str) -> RpcResult<String> {
        self.enqueue_steer_with_attachments(task_id, text, mode, &[])
            .await
    }

    pub async fn enqueue_steer_with_attachments(
        &self,
        task_id: &str,
        text: &str,
        mode: &str,
        attachments: &[PromptAttachment],
    ) -> RpcResult<String> {
        self.repos
            .gates
            .enqueue_steer_with_attachments(task_id, text, mode, attachments.to_vec())
            .await
            .map_err(RpcError::from)
    }

    #[cfg(test)]
    pub(crate) async fn drain_queued_steer(
        &self,
        task_id: &str,
        limit: i64,
    ) -> RpcResult<Vec<(String, String)>> {
        let items = self.drain_queued_steer_items(task_id, limit).await?;
        Ok(items.into_iter().map(|i| (i.id, i.text)).collect())
    }

    pub async fn drain_queued_steer_items(
        &self,
        task_id: &str,
        limit: i64,
    ) -> RpcResult<Vec<QueuedSteerItem>> {
        self.repos
            .gates
            .drain_queued_steer_items(task_id, limit)
            .await
            .map_err(RpcError::from)
    }

    /// Read-only view of queued steer items. Items stay 'queued' until explicitly acknowledged via
    /// consume_steer_ids, so a workflow tick that does not start any agent node never drops user directives.
    #[cfg(test)]
    pub(crate) async fn peek_queued_steer(
        &self,
        task_id: &str,
        limit: i64,
    ) -> Vec<(String, String)> {
        self.peek_queued_steer_items(task_id, limit)
            .await
            .into_iter()
            .map(|i| (i.id, i.text))
            .collect()
    }

    pub async fn peek_queued_steer_items(&self, task_id: &str, limit: i64) -> Vec<QueuedSteerItem> {
        self.repos
            .gates
            .peek_queued_steer_items(task_id, limit)
            .await
            .unwrap_or_default()
    }

    pub(crate) async fn consume_steer_ids(&self, ids: &[String]) -> RpcResult<usize> {
        self.repos
            .gates
            .consume_steer_ids(ids.to_vec())
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn mark_gates_consumed(&self, ids: &[String]) -> RpcResult<()> {
        self.repos
            .gates
            .mark_gates_consumed(ids.to_vec())
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn list_unconsumed_resolved_gates(
        &self,
        task_id: &str,
        kinds: &[&str],
    ) -> Vec<(GateRecord, Value)> {
        let kinds_owned: Vec<String> = kinds.iter().map(|s| (*s).to_string()).collect();
        self.repos
            .gates
            .list_unconsumed_resolved_gates(task_id, kinds_owned)
            .await
            .unwrap_or_default()
    }

    pub async fn open_workflow_gate_node_ids(
        &self,
        task_id: &str,
    ) -> std::collections::HashSet<String> {
        self.repos
            .gates
            .open_workflow_gate_node_ids(task_id)
            .await
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub(crate) async fn has_open_gates(&self, task_id: &str) -> bool {
        self.repos
            .gates
            .has_open_gates(task_id)
            .await
            .unwrap_or(false)
    }

    pub(crate) async fn last_workflow_budget_gate_base(&self, task_id: &str) -> Option<f64> {
        self.repos
            .gates
            .last_workflow_budget_gate_base(task_id)
            .await
            .ok()
            .flatten()
    }

    pub(crate) async fn cancel_open_workflow_gates(
        &self,
        task_id: &str,
        reason: &str,
    ) -> RpcResult<usize> {
        self.repos
            .gates
            .cancel_open_workflow_gates(task_id, reason)
            .await
            .map_err(RpcError::from)
    }

    #[cfg(test)]
    pub(crate) async fn queued_steer_count(&self, task_id: &str) -> i64 {
        self.repos
            .gates
            .queued_steer_count(task_id)
            .await
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{test_launch_req, test_store};
    use serde_json::json;

    fn allow_deny_choices() -> Vec<GateChoice> {
        vec![
            GateChoice {
                id: "allow".into(),
                label: "Allow".into(),
                rule_prefixes: Vec::new(),
            },
            GateChoice {
                id: "deny".into(),
                label: "Deny".into(),
                rule_prefixes: Vec::new(),
            },
        ]
    }

    #[tokio::test]
    async fn create_and_resolve_gate_enforces_revision_digest_choice_and_idempotency() {
        let (dir, store) = test_store().await;
        let (task, _) = store
            .create_task(&test_launch_req("gate test", dir.path()), "autonomy")
            .await
            .unwrap();
        store
            .transition_task_status(&task.id, workstation_domain::TaskStatus::Running, None)
            .await
            .unwrap();

        let (g1, dedup1) = store
            .create_gate(
                Some(task.id.clone()),
                "permission",
                "Run deploy?",
                "Needs approval",
                "high",
                &json!({ "cmd": "deploy" }),
                allow_deny_choices(),
                Some("allow".into()),
                json!({ "nodeId": "n1" }),
                Some("gate-idem-1".into()),
            )
            .await
            .unwrap();
        assert!(!dedup1);
        assert_eq!(g1.status, "open");
        assert!(store.has_open_gates(&task.id).await);

        let updated_task = store.get_task(&task.id).await.unwrap().unwrap();
        assert_eq!(updated_task.status, "waiting_gate");

        // Idempotent creation returns the same gate.
        let (g1_again, dedup2) = store
            .create_gate(
                Some(task.id.clone()),
                "permission",
                "Run deploy?",
                "Needs approval",
                "high",
                &json!({ "cmd": "deploy" }),
                allow_deny_choices(),
                Some("allow".into()),
                json!({}),
                Some("gate-idem-1".into()),
            )
            .await
            .unwrap();
        assert!(dedup2);
        assert_eq!(g1.id, g1_again.id);

        // Wrong revision -> VERSION_CONFLICT
        let err = store
            .resolve_gate(&GateResolveRequest {
                gate_id: g1.id.clone(),
                choice: "allow".into(),
                expected_revision: Some(g1.revision + 5),
                action_digest: None,
                note: None,
                idempotency_key: None,
            })
            .await
            .unwrap_err();
        assert_eq!(err.code, "VERSION_CONFLICT");

        // Wrong action_digest -> VERSION_CONFLICT
        let err = store
            .resolve_gate(&GateResolveRequest {
                gate_id: g1.id.clone(),
                choice: "allow".into(),
                expected_revision: Some(g1.revision),
                action_digest: Some("wrong-digest".into()),
                note: None,
                idempotency_key: None,
            })
            .await
            .unwrap_err();
        assert_eq!(err.code, "VERSION_CONFLICT");

        // Disallowed choice -> INVALID_INPUT
        let err = store
            .resolve_gate(&GateResolveRequest {
                gate_id: g1.id.clone(),
                choice: "invalid_option".into(),
                expected_revision: Some(g1.revision),
                action_digest: Some(g1.action_digest.clone()),
                note: None,
                idempotency_key: None,
            })
            .await
            .unwrap_err();
        assert_eq!(err.code, "INVALID_INPUT");

        // Happy path resolution
        let (resolved, transitioned) = store
            .resolve_gate_with_transition(&GateResolveRequest {
                gate_id: g1.id.clone(),
                choice: "allow".into(),
                expected_revision: Some(g1.revision),
                action_digest: Some(g1.action_digest.clone()),
                note: Some("looks safe".into()),
                idempotency_key: None,
            })
            .await
            .unwrap();
        assert!(transitioned);
        assert_eq!(resolved.status, "resolved");
        assert_eq!(resolved.choice.as_deref(), Some("allow"));
        assert_eq!(
            store.get_gate_note(&g1.id).await.as_deref(),
            Some("looks safe")
        );

        // Re-resolving with same choice is idempotent (transitioned = false)
        let (_, transitioned_again) = store
            .resolve_gate_with_transition(&GateResolveRequest {
                gate_id: g1.id.clone(),
                choice: "allow".into(),
                expected_revision: None,
                action_digest: None,
                note: None,
                idempotency_key: None,
            })
            .await
            .unwrap();
        assert!(!transitioned_again);

        // Re-resolving with conflicting choice -> GATE_ALREADY_RESOLVED
        let err = store
            .resolve_gate(&GateResolveRequest {
                gate_id: g1.id.clone(),
                choice: "deny".into(),
                expected_revision: None,
                action_digest: None,
                note: None,
                idempotency_key: None,
            })
            .await
            .unwrap_err();
        assert_eq!(err.code, "GATE_ALREADY_RESOLVED");
    }

    #[tokio::test]
    async fn secret_input_gate_omits_note_and_cancel_and_steer_queue_work() {
        let (dir, store) = test_store().await;
        let (task, _) = store
            .create_task(&test_launch_req("secret gate", dir.path()), "autonomy")
            .await
            .unwrap();

        let (secret_gate, _) = store
            .create_gate(
                Some(task.id.clone()),
                "input_request",
                "API Token",
                "Enter token",
                "high",
                &json!({ "kind": "secret" }),
                vec![GateChoice {
                    id: "submit".into(),
                    label: "Submit".into(),
                    rule_prefixes: Vec::new(),
                }],
                None,
                json!({ "isSecret": true, "prefill": "should-hide" }),
                None,
            )
            .await
            .unwrap();
        assert_eq!(secret_gate.is_secret, Some(true));
        assert_eq!(secret_gate.prefill, None);

        store
            .resolve_gate(&GateResolveRequest {
                gate_id: secret_gate.id.clone(),
                choice: "submit".into(),
                expected_revision: None,
                action_digest: None,
                note: Some("super-secret-value".into()),
                idempotency_key: None,
            })
            .await
            .unwrap();
        assert_eq!(store.get_gate_note(&secret_gate.id).await, None);

        let (wf_gate, _) = store
            .create_gate(
                Some(task.id.clone()),
                "workflow_approval",
                "Approve step",
                "Continue?",
                "medium",
                &json!({ "step": "deploy" }),
                allow_deny_choices(),
                None,
                json!({ "nodeId": "deploy_node" }),
                None,
            )
            .await
            .unwrap();
        assert!(
            store
                .open_workflow_gate_node_ids(&task.id)
                .await
                .contains("deploy_node")
        );
        let cancelled = store
            .cancel_open_workflow_gates(&task.id, "superseded")
            .await
            .unwrap();
        assert_eq!(cancelled, 1);
        assert_eq!(
            store.get_gate(&wf_gate.id).await.unwrap().unwrap().status,
            "cancelled"
        );

        let s1 = store
            .enqueue_steer(&task.id, "first steer", "queue")
            .await
            .unwrap();
        let s2 = store
            .enqueue_steer(&task.id, "second steer", "queue")
            .await
            .unwrap();
        assert_eq!(store.queued_steer_count(&task.id).await, 2);
        let peeked = store.peek_queued_steer(&task.id, 10).await;
        assert_eq!(peeked.len(), 2);
        assert_eq!(store.consume_steer_ids(&[s1]).await.unwrap(), 1);
        let drained = store.drain_queued_steer(&task.id, 10).await.unwrap();
        assert_eq!(drained, vec![(s2, "second steer".to_string())]);
        assert_eq!(store.queued_steer_count(&task.id).await, 0);
    }

    #[tokio::test]
    async fn cancel_gate_from_driver_updates_db_emits_event_and_is_idempotent() {
        let (dir, store) = test_store().await;
        let (task, _) = store
            .create_task(
                &test_launch_req("driver cancel gate", dir.path()),
                "autonomy",
            )
            .await
            .unwrap();
        let (gate, _) = store
            .create_gate(
                Some(task.id.clone()),
                "permission",
                "Run build?",
                "Approve build",
                "medium",
                &json!({ "cmd": "cargo build" }),
                allow_deny_choices(),
                Some("allow".into()),
                json!({ "nodeId": "n-build", "attempt": 1 }),
                None,
            )
            .await
            .unwrap();

        let mut ev_rx = store.hub.event_tx.subscribe();
        let cancelled = store
            .cancel_gate_from_driver(&gate.id)
            .await
            .unwrap()
            .expect("open gate should be cancelled");
        assert_eq!(cancelled.id, gate.id);
        assert_eq!(cancelled.status, "cancelled");
        assert_eq!(cancelled.revision, gate.revision + 1);
        assert!(cancelled.resolved_at.is_some());

        // Persisted in SQLite
        let persisted = store.get_gate(&gate.id).await.unwrap().unwrap();
        assert_eq!(persisted.status, "cancelled");
        assert_eq!(persisted.revision, gate.revision + 1);

        // Published to Hub
        let ev = ev_rx.try_recv().expect("expected gate_cancelled event");
        assert_eq!(ev.kind, "gate_cancelled");
        assert_eq!(ev.task_id.as_deref(), Some(task.id.as_str()));
        assert_eq!(ev.payload["gateId"], json!(gate.id));
        assert_eq!(ev.payload["revision"], json!(cancelled.revision));

        // Cancelling again or cancelling missing gate returns Ok(None) and emits no event
        assert!(
            store
                .cancel_gate_from_driver(&gate.id)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            store
                .cancel_gate_from_driver("gate_nonexistent")
                .await
                .unwrap()
                .is_none()
        );
        assert!(ev_rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn get_gate_context_mark_consumed_and_list_unconsumed_resolved_gates() {
        let (dir, store) = test_store().await;
        let (task_a, _) = store
            .create_task(&test_launch_req("task a", dir.path()), "autonomy")
            .await
            .unwrap();
        let (task_b, _) = store
            .create_task(&test_launch_req("task b", dir.path()), "autonomy")
            .await
            .unwrap();

        let ctx_1 = json!({ "nodeId": "n1", "reason": "approval" });
        let (g1, _) = store
            .create_gate(
                Some(task_a.id.clone()),
                "workflow_approval",
                "Approve n1",
                "Proceed?",
                "medium",
                &json!({ "node": "n1" }),
                allow_deny_choices(),
                None,
                ctx_1.clone(),
                None,
            )
            .await
            .unwrap();
        let ctx_2 = json!({ "nodeId": "n2", "prefill": "default-val", "multiline": true });
        let (g2, _) = store
            .create_gate(
                Some(task_a.id.clone()),
                "input_request",
                "Provide input",
                "Enter value",
                "low",
                &json!({ "node": "n2" }),
                vec![GateChoice {
                    id: "submit".into(),
                    label: "Submit".into(),
                    rule_prefixes: Vec::new(),
                }],
                None,
                ctx_2.clone(),
                None,
            )
            .await
            .unwrap();
        let (g_other_kind, _) = store
            .create_gate(
                Some(task_a.id.clone()),
                "permission",
                "Other kind",
                "Perm",
                "low",
                &json!({}),
                allow_deny_choices(),
                None,
                json!({ "ignored": true }),
                None,
            )
            .await
            .unwrap();
        let (_g_open, _) = store
            .create_gate(
                Some(task_a.id.clone()),
                "workflow_approval",
                "Still open",
                "Open",
                "low",
                &json!({}),
                allow_deny_choices(),
                None,
                json!({ "nodeId": "open" }),
                None,
            )
            .await
            .unwrap();
        let (g_task_b, _) = store
            .create_gate(
                Some(task_b.id.clone()),
                "workflow_approval",
                "Task B gate",
                "Other task",
                "low",
                &json!({}),
                allow_deny_choices(),
                None,
                json!({ "nodeId": "b1" }),
                None,
            )
            .await
            .unwrap();

        let ctx = store.get_gate_context(&g1.id).await;
        assert_eq!(ctx.node_id.as_deref(), Some("n1"));
        assert_eq!(ctx.reason.as_deref(), Some("approval"));
        assert_eq!(
            store.get_gate_context("gate_missing").await,
            Default::default()
        );

        // Resolve g1, g2, g_other_kind, and g_task_b
        for (gid, choice) in [
            (&g1.id, "allow"),
            (&g2.id, "submit"),
            (&g_other_kind.id, "allow"),
            (&g_task_b.id, "allow"),
        ] {
            store
                .resolve_gate(&GateResolveRequest {
                    gate_id: gid.clone(),
                    choice: choice.into(),
                    expected_revision: None,
                    action_digest: None,
                    note: None,
                    idempotency_key: None,
                })
                .await
                .unwrap();
        }

        // Empty kinds -> empty vec
        assert!(
            store
                .list_unconsumed_resolved_gates(&task_a.id, &[])
                .await
                .is_empty()
        );

        // Multi-kind IN query returns only resolved, unconsumed gates for task_a matching kinds
        let unconsumed = store
            .list_unconsumed_resolved_gates(&task_a.id, &["workflow_approval", "input_request"])
            .await;
        assert_eq!(unconsumed.len(), 2);
        assert_eq!(unconsumed[0].0.id, g1.id);
        assert_eq!(unconsumed[0].1, ctx_1);
        assert_eq!(unconsumed[1].0.id, g2.id);
        assert_eq!(unconsumed[1].1, ctx_2);
        assert_eq!(unconsumed[1].0.prefill.as_deref(), Some("default-val"));
        assert_eq!(unconsumed[1].0.multiline, Some(true));

        // mark_gates_consumed with empty slice is a no-op
        store.mark_gates_consumed(&[]).await.unwrap();
        assert_eq!(
            store
                .list_unconsumed_resolved_gates(&task_a.id, &["workflow_approval", "input_request"])
                .await
                .len(),
            2
        );

        // Mark g1 consumed -> only g2 remains
        store
            .mark_gates_consumed(std::slice::from_ref(&g1.id))
            .await
            .unwrap();
        let remaining = store
            .list_unconsumed_resolved_gates(&task_a.id, &["workflow_approval", "input_request"])
            .await;
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].0.id, g2.id);

        // Re-marking g1 and marking g2 leaves none
        store
            .mark_gates_consumed(&[g1.id.clone(), g2.id.clone()])
            .await
            .unwrap();
        assert!(
            store
                .list_unconsumed_resolved_gates(&task_a.id, &["workflow_approval", "input_request"])
                .await
                .is_empty()
        );
    }

    #[tokio::test]
    async fn last_workflow_budget_gate_base_filters_by_kind_and_workflow_budget_flag() {
        let (dir, store) = test_store().await;
        let (task, _) = store
            .create_task(&test_launch_req("budget gate", dir.path()), "workflow")
            .await
            .unwrap();

        assert_eq!(store.last_workflow_budget_gate_base(&task.id).await, None);

        // Non-workflow budget gate is ignored
        store
            .create_gate(
                Some(task.id.clone()),
                "budget",
                "Task budget",
                "Limit reached",
                "medium",
                &json!({}),
                allow_deny_choices(),
                None,
                json!({ "workflowBudget": false, "budgetBase": 5.0 }),
                None,
            )
            .await
            .unwrap();
        assert_eq!(store.last_workflow_budget_gate_base(&task.id).await, None);

        // Non-budget gate with workflowBudget=true is ignored
        store
            .create_gate(
                Some(task.id.clone()),
                "workflow_approval",
                "Approval",
                "Check",
                "medium",
                &json!({}),
                allow_deny_choices(),
                None,
                json!({ "workflowBudget": true, "budgetBase": 99.0 }),
                None,
            )
            .await
            .unwrap();
        assert_eq!(store.last_workflow_budget_gate_base(&task.id).await, None);

        // First workflow budget gate
        store
            .create_gate(
                Some(task.id.clone()),
                "budget",
                "Workflow budget 1",
                "Limit 1",
                "medium",
                &json!({}),
                allow_deny_choices(),
                None,
                json!({ "workflowBudget": true, "budgetBase": 10.5 }),
                None,
            )
            .await
            .unwrap();
        assert_eq!(
            store.last_workflow_budget_gate_base(&task.id).await,
            Some(10.5)
        );

        // Newer workflow budget gate supersedes the earlier base
        store
            .create_gate(
                Some(task.id.clone()),
                "budget",
                "Workflow budget 2",
                "Limit 2",
                "medium",
                &json!({}),
                allow_deny_choices(),
                None,
                json!({ "workflowBudget": true, "budgetBase": 25.75 }),
                None,
            )
            .await
            .unwrap();
        assert_eq!(
            store.last_workflow_budget_gate_base(&task.id).await,
            Some(25.75)
        );
    }
}
