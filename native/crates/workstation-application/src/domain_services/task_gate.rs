use crate::error::AppError;
use crate::policy::ActorContext;
use crate::ports::{
    EventsHistoryQuery, ForkTaskInput, GateResolveInput, TaskGatePort, WorktreeCleanupInput,
};
use crate::security_policy::{
    authorize_gate_resolution, event_visible_to_flags, reject_remote_driver_overrides,
    validate_gate_resolution_input,
};
use serde_json::{Value, json};
use workstation_protocol::{
    EventEnvelope, OverviewPushPayload, PromptSubmitParams, TaskListParams,
};

macro_rules! encode_response {
    ($value:expr $(,)?) => {
        serde_json::to_value($value)
            .map_err(|e| AppError::internal(format!("task gate response serialize failed: {}", e)))
    };
}

pub struct TaskGateAppService<'a> {
    port: &'a dyn TaskGatePort,
}

impl<'a> TaskGateAppService<'a> {
    pub fn new(port: &'a dyn TaskGatePort) -> Self {
        Self { port }
    }

    pub async fn task_list(&self, params: Value, actor: &ActorContext) -> Result<Value, AppError> {
        let include_gates = actor.has_scope("gate:read");
        let params = TaskListParams::from_rpc_params(&params);
        encode_response!(self.port.list_tasks(params, include_gates).await?)
    }

    pub async fn task_search(
        &self,
        query: String,
        limit: Option<i64>,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        let include_gates = actor.has_scope("gate:read");
        let include_evidence = actor.has_scope("evidence:read");
        encode_response!(
            self.port
                .search_tasks_and_events(query, limit, include_gates, include_evidence)
                .await?
        )
    }

    pub async fn thread_list(
        &self,
        task_id: Option<String>,
        limit: i64,
    ) -> Result<Value, AppError> {
        encode_response!(self.port.list_threads(task_id, limit).await?)
    }

    pub async fn task_get(&self, task_id: &str, actor: &ActorContext) -> Result<Value, AppError> {
        let include_gates = actor.has_scope("gate:read");
        encode_response!(self.port.get_mission(task_id, include_gates).await?)
    }

    pub async fn turn_interrupt(&self, task_id: &str) -> Result<Value, AppError> {
        encode_response!(self.port.interrupt_turn(task_id).await?)
    }

    pub async fn task_cancel(&self, task_id: &str) -> Result<Value, AppError> {
        encode_response!(self.port.cancel_task(task_id).await?)
    }

    pub async fn task_pause(&self, task_id: &str) -> Result<Value, AppError> {
        encode_response!(self.port.pause_task(task_id).await?)
    }

    pub async fn task_resume(&self, task_id: &str) -> Result<Value, AppError> {
        encode_response!(self.port.resume_task(task_id).await?)
    }

    pub async fn task_retry(&self, task_id: &str) -> Result<Value, AppError> {
        encode_response!(self.port.retry_task(task_id).await?)
    }

    pub async fn task_checkpoints(&self, task_id: &str, limit: i64) -> Result<Value, AppError> {
        encode_response!(self.port.list_checkpoints(task_id, limit).await?)
    }

    pub async fn task_rewind(&self, task_id: &str, checkpoint_id: &str) -> Result<Value, AppError> {
        encode_response!(self.port.rewind_task(task_id, checkpoint_id).await?)
    }

    pub async fn task_fork(
        &self,
        task_id: &str,
        checkpoint_id: &str,
        mut input: ForkTaskInput,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        reject_remote_driver_overrides(actor, input.driver_kind.as_deref(), None)?;
        input.authorize_local = actor.is_local_full();
        encode_response!(self.port.fork_task(task_id, checkpoint_id, input).await?)
    }

    pub async fn task_archive(
        &self,
        task_id: &str,
        archived: bool,
        cleanup: WorktreeCleanupInput,
    ) -> Result<Value, AppError> {
        encode_response!(self.port.archive_task(task_id, archived, cleanup).await?)
    }

    pub async fn task_delete(
        &self,
        task_id: &str,
        cleanup: WorktreeCleanupInput,
    ) -> Result<Value, AppError> {
        encode_response!(self.port.delete_task(task_id, cleanup).await?)
    }

    pub async fn prompt_submit(&self, params: Value) -> Result<Value, AppError> {
        let params: PromptSubmitParams = serde_json::from_value(params)
            .map_err(|e| AppError::invalid(format!("invalid prompt.submit: {}", e)))?;
        encode_response!(self.port.submit_prompt(params).await?)
    }

    pub async fn gate_list(
        &self,
        status: Option<String>,
        task_id: Option<String>,
        limit: i64,
    ) -> Result<Value, AppError> {
        encode_response!(self.port.list_gates(status, task_id, limit).await?)
    }

    pub async fn gate_resolve(
        &self,
        req: GateResolveInput,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        let existing = self
            .port
            .get_gate(&req.gate_id)
            .await?
            .ok_or_else(|| AppError::not_found("gate not found"))?;
        let has_elevated = actor.has_explicit_scope("gate:resolve:elevated");
        authorize_gate_resolution(
            actor.is_local_full(),
            has_elevated,
            &existing.kind,
            &existing.risk_class,
            &req.choice,
        )
        .map_err(|v| match v.reason {
            Some(r) => AppError::forbidden_with_reason(v.message, r),
            None => AppError::forbidden(v.message),
        })?;
        if existing.status == "open" {
            validate_gate_resolution_input(
                &existing.kind,
                &req.choice,
                req.note.as_deref(),
                existing.is_secret,
                existing.prefill.as_deref(),
            )
            .map_err(|v| match v.reason {
                Some(r) => AppError::invalid_with_reason(v.message, r),
                None => AppError::invalid(v.message),
            })?;
        }
        let is_secret_input = existing.kind == "input_request" && existing.is_secret == Some(true);
        if is_secret_input && let Some(note) = req.note.clone() {
            self.port.store_ephemeral_secret_input(&req.gate_id, note);
        }
        let (updated, transitioned) = match self.port.resolve_gate_with_transition(&req).await {
            Ok(v) => v,
            Err(e) => {
                if is_secret_input {
                    self.port.take_ephemeral_secret_input(&req.gate_id);
                }
                return Err(e);
            }
        };
        self.port
            .handle_gate_resolved_followup(updated.clone(), transitioned)
            .await?;
        let gate_id = updated.id.clone();
        self.port.publish_overview_push(OverviewPushPayload {
            reason: "gate_resolved".into(),
            gate_id: Some(gate_id.clone()),
        });
        Ok(json!({
            "gateId": gate_id,
            "status": updated.status,
            "choice": updated.choice,
            "revision": updated.revision,
            "resolution": updated,
        }))
    }

    pub async fn context_preview(
        &self,
        task_id: Option<String>,
        thread_id: Option<String>,
        target_driver: &str,
    ) -> Result<Value, AppError> {
        encode_response!(
            self.port
                .preview_context(task_id, thread_id, target_driver)
                .await?
        )
    }

    pub async fn context_instructions(
        &self,
        task_id: Option<String>,
        thread_id: Option<String>,
    ) -> Result<Value, AppError> {
        encode_response!(self.port.context_instructions(task_id, thread_id).await?)
    }

    pub async fn context_commands(
        &self,
        task_id: Option<String>,
        thread_id: Option<String>,
    ) -> Result<Value, AppError> {
        encode_response!(self.port.context_commands(task_id, thread_id).await?)
    }

    pub async fn events_history(
        &self,
        q: EventsHistoryQuery,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        let mut tid = q.task_id;
        if tid.is_none()
            && let Some(th) = q.thread_id.as_deref()
        {
            tid = self.port.resolve_task_id_by_thread(th).await?;
        }
        let include_gates = actor.has_scope("gate:read");
        let include_evidence = actor.has_scope("evidence:read");
        let is_backward = q.before_seq.is_some() || (q.tail && tid.is_some());
        let (evs, has_more) = if include_gates && include_evidence {
            if is_backward {
                self.port
                    .recent_events_page(tid, q.before_seq, q.limit)
                    .await?
            } else {
                self.port
                    .events_after_page(tid, q.after_seq, q.limit)
                    .await?
            }
        } else {
            self.fetch_filtered_events_page(
                tid,
                q.after_seq,
                q.before_seq,
                is_backward,
                q.limit,
                (include_gates, include_evidence),
            )
            .await?
        };
        let arr: Vec<Value> = evs
            .into_iter()
            .map(|e| {
                let mut v = serde_json::to_value(&e).unwrap_or_else(|_| json!({}));
                if let Some(m) = v.as_object_mut() {
                    m.insert("type".into(), Value::String(e.kind.clone()));
                }
                v
            })
            .collect();
        Ok(json!({ "events": arr, "hasMore": has_more }))
    }

    pub async fn events_after(
        &self,
        task_id: Option<String>,
        after_seq: i64,
        limit: i64,
    ) -> Result<Vec<EventEnvelope>, AppError> {
        self.port.events_after(task_id, after_seq, limit).await
    }

    pub async fn thread_switch_driver(
        &self,
        task_id: Option<String>,
        thread_id: Option<String>,
        target_driver: &str,
        driver_command: Option<String>,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        reject_remote_driver_overrides(actor, Some(target_driver), driver_command.as_deref())?;
        encode_response!(
            self.port
                .switch_driver(
                    task_id,
                    thread_id,
                    target_driver,
                    driver_command,
                    actor.is_local_full(),
                )
                .await?
        )
    }

    async fn fetch_filtered_events_page(
        &self,
        tid: Option<String>,
        after: i64,
        before: Option<i64>,
        is_backward: bool,
        limit: i64,
        visibility: (bool, bool),
    ) -> Result<(Vec<EventEnvelope>, bool), AppError> {
        let (include_gates, include_evidence) = visibility;
        let lim = limit.clamp(1, 500) as usize;
        let batch_limit = (lim as i64).clamp(64, 500);
        if is_backward {
            let mut cursor = before;
            let mut collected_rev = Vec::with_capacity(lim);
            let mut has_more = false;
            'backward: loop {
                let (batch, raw_has_more) = self
                    .port
                    .recent_events_page(tid.clone(), cursor, batch_limit)
                    .await?;
                let Some(oldest_seq) = batch.first().map(|e| e.seq) else {
                    break;
                };
                for ev in batch.into_iter().rev() {
                    if event_visible_to_flags(&ev.kind, include_gates, include_evidence) {
                        if collected_rev.len() < lim {
                            collected_rev.push(ev);
                        } else {
                            has_more = true;
                            break 'backward;
                        }
                    }
                }
                if !raw_has_more || oldest_seq <= 1 || cursor == Some(oldest_seq) {
                    break;
                }
                cursor = Some(oldest_seq);
            }
            collected_rev.reverse();
            Ok((collected_rev, has_more))
        } else {
            let mut cursor = after;
            let mut collected = Vec::with_capacity(lim);
            let mut has_more = false;
            'forward: loop {
                let (batch, raw_has_more) = self
                    .port
                    .events_after_page(tid.clone(), cursor, batch_limit)
                    .await?;
                if batch.is_empty() {
                    break;
                }
                for ev in batch {
                    cursor = ev.seq;
                    if event_visible_to_flags(&ev.kind, include_gates, include_evidence) {
                        if collected.len() < lim {
                            collected.push(ev);
                        } else {
                            has_more = true;
                            break 'forward;
                        }
                    }
                }
                if !raw_has_more {
                    break;
                }
            }
            Ok((collected, has_more))
        }
    }
}
