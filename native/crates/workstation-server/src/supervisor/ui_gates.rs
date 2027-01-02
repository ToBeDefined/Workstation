mod acp_handlers;
mod followup;
mod omp_handlers;

use super::{Clock, Supervisor, TaskRuntime};
use crate::AppState;
use crate::drivers::UiResponder;
use crate::types::*;
use omp_handlers::OmpDialogContext;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tokio::sync::broadcast;
use workstation_application::supervisor_policy;

impl Supervisor {
    pub(super) async fn emit_task_event(
        &self,
        state: &Arc<AppState>,
        task_id: &str,
        kind: &str,
        payload: Value,
    ) {
        state
            .store
            .record_task_event(task_id, None, kind, payload)
            .await;
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn handle_ui_request(
        &self,
        state: &Arc<AppState>,
        task_id: &str,
        responder: &UiResponder,
        rt: &Arc<TaskRuntime>,
        id: String,
        method: &str,
        params: Value,
    ) {
        let mut gate_rx = self.gate_tx.subscribe();
        let gate_rx = &mut gate_rx;

        if method == "acp_fs_write" {
            self.handle_acp_fs_write(state, task_id, responder, rt, gate_rx, &params)
                .await;
            return;
        }
        if method == "acp_permission" {
            self.handle_acp_permission(state, task_id, responder, rt, gate_rx, &params)
                .await;
            return;
        }

        // omp extension_ui_request (aligned with omp RPC v2 ExtensionUiRequest schema)
        // Fire-and-forget notifications in omp never register a pendingRequests entry: never reply or open a Gate for them.
        if self
            .try_handle_omp_notification(state, task_id, method, &params)
            .await
        {
            return;
        }

        // HTML form (would require WebView which is forbidden) and opt-in `ask` dialog: reply with schema-valid cancel immediately.
        if method == "form" || method == "ask" {
            self.emit_task_event(
                state,
                task_id,
                "ui_dialog_auto_cancelled",
                json!({
                    "method": method,
                    "title": params.get("title").and_then(Value::as_str).unwrap_or(""),
                    "reason": "dialog kind not renderable without WebView or requires opt-in"
                }),
            )
            .await;
            responder.reply_ui(&id, json!({ "cancelled": true }));
            return;
        }

        let approval_flag = params.get("approval").and_then(Value::as_bool);
        let options: Vec<String> = params
            .get("options")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let title = params
            .get("title")
            .and_then(Value::as_str)
            .or_else(|| params.get("message").and_then(Value::as_str))
            .unwrap_or("确认请求")
            .to_string();
        let summary = params
            .get("message")
            .and_then(Value::as_str)
            .or_else(|| params.get("description").and_then(Value::as_str))
            .unwrap_or("")
            .to_string();
        let command = params.get("command").and_then(Value::as_str).unwrap_or("");
        let timeout_ms = params
            .get("timeout")
            .and_then(Value::as_i64)
            .filter(|t| *t > 0)
            .map(|t| {
                (t as u64)
                    .saturating_sub(250)
                    .max(1_000)
                    .min(self.gate_timeout_ms)
            })
            .unwrap_or(self.gate_timeout_ms);
        let task = state.store.get_task(task_id).await.ok().flatten();
        let cwd = task
            .as_ref()
            .map(|t| t.effective_cwd.clone())
            .unwrap_or_default();
        let prof = task
            .as_ref()
            .map(|t| t.autonomy_profile.clone())
            .unwrap_or_else(|| "A2".into());

        let dlg = OmpDialogContext {
            id: &id,
            method,
            params: &params,
            title: &title,
            summary: &summary,
            command,
            options: &options,
            timeout_ms,
            task: task.as_ref(),
            cwd: &cwd,
            prof: &prof,
        };

        if supervisor_policy::classify_ui_dialog_is_permission(
            method,
            approval_flag,
            command,
            &options,
        ) {
            self.handle_omp_permission(state, task_id, responder, rt, gate_rx, &dlg)
                .await;
            return;
        }

        if method == "input" || method == "editor" {
            self.handle_omp_input_editor(state, task_id, responder, rt, gate_rx, &dlg)
                .await;
            return;
        }

        if method == "select"
            && !options.is_empty()
            && self
                .handle_omp_select(state, task_id, responder, rt, gate_rx, &dlg)
                .await
        {
            return;
        }

        // Fallback: never leave an unknown interactive dialog hanging forever without a protocol-valid reply.
        responder.reply_ui(&id, json!({ "cancelled": true }));
    }
}

pub(super) async fn wait_gate_choice(
    state: &Arc<AppState>,
    gate_id: &str,
    rx: &mut broadcast::Receiver<GateRecord>,
    rt: &Arc<TaskRuntime>,
    timeout_ms: u64,
    clock: &dyn Clock,
) -> Option<GateRecord> {
    if let Ok(Some(g)) = state.store.get_gate(gate_id).await
        && g.status != "open"
    {
        return Some(g);
    }
    let deadline_ms = clock.monotonic_ms().saturating_add(timeout_ms);
    loop {
        if clock.monotonic_ms() >= deadline_ms {
            return None;
        }
        tokio::select! {
            _ = clock.sleep(std::time::Duration::from_millis(500)) => {
                if rt.flags.cancel_requested.load(Ordering::SeqCst) { return None; }
                if let Ok(Some(g)) = state.store.get_gate(gate_id).await
                    && g.status != "open" { return Some(g); }
            }
            msg = rx.recv() => {
                match msg {
                    Ok(g) if g.id == gate_id => return Some(g),
                    Ok(_) => continue,
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        if let Ok(Some(g)) = state.store.get_gate(gate_id).await
                            && g.status != "open" { return Some(g); }
                    }
                    Err(_) => return None,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::DriverCmd;
    use crate::supervisor::clock::test_support::FakeClock;
    use crate::supervisor::test_support::{
        FakeAgentDriver, create_open_gate, create_test_task, create_test_task_with,
        make_supervisor_with_driver_and_clock, make_test_state_with, make_ui_responder,
        wait_for_open_gate,
    };
    use tokio::sync::mpsc;
    use workstation_domain::TaskStatus;

    fn noop_fake_driver() -> Arc<FakeAgentDriver> {
        Arc::new(FakeAgentDriver::new("omp-rpc", |_spec, _cmd_rx, _ev_tx| {}))
    }

    async fn resolve_and_notify(
        state: &Arc<AppState>,
        supervisor: &Arc<Supervisor>,
        gate_id: &str,
        choice: &str,
        note: Option<String>,
    ) -> GateRecord {
        let resolved = state
            .store
            .resolve_gate(&GateResolveRequest {
                gate_id: gate_id.to_string(),
                choice: choice.to_string(),
                note,
                expected_revision: None,
                action_digest: None,
                idempotency_key: None,
            })
            .await
            .unwrap();
        supervisor.notify_gate_resolved(resolved.clone());
        resolved
    }

    #[tokio::test]
    async fn wait_gate_choice_times_out_fast_with_fake_clock() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let clock = Arc::new(FakeClock::auto_advance(1_000));
        let supervisor =
            Arc::new(Supervisor::new(dir.path().to_path_buf(), None).with_clock(clock.clone()));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        let rt = supervisor.get_or_create_rt(&task.id).await;

        let (gate, _) = state
            .store
            .create_gate(
                Some(task.id.clone()),
                "permission",
                "Approve command?",
                "summary",
                "high",
                &json!({ "kind": "permission" }),
                vec![GateChoice {
                    id: "allow_once".into(),
                    label: "Allow".into(),
                    rule_prefixes: Vec::new(),
                }],
                Some("allow_once".into()),
                json!({}),
                None,
            )
            .await
            .unwrap();

        let mut rx = supervisor.gate_tx.subscribe();
        let res = wait_gate_choice(&state, &gate.id, &mut rx, &rt, 5_000, clock.as_ref()).await;
        assert!(res.is_none());
        assert_eq!(clock.recorded_sleeps().len(), 10);
    }

    #[tokio::test]
    async fn handle_ui_request_confirm_creates_gate_and_replies_on_resolution() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let clock = Arc::new(FakeClock::instant_sleep(1_000));
        let supervisor =
            Arc::new(Supervisor::new(dir.path().to_path_buf(), None).with_clock(clock));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        let rt = supervisor.get_or_create_rt(&task.id).await;

        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel();
        let responder = UiResponder { tx: cmd_tx };

        let sup_c = supervisor.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        let tid_c = task.id.clone();
        let ui_task = tokio::spawn(async move {
            sup_c
                .handle_ui_request(
                    &st_c,
                    &tid_c,
                    &responder,
                    &rt_c,
                    "ui_req_1".into(),
                    "confirm",
                    json!({
                        "approval": true,
                        "title": "Run dangerous command",
                        "command": "rm -rf /tmp/nonexistent_unit_test_target"
                    }),
                )
                .await;
        });

        // Wait briefly for the gate to be persisted in Store.
        let gate = loop {
            let gates = state
                .store
                .list_gates(Some("open".into()), Some(task.id.clone()), 10)
                .await
                .unwrap();
            if let Some(g) = gates.into_iter().next() {
                break g;
            }
            tokio::task::yield_now().await;
        };

        let resolved = state
            .store
            .resolve_gate(&GateResolveRequest {
                gate_id: gate.id.clone(),
                choice: "allow_once".into(),
                note: None,
                expected_revision: None,
                action_digest: None,
                idempotency_key: None,
            })
            .await
            .unwrap();
        supervisor.notify_gate_resolved(resolved);

        ui_task.await.unwrap();

        match cmd_rx.try_recv().unwrap() {
            DriverCmd::ReplyUi { id, payload } => {
                assert_eq!(id, "ui_req_1");
                assert_eq!(
                    payload.get("confirmed").and_then(Value::as_bool),
                    Some(true)
                );
            }
            other => panic!("expected ReplyUi, got {:?}", std::mem::discriminant(&other)),
        }
    }

    #[tokio::test]
    async fn handle_ui_request_cancel_closes_matching_open_gate() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let supervisor = Arc::new(Supervisor::new(dir.path().to_path_buf(), None));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        let rt = supervisor.get_or_create_rt(&task.id).await;

        let (gate, _) = state
            .store
            .create_gate(
                Some(task.id.clone()),
                "permission",
                "Pending dialog",
                "summary",
                "medium",
                &json!({ "kind": "permission" }),
                vec![GateChoice {
                    id: "allow_once".into(),
                    label: "Allow".into(),
                    rule_prefixes: Vec::new(),
                }],
                None,
                json!({ "uiRequestId": "req-cancel-99" }),
                None,
            )
            .await
            .unwrap();

        let (cmd_tx, _cmd_rx) = mpsc::unbounded_channel();
        let responder = UiResponder { tx: cmd_tx };

        supervisor
            .handle_ui_request(
                &state,
                &task.id,
                &responder,
                &rt,
                "cancel_1".into(),
                "cancel",
                json!({ "targetId": "req-cancel-99" }),
            )
            .await;

        let updated = state.store.get_gate(&gate.id).await.unwrap().unwrap();
        assert_eq!(updated.status, "cancelled");
    }

    #[tokio::test]
    async fn handle_ui_request_acp_fs_write_auto_protected_and_outside() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();
        let outside_dir = tempfile::tempdir().unwrap();

        let supervisor = Arc::new(Supervisor::new(dir.path().to_path_buf(), None));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        state
            .store
            .patch_task(&task.id, json!({ "protectedPaths": ["verify.sh"] }))
            .await
            .unwrap();
        let rt = supervisor.get_or_create_rt(&task.id).await;

        // 1. Auto-write normal file inside workspace.
        let (responder, mut cmd_rx) = make_ui_responder();
        supervisor
            .handle_ui_request(
                &state,
                &task.id,
                &responder,
                &rt,
                "acp_w_1".into(),
                "acp_fs_write",
                json!({ "rawId": 11, "path": "hello.txt", "content": "hello world" }),
            )
            .await;
        match cmd_rx.try_recv().unwrap() {
            DriverCmd::ReplyAcp { id, result } => {
                assert_eq!(id, json!(11));
                assert_eq!(result, json!({}));
            }
            other => panic!(
                "expected ReplyAcp, got {:?}",
                std::mem::discriminant(&other)
            ),
        }
        assert_eq!(
            std::fs::read_to_string(ws_dir.join("hello.txt")).unwrap(),
            "hello world"
        );

        // 2. Protected path: gate opened -> allow_once writes file.
        let (responder, mut cmd_rx) = make_ui_responder();
        let sup_c = supervisor.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        let tid_c = task.id.clone();
        let h = tokio::spawn(async move {
            sup_c
                .handle_ui_request(
                    &st_c,
                    &tid_c,
                    &responder,
                    &rt_c,
                    "acp_w_2".into(),
                    "acp_fs_write",
                    json!({ "rawId": 12, "path": "verify.sh", "content": "#!/bin/sh\nexit 0\n" }),
                )
                .await;
        });
        let gate = wait_for_open_gate(&state, &task.id).await;
        assert_eq!(gate.kind, "permission");
        resolve_and_notify(&state, &supervisor, &gate.id, "allow_once", None).await;
        h.await.unwrap();
        match cmd_rx.try_recv().unwrap() {
            DriverCmd::ReplyAcp { id, result } => {
                assert_eq!(id, json!(12));
                assert_eq!(result, json!({}));
            }
            other => panic!(
                "expected ReplyAcp, got {:?}",
                std::mem::discriminant(&other)
            ),
        }
        assert_eq!(
            std::fs::read_to_string(ws_dir.join("verify.sh")).unwrap(),
            "#!/bin/sh\nexit 0\n"
        );

        // 3. Protected path denied -> ReplyAcpError(-32001) and file unchanged.
        let (responder, mut cmd_rx) = make_ui_responder();
        let sup_c = supervisor.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        let tid_c = task.id.clone();
        let h = tokio::spawn(async move {
            sup_c
                .handle_ui_request(
                    &st_c,
                    &tid_c,
                    &responder,
                    &rt_c,
                    "acp_w_3".into(),
                    "acp_fs_write",
                    json!({ "rawId": 13, "path": "verify.sh", "content": "overwritten" }),
                )
                .await;
        });
        let gate = wait_for_open_gate(&state, &task.id).await;
        resolve_and_notify(&state, &supervisor, &gate.id, "reject_once", None).await;
        h.await.unwrap();
        match cmd_rx.try_recv().unwrap() {
            DriverCmd::ReplyAcpError { id, code, .. } => {
                assert_eq!(id, json!(13));
                assert_eq!(code, -32001);
            }
            other => panic!(
                "expected ReplyAcpError, got {:?}",
                std::mem::discriminant(&other)
            ),
        }
        assert_eq!(
            std::fs::read_to_string(ws_dir.join("verify.sh")).unwrap(),
            "#!/bin/sh\nexit 0\n"
        );

        // 4. Outside-workspace path -> gate opened, deny returns -32001.
        let outside_file = outside_dir.path().join("escape.txt");
        let outside_str = outside_file.to_string_lossy().into_owned();
        let (responder, mut cmd_rx) = make_ui_responder();
        let sup_c = supervisor.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        let tid_c = task.id.clone();
        let h = tokio::spawn(async move {
            sup_c
                .handle_ui_request(
                    &st_c,
                    &tid_c,
                    &responder,
                    &rt_c,
                    "acp_w_4".into(),
                    "acp_fs_write",
                    json!({ "rawId": 14, "path": outside_str, "content": "nope" }),
                )
                .await;
        });
        let gate = wait_for_open_gate(&state, &task.id).await;
        assert!(gate.title.contains("工作区外"));
        resolve_and_notify(&state, &supervisor, &gate.id, "reject_once", None).await;
        h.await.unwrap();
        match cmd_rx.try_recv().unwrap() {
            DriverCmd::ReplyAcpError { id, code, .. } => {
                assert_eq!(id, json!(14));
                assert_eq!(code, -32001);
            }
            other => panic!(
                "expected ReplyAcpError, got {:?}",
                std::mem::discriminant(&other)
            ),
        }
        assert!(!outside_file.exists());
    }

    #[tokio::test]
    async fn handle_ui_request_acp_permission_auto_allow_workspace_and_session() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let supervisor = Arc::new(Supervisor::new(dir.path().to_path_buf(), None));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        let rt = supervisor.get_or_create_rt(&task.id).await;

        let acp_options = json!([
            { "optionId": "opt_allow_once", "kind": "allow_once", "name": "Allow once" },
            { "optionId": "opt_allow_always", "kind": "allow_always", "name": "Allow always" },
            { "optionId": "opt_reject", "kind": "reject_once", "name": "Reject" }
        ]);

        // 1. Safe read-only command auto-allows without gate in A2.
        let (responder, mut cmd_rx) = make_ui_responder();
        supervisor
            .handle_ui_request(
                &state,
                &task.id,
                &responder,
                &rt,
                "acp_p_1".into(),
                "acp_permission",
                json!({
                    "rawId": 21,
                    "acp": {
                        "toolCall": {
                            "toolCallId": "tc1",
                            "title": "List directory",
                            "rawInput": { "command": "ls -la" }
                        },
                        "options": acp_options
                    }
                }),
            )
            .await;
        match cmd_rx.try_recv().unwrap() {
            DriverCmd::ReplyAcp { id, result } => {
                assert_eq!(id, json!(21));
                assert_eq!(
                    result["outcome"]["optionId"].as_str(),
                    Some("opt_allow_once")
                );
            }
            other => panic!(
                "expected ReplyAcp, got {:?}",
                std::mem::discriminant(&other)
            ),
        }

        // Use an A1 task so regular commands require approval gates.
        let task = create_test_task_with(
            &state,
            json!({
                "mode": "task",
                "cwd": ws_dir.to_string_lossy(),
                "driverKind": "omp-rpc",
                "autonomyProfile": "A1",
            }),
        )
        .await;
        let rt = supervisor.get_or_create_rt(&task.id).await;

        // 2. Medium-risk command resolved with allow_workspace persists policy rule + signature.
        let (responder, mut cmd_rx) = make_ui_responder();
        let sup_c = supervisor.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        let tid_c = task.id.clone();
        let opts_c = acp_options.clone();
        let h = tokio::spawn(async move {
            sup_c
                .handle_ui_request(
                    &st_c,
                    &tid_c,
                    &responder,
                    &rt_c,
                    "acp_p_2".into(),
                    "acp_permission",
                    json!({
                        "rawId": 22,
                        "acp": {
                            "toolCall": {
                                "toolCallId": "tc2",
                                "title": "Build crate",
                                "rawInput": { "command": "cargo build --release" }
                            },
                            "options": opts_c
                        }
                    }),
                )
                .await;
        });
        let gate = wait_for_open_gate(&state, &task.id).await;
        assert!(gate.choices.iter().any(|c| c.id == "allow_workspace"));
        resolve_and_notify(&state, &supervisor, &gate.id, "allow_workspace", None).await;
        h.await.unwrap();
        match cmd_rx.try_recv().unwrap() {
            DriverCmd::ReplyAcp { id, result } => {
                assert_eq!(id, json!(22));
                assert_eq!(result["outcome"]["outcome"].as_str(), Some("selected"));
            }
            other => panic!(
                "expected ReplyAcp, got {:?}",
                std::mem::discriminant(&other)
            ),
        }
        let rules = state
            .store
            .list_active_policy_rules_for_workspace(&ws_dir.to_string_lossy())
            .await;
        assert!(rules.iter().any(|r| r.program == "cargo"));
        assert!(!rt.allowed_signatures.lock().is_empty());

        // 3. Session allow caches signature so a repeat request auto-allows without gate.
        let (responder, mut cmd_rx) = make_ui_responder();
        let sup_c = supervisor.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        let tid_c = task.id.clone();
        let opts_c = acp_options.clone();
        let h = tokio::spawn(async move {
            sup_c
                .handle_ui_request(
                    &st_c,
                    &tid_c,
                    &responder,
                    &rt_c,
                    "acp_p_3".into(),
                    "acp_permission",
                    json!({
                        "rawId": 23,
                        "acp": {
                            "toolCall": {
                                "toolCallId": "tc3",
                                "title": "Run npm test",
                                "rawInput": { "command": "npm test" }
                            },
                            "options": opts_c
                        }
                    }),
                )
                .await;
        });
        let gate = wait_for_open_gate(&state, &task.id).await;
        let session_choice = gate
            .choices
            .iter()
            .find(|c| c.id.contains("session") || c.id.contains("always"))
            .map(|c| c.id.clone())
            .expect("expected session/always choice");
        resolve_and_notify(&state, &supervisor, &gate.id, &session_choice, None).await;
        h.await.unwrap();
        let _ = cmd_rx.try_recv().unwrap();

        // Repeat identical command should auto-allow immediately without creating a gate.
        let (responder, mut cmd_rx) = make_ui_responder();
        supervisor
            .handle_ui_request(
                &state,
                &task.id,
                &responder,
                &rt,
                "acp_p_4".into(),
                "acp_permission",
                json!({
                    "rawId": 24,
                    "acp": {
                        "toolCall": {
                            "toolCallId": "tc4",
                            "title": "Run npm test",
                            "rawInput": { "command": "npm test" }
                        },
                        "options": acp_options
                    }
                }),
            )
            .await;
        match cmd_rx.try_recv().unwrap() {
            DriverCmd::ReplyAcp { id, result } => {
                assert_eq!(id, json!(24));
                assert_eq!(result["outcome"]["outcome"].as_str(), Some("selected"));
            }
            other => panic!(
                "expected ReplyAcp, got {:?}",
                std::mem::discriminant(&other)
            ),
        }
    }

    #[tokio::test]
    async fn handle_ui_request_omp_notifications_auto_cancelled_and_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let supervisor = Arc::new(Supervisor::new(dir.path().to_path_buf(), None));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        let rt = supervisor.get_or_create_rt(&task.id).await;
        let (responder, mut cmd_rx) = make_ui_responder();

        // Notifications do not send replies.
        for (method, params) in [
            ("notify", json!({ "message": "hi", "notifyType": "info" })),
            (
                "setStatus",
                json!({ "statusKey": "k", "statusText": "running" }),
            ),
            (
                "setWidget",
                json!({ "widgetKey": "w", "widgetLines": ["a"], "widgetPlacement": "top" }),
            ),
            ("set_editor_text", json!({ "text": "draft" })),
            ("setTitle", json!({ "title": "Renamed Unit Task" })),
            (
                "open_url",
                json!({ "url": "https://example.com", "instructions": "open it" }),
            ),
        ] {
            supervisor
                .handle_ui_request(
                    &state,
                    &task.id,
                    &responder,
                    &rt,
                    format!("n_{}", method),
                    method,
                    params,
                )
                .await;
        }
        assert!(cmd_rx.try_recv().is_err());

        let updated = state.store.get_task(&task.id).await.unwrap().unwrap();
        assert_eq!(updated.title, "Renamed Unit Task");
        let events = state.store.recent_events(&task.id, 20).await;
        assert!(events.iter().any(|e| e.kind == "agent_open_url"));

        // Auto-cancelled dialogs (form, ask) and unknown method fallback.
        for (id, method) in [
            ("ac_1", "form"),
            ("ac_2", "ask"),
            ("unk_1", "totally_unknown_ui_method"),
        ] {
            supervisor
                .handle_ui_request(
                    &state,
                    &task.id,
                    &responder,
                    &rt,
                    id.into(),
                    method,
                    json!({ "title": "Dialog" }),
                )
                .await;
            match cmd_rx.try_recv().unwrap() {
                DriverCmd::ReplyUi { id: rid, payload } => {
                    assert_eq!(rid, id);
                    assert_eq!(payload["cancelled"], json!(true));
                }
                other => panic!("expected ReplyUi, got {:?}", std::mem::discriminant(&other)),
            }
        }
        let events = state.store.recent_events(&task.id, 30).await;
        assert_eq!(
            events
                .iter()
                .filter(|e| e.kind == "ui_dialog_auto_cancelled")
                .count(),
            2
        );
    }

    #[tokio::test]
    async fn handle_ui_request_omp_permission_allow_workspace_reject_and_timeout() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let supervisor = Arc::new(Supervisor::new(dir.path().to_path_buf(), None));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        let rt = supervisor.get_or_create_rt(&task.id).await;

        // 1. Safe command auto-allows in A2.
        let (responder, mut cmd_rx) = make_ui_responder();
        supervisor
            .handle_ui_request(
                &state,
                &task.id,
                &responder,
                &rt,
                "omp_p_1".into(),
                "confirm",
                json!({ "approval": true, "title": "List", "command": "ls" }),
            )
            .await;
        match cmd_rx.try_recv().unwrap() {
            DriverCmd::ReplyUi { id, payload } => {
                assert_eq!(id, "omp_p_1");
                assert_eq!(payload["confirmed"], json!(true));
            }
            other => panic!("expected ReplyUi, got {:?}", std::mem::discriminant(&other)),
        }

        // Use an A1 task so regular commands require approval gates.
        let task = create_test_task_with(
            &state,
            json!({
                "mode": "task",
                "cwd": ws_dir.to_string_lossy(),
                "driverKind": "omp-rpc",
                "autonomyProfile": "A1",
            }),
        )
        .await;
        let rt = supervisor.get_or_create_rt(&task.id).await;

        // 2. Medium-risk command resolved with allow_workspace persists rule + allows.
        let (responder, mut cmd_rx) = make_ui_responder();
        let sup_c = supervisor.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        let tid_c = task.id.clone();
        let h = tokio::spawn(async move {
            sup_c
                .handle_ui_request(
                    &st_c,
                    &tid_c,
                    &responder,
                    &rt_c,
                    "omp_p_2".into(),
                    "confirm",
                    json!({ "approval": true, "title": "Run cargo test", "command": "cargo test" }),
                )
                .await;
        });
        let gate = wait_for_open_gate(&state, &task.id).await;
        resolve_and_notify(&state, &supervisor, &gate.id, "allow_workspace", None).await;
        h.await.unwrap();
        match cmd_rx.try_recv().unwrap() {
            DriverCmd::ReplyUi { id, payload } => {
                assert_eq!(id, "omp_p_2");
                assert_eq!(payload["confirmed"], json!(true));
            }
            other => panic!("expected ReplyUi, got {:?}", std::mem::discriminant(&other)),
        }
        let rules = state
            .store
            .list_active_policy_rules_for_workspace(&ws_dir.to_string_lossy())
            .await;
        assert!(rules.iter().any(|r| r.program == "cargo"));

        // 3. Reject once replies confirmed: false.
        let (responder, mut cmd_rx) = make_ui_responder();
        let sup_c = supervisor.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        let tid_c = task.id.clone();
        let h = tokio::spawn(async move {
            sup_c
                .handle_ui_request(
                    &st_c,
                    &tid_c,
                    &responder,
                    &rt_c,
                    "omp_p_3".into(),
                    "confirm",
                    json!({ "approval": true, "title": "Run npm run build", "command": "npm run build" }),
                )
                .await;
        });
        let gate = wait_for_open_gate(&state, &task.id).await;
        resolve_and_notify(&state, &supervisor, &gate.id, "reject_once", None).await;
        h.await.unwrap();
        match cmd_rx.try_recv().unwrap() {
            DriverCmd::ReplyUi { id, payload } => {
                assert_eq!(id, "omp_p_3");
                assert_eq!(payload["confirmed"], json!(false));
            }
            other => panic!("expected ReplyUi, got {:?}", std::mem::discriminant(&other)),
        }

        // 4. Timeout with auto-advancing FakeClock cancels gate and replies timedOut.
        let dir2 = tempfile::tempdir().unwrap();
        let ws_dir2 = dir2.path().join("ws");
        std::fs::create_dir_all(&ws_dir2).unwrap();
        let clock2 = Arc::new(FakeClock::auto_advance(1_000));
        let sup2 = Arc::new(Supervisor::new(dir2.path().to_path_buf(), None).with_clock(clock2));
        let state2 = make_test_state_with(dir2.path(), sup2.clone()).await;
        let task2 = create_test_task_with(
            &state2,
            json!({
                "mode": "task",
                "cwd": ws_dir2.to_string_lossy(),
                "driverKind": "omp-rpc",
                "autonomyProfile": "A1",
            }),
        )
        .await;
        let rt2 = sup2.get_or_create_rt(&task2.id).await;
        let (responder, mut cmd_rx) = make_ui_responder();
        sup2.handle_ui_request(
            &state2,
            &task2.id,
            &responder,
            &rt2,
            "omp_p_timeout".into(),
            "confirm",
            json!({ "approval": true, "title": "Timeout cmd", "command": "npm run build", "timeout": 1000 }),
        )
        .await;
        match cmd_rx.try_recv().unwrap() {
            DriverCmd::ReplyUi { id, payload } => {
                assert_eq!(id, "omp_p_timeout");
                assert_eq!(payload["cancelled"], json!(true));
                assert_eq!(payload["timedOut"], json!(true));
            }
            other => panic!("expected ReplyUi, got {:?}", std::mem::discriminant(&other)),
        }
        let gates = state2
            .store
            .list_gates(None, Some(task2.id.clone()), 10)
            .await
            .unwrap();
        assert_eq!(gates[0].status, "cancelled");
    }

    #[tokio::test]
    async fn handle_ui_request_input_and_editor_prefill_secret_cancel_and_timeout() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let supervisor = Arc::new(Supervisor::new(dir.path().to_path_buf(), None));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        let rt = supervisor.get_or_create_rt(&task.id).await;

        // 1. Non-secret input falls back to prefill when submitted with empty note.
        let (responder, mut cmd_rx) = make_ui_responder();
        let sup_c = supervisor.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        let tid_c = task.id.clone();
        let h = tokio::spawn(async move {
            sup_c
                .handle_ui_request(
                    &st_c,
                    &tid_c,
                    &responder,
                    &rt_c,
                    "inp_1".into(),
                    "input",
                    json!({ "title": "Branch name", "prefill": "feat/default" }),
                )
                .await;
        });
        let gate = wait_for_open_gate(&state, &task.id).await;
        assert!(gate.summary.contains("feat/default"));
        resolve_and_notify(&state, &supervisor, &gate.id, "submit", None).await;
        h.await.unwrap();
        match cmd_rx.try_recv().unwrap() {
            DriverCmd::ReplyUi { id, payload } => {
                assert_eq!(id, "inp_1");
                assert_eq!(payload["value"], json!("feat/default"));
            }
            other => panic!("expected ReplyUi, got {:?}", std::mem::discriminant(&other)),
        }

        // 2. Secret input strips prefill from summary/context and delivers ephemeral secret.
        let (responder, mut cmd_rx) = make_ui_responder();
        let sup_c = supervisor.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        let tid_c = task.id.clone();
        let h = tokio::spawn(async move {
            sup_c
                .handle_ui_request(
                    &st_c,
                    &tid_c,
                    &responder,
                    &rt_c,
                    "inp_2".into(),
                    "input",
                    json!({ "title": "API Token", "secret": true, "prefill": "do-not-echo" }),
                )
                .await;
        });
        let gate = wait_for_open_gate(&state, &task.id).await;
        assert!(!gate.summary.contains("do-not-echo"));
        let gctx = state.store.get_gate_context(&gate.id).await;
        assert!(gctx.is_secret);
        assert!(!gctx.has_prefill);
        supervisor.store_ephemeral_secret_input(&gate.id, "super-secret-value".into());
        resolve_and_notify(&state, &supervisor, &gate.id, "submit", None).await;
        h.await.unwrap();
        match cmd_rx.try_recv().unwrap() {
            DriverCmd::ReplyUi { id, payload } => {
                assert_eq!(id, "inp_2");
                assert_eq!(payload["value"], json!("super-secret-value"));
            }
            other => panic!("expected ReplyUi, got {:?}", std::mem::discriminant(&other)),
        }
        assert!(supervisor.take_ephemeral_secret_input(&gate.id).is_none());

        // 3. Secret editor cancel clears ephemeral secret and replies cancelled.
        let (responder, mut cmd_rx) = make_ui_responder();
        let sup_c = supervisor.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        let tid_c = task.id.clone();
        let h = tokio::spawn(async move {
            sup_c
                .handle_ui_request(
                    &st_c,
                    &tid_c,
                    &responder,
                    &rt_c,
                    "inp_3".into(),
                    "editor",
                    json!({ "title": "Private Key", "isSecret": true }),
                )
                .await;
        });
        let gate = wait_for_open_gate(&state, &task.id).await;
        supervisor.store_ephemeral_secret_input(&gate.id, "discard-me".into());
        resolve_and_notify(&state, &supervisor, &gate.id, "cancel", None).await;
        h.await.unwrap();
        match cmd_rx.try_recv().unwrap() {
            DriverCmd::ReplyUi { id, payload } => {
                assert_eq!(id, "inp_3");
                assert_eq!(payload["cancelled"], json!(true));
            }
            other => panic!("expected ReplyUi, got {:?}", std::mem::discriminant(&other)),
        }
        assert!(supervisor.take_ephemeral_secret_input(&gate.id).is_none());

        // 4. Timeout clears ephemeral secret and replies timedOut.
        let dir2 = tempfile::tempdir().unwrap();
        let ws_dir2 = dir2.path().join("ws");
        std::fs::create_dir_all(&ws_dir2).unwrap();
        let clock2 = Arc::new(FakeClock::auto_advance(1_000));
        let sup2 = Arc::new(Supervisor::new(dir2.path().to_path_buf(), None).with_clock(clock2));
        let state2 = make_test_state_with(dir2.path(), sup2.clone()).await;
        let task2 = create_test_task(&state2, "task", &ws_dir2, "omp-rpc").await;
        let rt2 = sup2.get_or_create_rt(&task2.id).await;
        let (responder, mut cmd_rx) = make_ui_responder();
        sup2.handle_ui_request(
            &state2,
            &task2.id,
            &responder,
            &rt2,
            "inp_timeout".into(),
            "input",
            json!({ "title": "Secret", "secret": true, "timeout": 1000 }),
        )
        .await;
        match cmd_rx.try_recv().unwrap() {
            DriverCmd::ReplyUi { id, payload } => {
                assert_eq!(id, "inp_timeout");
                assert_eq!(payload["cancelled"], json!(true));
                assert_eq!(payload["timedOut"], json!(true));
            }
            other => panic!("expected ReplyUi, got {:?}", std::mem::discriminant(&other)),
        }
    }

    #[tokio::test]
    async fn handle_ui_request_select_valid_oversized_and_timeout() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let supervisor = Arc::new(Supervisor::new(dir.path().to_path_buf(), None));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        let rt = supervisor.get_or_create_rt(&task.id).await;

        // 1. All options > 200 chars -> auto-cancels without gate.
        let (responder, mut cmd_rx) = make_ui_responder();
        let long_opt = "x".repeat(205);
        supervisor
            .handle_ui_request(
                &state,
                &task.id,
                &responder,
                &rt,
                "sel_1".into(),
                "select",
                json!({ "title": "Pick one", "options": [long_opt] }),
            )
            .await;
        match cmd_rx.try_recv().unwrap() {
            DriverCmd::ReplyUi { id, payload } => {
                assert_eq!(id, "sel_1");
                assert_eq!(payload["cancelled"], json!(true));
            }
            other => panic!("expected ReplyUi, got {:?}", std::mem::discriminant(&other)),
        }

        // 2. Valid select opens gate with initialIndex recommended and returns chosen value.
        let (responder, mut cmd_rx) = make_ui_responder();
        let sup_c = supervisor.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        let tid_c = task.id.clone();
        let h = tokio::spawn(async move {
            sup_c
                .handle_ui_request(
                    &st_c,
                    &tid_c,
                    &responder,
                    &rt_c,
                    "sel_2".into(),
                    "select",
                    json!({
                        "title": "Choose target",
                        "options": ["opt-a", "opt-b"],
                        "initialIndex": 1
                    }),
                )
                .await;
        });
        let gate = wait_for_open_gate(&state, &task.id).await;
        assert_eq!(gate.kind, "select_request");
        assert_eq!(gate.recommended.as_deref(), Some("opt-b"));
        resolve_and_notify(&state, &supervisor, &gate.id, "opt-b", None).await;
        h.await.unwrap();
        match cmd_rx.try_recv().unwrap() {
            DriverCmd::ReplyUi { id, payload } => {
                assert_eq!(id, "sel_2");
                assert_eq!(payload["value"], json!("opt-b"));
            }
            other => panic!("expected ReplyUi, got {:?}", std::mem::discriminant(&other)),
        }

        // 3. Timeout cancels gate and replies timedOut.
        let dir2 = tempfile::tempdir().unwrap();
        let ws_dir2 = dir2.path().join("ws");
        std::fs::create_dir_all(&ws_dir2).unwrap();
        let clock2 = Arc::new(FakeClock::auto_advance(1_000));
        let sup2 = Arc::new(Supervisor::new(dir2.path().to_path_buf(), None).with_clock(clock2));
        let state2 = make_test_state_with(dir2.path(), sup2.clone()).await;
        let task2 = create_test_task(&state2, "task", &ws_dir2, "omp-rpc").await;
        let rt2 = sup2.get_or_create_rt(&task2.id).await;
        let (responder, mut cmd_rx) = make_ui_responder();
        sup2.handle_ui_request(
            &state2,
            &task2.id,
            &responder,
            &rt2,
            "sel_timeout".into(),
            "select",
            json!({ "title": "Choose", "options": ["a", "b"], "timeout": 1000 }),
        )
        .await;
        match cmd_rx.try_recv().unwrap() {
            DriverCmd::ReplyUi { id, payload } => {
                assert_eq!(id, "sel_timeout");
                assert_eq!(payload["cancelled"], json!(true));
                assert_eq!(payload["timedOut"], json!(true));
            }
            other => panic!("expected ReplyUi, got {:?}", std::mem::discriminant(&other)),
        }
    }

    #[tokio::test]
    async fn handle_gate_resolved_followup_stagnation_and_budget() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let clock = Arc::new(FakeClock::instant_sleep(1_000));
        let supervisor =
            make_supervisor_with_driver_and_clock(dir.path(), noop_fake_driver(), clock);
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;

        // 1. stagnation -> retry_new_direction
        let t1 = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        state
            .store
            .transition_task_status_with_patch(
                &t1.id,
                TaskStatus::WaitingGate,
                json!({ "attempt": 3, "repeatFailCount": 2 }),
                None,
            )
            .await
            .unwrap();
        // Prevent background loop spawn from racing with assertions.
        supervisor
            .get_or_create_rt(&t1.id)
            .await
            .loop_lifecycle
            .lock()
            .running = true;
        let g1 = create_open_gate(
            &state,
            Some(&t1.id),
            "stagnation",
            "high",
            vec![
                GateChoice {
                    id: "retry_new_direction".into(),
                    label: "Retry".into(),
                    rule_prefixes: Vec::new(),
                },
                GateChoice {
                    id: "abort".into(),
                    label: "Abort".into(),
                    rule_prefixes: Vec::new(),
                },
            ],
            json!({}),
        )
        .await;
        let g1_res =
            resolve_and_notify(&state, &supervisor, &g1.id, "retry_new_direction", None).await;
        supervisor
            .handle_gate_resolved_followup(&state, &g1_res)
            .await;
        let t1_after = state.store.get_task(&t1.id).await.unwrap().unwrap();
        assert_eq!(t1_after.status, "ready");
        assert_eq!(t1_after.repeat_fail_count, 0);
        assert!(t1_after.max_attempts > 3);

        // 2. stagnation -> abort
        let t2 = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        let g2 = create_open_gate(
            &state,
            Some(&t2.id),
            "stagnation",
            "high",
            vec![GateChoice {
                id: "abort".into(),
                label: "Abort".into(),
                rule_prefixes: Vec::new(),
            }],
            json!({}),
        )
        .await;
        let g2_res = resolve_and_notify(&state, &supervisor, &g2.id, "abort", None).await;
        supervisor
            .handle_gate_resolved_followup(&state, &g2_res)
            .await;
        assert_eq!(
            state.store.get_task(&t2.id).await.unwrap().unwrap().status,
            "cancelled"
        );

        // 3. budget (normal) -> continue_more & abort
        let t3 = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        state
            .store
            .transition_task_status_with_patch(
                &t3.id,
                TaskStatus::WaitingGate,
                json!({ "attempt": 4 }),
                None,
            )
            .await
            .unwrap();
        supervisor
            .get_or_create_rt(&t3.id)
            .await
            .loop_lifecycle
            .lock()
            .running = true;
        let g3 = create_open_gate(
            &state,
            Some(&t3.id),
            "budget",
            "high",
            vec![GateChoice {
                id: "continue_more".into(),
                label: "Continue".into(),
                rule_prefixes: Vec::new(),
            }],
            json!({}),
        )
        .await;
        let g3_res = resolve_and_notify(&state, &supervisor, &g3.id, "continue_more", None).await;
        supervisor
            .handle_gate_resolved_followup(&state, &g3_res)
            .await;
        let t3_after = state.store.get_task(&t3.id).await.unwrap().unwrap();
        assert_eq!(t3_after.status, "ready");
        assert!(t3_after.max_attempts > 4);

        let t4 = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        let g4 = create_open_gate(
            &state,
            Some(&t4.id),
            "budget",
            "high",
            vec![GateChoice {
                id: "abort".into(),
                label: "Abort".into(),
                rule_prefixes: Vec::new(),
            }],
            json!({}),
        )
        .await;
        let g4_res = resolve_and_notify(&state, &supervisor, &g4.id, "abort", None).await;
        supervisor
            .handle_gate_resolved_followup(&state, &g4_res)
            .await;
        assert_eq!(
            state.store.get_task(&t4.id).await.unwrap().unwrap().status,
            "cancelled"
        );

        // 4. budget (workflowBudget: true) -> continue_more & abort
        let t5 = create_test_task(&state, "workflow", &ws_dir, "omp-rpc").await;
        state
            .store
            .transition_task_status(&t5.id, TaskStatus::WaitingGate, None)
            .await
            .unwrap();
        // Keep loop_running=false to exercise the !loop_running patch path, while loop_lifecycle.running=true prevents spawn.
        supervisor
            .get_or_create_rt(&t5.id)
            .await
            .loop_lifecycle
            .lock()
            .running = true;
        let g5 = create_open_gate(
            &state,
            Some(&t5.id),
            "budget",
            "high",
            vec![GateChoice {
                id: "continue_more".into(),
                label: "Continue".into(),
                rule_prefixes: Vec::new(),
            }],
            json!({ "workflowBudget": true }),
        )
        .await;
        let g5_res = resolve_and_notify(&state, &supervisor, &g5.id, "continue_more", None).await;
        supervisor
            .handle_gate_resolved_followup(&state, &g5_res)
            .await;
        assert_eq!(
            state.store.get_task(&t5.id).await.unwrap().unwrap().status,
            "ready"
        );

        let t6 = create_test_task(&state, "workflow", &ws_dir, "omp-rpc").await;
        let g6 = create_open_gate(
            &state,
            Some(&t6.id),
            "budget",
            "high",
            vec![GateChoice {
                id: "abort".into(),
                label: "Abort".into(),
                rule_prefixes: Vec::new(),
            }],
            json!({ "workflowBudget": true }),
        )
        .await;
        let g6_res = resolve_and_notify(&state, &supervisor, &g6.id, "abort", None).await;
        supervisor
            .handle_gate_resolved_followup(&state, &g6_res)
            .await;
        assert_eq!(
            state.store.get_task(&t6.id).await.unwrap().unwrap().status,
            "cancelled"
        );
    }

    #[tokio::test]
    async fn handle_gate_resolved_followup_verify_required_and_interrupted() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let clock = Arc::new(FakeClock::instant_sleep(1_000));
        let supervisor =
            make_supervisor_with_driver_and_clock(dir.path(), noop_fake_driver(), clock);
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;

        // 1. verify_required -> accept_unverified
        let t1 = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        state
            .store
            .transition_task_status(&t1.id, TaskStatus::WaitingGate, None)
            .await
            .unwrap();
        let g1 = create_open_gate(
            &state,
            Some(&t1.id),
            "verify_required",
            "high",
            vec![GateChoice {
                id: "accept_unverified".into(),
                label: "Accept".into(),
                rule_prefixes: Vec::new(),
            }],
            json!({}),
        )
        .await;
        let g1_res =
            resolve_and_notify(&state, &supervisor, &g1.id, "accept_unverified", None).await;
        supervisor
            .handle_gate_resolved_followup(&state, &g1_res)
            .await;
        assert_eq!(
            state.store.get_task(&t1.id).await.unwrap().unwrap().status,
            "done"
        );
        let evs = state.store.recent_events(&t1.id, 10).await;
        assert!(
            evs.iter()
                .any(|e| e.kind == workstation_protocol::event::TASK_DONE_KIND)
        );

        // 2. verify_required -> provide_and_retry with empty note re-opens verify_required gate
        let t2 = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        state
            .store
            .transition_task_status(&t2.id, TaskStatus::WaitingGate, None)
            .await
            .unwrap();
        let g2 = create_open_gate(
            &state,
            Some(&t2.id),
            "verify_required",
            "high",
            vec![GateChoice {
                id: "provide_and_retry".into(),
                label: "Provide".into(),
                rule_prefixes: Vec::new(),
            }],
            json!({}),
        )
        .await;
        let g2_res = resolve_and_notify(
            &state,
            &supervisor,
            &g2.id,
            "provide_and_retry",
            Some("   ".into()),
        )
        .await;
        supervisor
            .handle_gate_resolved_followup(&state, &g2_res)
            .await;
        assert_eq!(
            state.store.get_task(&t2.id).await.unwrap().unwrap().status,
            "waiting_gate"
        );
        let open_gates = state
            .store
            .list_gates(Some("open".into()), Some(t2.id.clone()), 10)
            .await
            .unwrap();
        assert_eq!(open_gates.len(), 1);
        assert_eq!(open_gates[0].kind, "verify_required");

        // 3. verify_required -> provide_and_retry with commands updates verify_commands & status=ready
        let t3 = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        supervisor
            .get_or_create_rt(&t3.id)
            .await
            .loop_lifecycle
            .lock()
            .running = true;
        let g3 = create_open_gate(
            &state,
            Some(&t3.id),
            "verify_required",
            "high",
            vec![GateChoice {
                id: "provide_and_retry".into(),
                label: "Provide".into(),
                rule_prefixes: Vec::new(),
            }],
            json!({}),
        )
        .await;
        let g3_res = resolve_and_notify(
            &state,
            &supervisor,
            &g3.id,
            "provide_and_retry",
            Some("cargo test\n./verify.sh".into()),
        )
        .await;
        supervisor
            .handle_gate_resolved_followup(&state, &g3_res)
            .await;
        let t3_after = state.store.get_task(&t3.id).await.unwrap().unwrap();
        assert_eq!(t3_after.status, "ready");
        assert_eq!(t3_after.verify_commands, vec!["cargo test", "./verify.sh"]);

        // 4. verify_required -> abort
        let t4 = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        let g4 = create_open_gate(
            &state,
            Some(&t4.id),
            "verify_required",
            "high",
            vec![GateChoice {
                id: "abort".into(),
                label: "Abort".into(),
                rule_prefixes: Vec::new(),
            }],
            json!({}),
        )
        .await;
        let g4_res = resolve_and_notify(&state, &supervisor, &g4.id, "abort", None).await;
        supervisor
            .handle_gate_resolved_followup(&state, &g4_res)
            .await;
        assert_eq!(
            state.store.get_task(&t4.id).await.unwrap().unwrap().status,
            "cancelled"
        );

        // 5. interrupted (autonomy) -> resume_interrupted
        let t5 = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        state
            .store
            .transition_task_status_with_patch(
                &t5.id,
                TaskStatus::Paused,
                json!({ "repeatFailCount": 2 }),
                None,
            )
            .await
            .unwrap();
        supervisor
            .get_or_create_rt(&t5.id)
            .await
            .loop_lifecycle
            .lock()
            .running = true;
        let g5 = create_open_gate(
            &state,
            Some(&t5.id),
            "interrupted",
            "medium",
            vec![GateChoice {
                id: "resume_interrupted".into(),
                label: "Resume".into(),
                rule_prefixes: Vec::new(),
            }],
            json!({}),
        )
        .await;
        let g5_res =
            resolve_and_notify(&state, &supervisor, &g5.id, "resume_interrupted", None).await;
        supervisor
            .handle_gate_resolved_followup(&state, &g5_res)
            .await;
        let t5_after = state.store.get_task(&t5.id).await.unwrap().unwrap();
        assert_eq!(t5_after.status, "ready");
        assert_eq!(t5_after.repeat_fail_count, 0);

        // 6. interrupted (workflow parent + paused child) -> cancels child gate & sets both ready
        let parent = create_test_task(&state, "workflow", &ws_dir, "omp-rpc").await;
        let child = create_test_task_with(
            &state,
            json!({
                "mode": "task",
                "cwd": ws_dir.to_string_lossy(),
                "driverKind": "omp-rpc",
                "parentTaskId": parent.id,
            }),
        )
        .await;
        state
            .store
            .transition_task_status(&parent.id, TaskStatus::Paused, None)
            .await
            .unwrap();
        state
            .store
            .transition_task_status(&child.id, TaskStatus::Paused, None)
            .await
            .unwrap();
        supervisor
            .get_or_create_rt(&parent.id)
            .await
            .loop_lifecycle
            .lock()
            .running = true;
        supervisor
            .get_or_create_rt(&child.id)
            .await
            .loop_lifecycle
            .lock()
            .running = true;
        let child_gate = create_open_gate(
            &state,
            Some(&child.id),
            "interrupted",
            "medium",
            vec![GateChoice {
                id: "resume_interrupted".into(),
                label: "Resume".into(),
                rule_prefixes: Vec::new(),
            }],
            json!({}),
        )
        .await;
        let parent_gate = create_open_gate(
            &state,
            Some(&parent.id),
            "interrupted",
            "medium",
            vec![GateChoice {
                id: "resume_interrupted".into(),
                label: "Resume".into(),
                rule_prefixes: Vec::new(),
            }],
            json!({}),
        )
        .await;
        let pg_res = resolve_and_notify(
            &state,
            &supervisor,
            &parent_gate.id,
            "resume_interrupted",
            None,
        )
        .await;
        supervisor
            .handle_gate_resolved_followup(&state, &pg_res)
            .await;
        assert_eq!(
            state
                .store
                .get_gate(&child_gate.id)
                .await
                .unwrap()
                .unwrap()
                .status,
            "cancelled"
        );
        assert_eq!(
            state
                .store
                .get_task(&child.id)
                .await
                .unwrap()
                .unwrap()
                .status,
            "ready"
        );
        assert_eq!(
            state
                .store
                .get_task(&parent.id)
                .await
                .unwrap()
                .unwrap()
                .status,
            "ready"
        );
    }

    #[tokio::test]
    async fn handle_gate_resolved_followup_workflow_infra_and_cancelled_guard() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let clock = Arc::new(FakeClock::instant_sleep(1_000));
        let supervisor =
            make_supervisor_with_driver_and_clock(dir.path(), noop_fake_driver(), clock);
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;

        // 1. workflow_node_failed -> abort, fail_workflow, retry_node
        let t_abort = create_test_task(&state, "workflow", &ws_dir, "omp-rpc").await;
        let g_abort = create_open_gate(
            &state,
            Some(&t_abort.id),
            "workflow_node_failed",
            "high",
            vec![GateChoice {
                id: "abort".into(),
                label: "Abort".into(),
                rule_prefixes: Vec::new(),
            }],
            json!({}),
        )
        .await;
        let g_abort_res = resolve_and_notify(&state, &supervisor, &g_abort.id, "abort", None).await;
        supervisor
            .handle_gate_resolved_followup(&state, &g_abort_res)
            .await;
        assert_eq!(
            state
                .store
                .get_task(&t_abort.id)
                .await
                .unwrap()
                .unwrap()
                .status,
            "cancelled"
        );
        assert!(
            supervisor
                .get_or_create_rt(&t_abort.id)
                .await
                .flags
                .cancel_requested
                .load(Ordering::SeqCst)
        );

        let t_fail = create_test_task(&state, "workflow", &ws_dir, "omp-rpc").await;
        state
            .store
            .transition_task_status(&t_fail.id, TaskStatus::WaitingGate, None)
            .await
            .unwrap();
        supervisor
            .get_or_create_rt(&t_fail.id)
            .await
            .loop_lifecycle
            .lock()
            .running = true;
        let g_fail = create_open_gate(
            &state,
            Some(&t_fail.id),
            "workflow_node_failed",
            "high",
            vec![GateChoice {
                id: "fail_workflow".into(),
                label: "Fail".into(),
                rule_prefixes: Vec::new(),
            }],
            json!({}),
        )
        .await;
        let g_fail_res =
            resolve_and_notify(&state, &supervisor, &g_fail.id, "fail_workflow", None).await;
        supervisor
            .handle_gate_resolved_followup(&state, &g_fail_res)
            .await;
        assert_eq!(
            state
                .store
                .get_task(&t_fail.id)
                .await
                .unwrap()
                .unwrap()
                .status,
            "ready"
        );

        let t_retry = create_test_task(&state, "workflow", &ws_dir, "omp-rpc").await;
        state
            .store
            .transition_task_status(&t_retry.id, TaskStatus::WaitingGate, None)
            .await
            .unwrap();
        supervisor
            .get_or_create_rt(&t_retry.id)
            .await
            .loop_lifecycle
            .lock()
            .running = true;
        let g_retry = create_open_gate(
            &state,
            Some(&t_retry.id),
            "workflow_node_failed",
            "high",
            vec![GateChoice {
                id: "retry_node".into(),
                label: "Retry".into(),
                rule_prefixes: Vec::new(),
            }],
            json!({}),
        )
        .await;
        let g_retry_res =
            resolve_and_notify(&state, &supervisor, &g_retry.id, "retry_node", None).await;
        supervisor
            .handle_gate_resolved_followup(&state, &g_retry_res)
            .await;
        assert_eq!(
            state
                .store
                .get_task(&t_retry.id)
                .await
                .unwrap()
                .unwrap()
                .status,
            "ready"
        );

        // 2. workflow_approval -> approve & reject
        for (choice, label) in [("approve", "Approve"), ("reject", "Reject")] {
            let tw = create_test_task(&state, "workflow", &ws_dir, "omp-rpc").await;
            state
                .store
                .transition_task_status(&tw.id, TaskStatus::WaitingGate, None)
                .await
                .unwrap();
            supervisor
                .get_or_create_rt(&tw.id)
                .await
                .loop_lifecycle
                .lock()
                .running = true;
            let gw = create_open_gate(
                &state,
                Some(&tw.id),
                "workflow_approval",
                "medium",
                vec![GateChoice {
                    id: choice.into(),
                    label: label.into(),
                    rule_prefixes: Vec::new(),
                }],
                json!({}),
            )
            .await;
            let gw_res = resolve_and_notify(&state, &supervisor, &gw.id, choice, None).await;
            supervisor
                .handle_gate_resolved_followup(&state, &gw_res)
                .await;
            assert_eq!(
                state.store.get_task(&tw.id).await.unwrap().unwrap().status,
                "ready"
            );
        }

        // 3. infra_paused, pool_exhausted, device_busy -> retry & abort
        for (kind, retry_choice) in [
            ("infra_paused", "retry_launch"),
            ("pool_exhausted", "retry_pool"),
            ("device_busy", "retry_launch"),
        ] {
            let ti = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
            state
                .store
                .transition_task_status_with_patch(
                    &ti.id,
                    TaskStatus::WaitingGate,
                    json!({ "repeatFailCount": 1 }),
                    None,
                )
                .await
                .unwrap();
            supervisor
                .get_or_create_rt(&ti.id)
                .await
                .loop_lifecycle
                .lock()
                .running = true;
            let gi = create_open_gate(
                &state,
                Some(&ti.id),
                kind,
                "medium",
                vec![GateChoice {
                    id: retry_choice.into(),
                    label: "Retry".into(),
                    rule_prefixes: Vec::new(),
                }],
                json!({}),
            )
            .await;
            let gi_res = resolve_and_notify(&state, &supervisor, &gi.id, retry_choice, None).await;
            supervisor
                .handle_gate_resolved_followup(&state, &gi_res)
                .await;
            let ti_after = state.store.get_task(&ti.id).await.unwrap().unwrap();
            assert_eq!(ti_after.status, "ready");
            assert_eq!(ti_after.repeat_fail_count, 0);

            let ti_abort = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
            let gi_abort = create_open_gate(
                &state,
                Some(&ti_abort.id),
                kind,
                "medium",
                vec![GateChoice {
                    id: "abort".into(),
                    label: "Abort".into(),
                    rule_prefixes: Vec::new(),
                }],
                json!({}),
            )
            .await;
            let gi_abort_res =
                resolve_and_notify(&state, &supervisor, &gi_abort.id, "abort", None).await;
            supervisor
                .handle_gate_resolved_followup(&state, &gi_abort_res)
                .await;
            assert_eq!(
                state
                    .store
                    .get_task(&ti_abort.id)
                    .await
                    .unwrap()
                    .unwrap()
                    .status,
                "cancelled"
            );
        }

        // 4. Cancelled-task guard: non-permission gate on cancelled task is a no-op.
        let t_cancelled = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        state
            .store
            .transition_task_status(&t_cancelled.id, TaskStatus::Cancelled, None)
            .await
            .unwrap();
        let g_noop = create_open_gate(
            &state,
            Some(&t_cancelled.id),
            "stagnation",
            "high",
            vec![GateChoice {
                id: "retry_new_direction".into(),
                label: "Retry".into(),
                rule_prefixes: Vec::new(),
            }],
            json!({}),
        )
        .await;
        let g_noop_res =
            resolve_and_notify(&state, &supervisor, &g_noop.id, "retry_new_direction", None).await;
        supervisor
            .handle_gate_resolved_followup(&state, &g_noop_res)
            .await;
        assert_eq!(
            state
                .store
                .get_task(&t_cancelled.id)
                .await
                .unwrap()
                .unwrap()
                .status,
            "cancelled"
        );
    }
}
