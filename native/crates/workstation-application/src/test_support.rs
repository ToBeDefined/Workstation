use crate::error::AppError;
use crate::ports::{
    BackgroundJob, BackgroundJobPort, BoxFuture, Clock, GraphVersionInsert, OutboxEvent,
    TaskHeader, TemplateGateway, UnitOfWork, UnitOfWorkFn, UnitOfWorkTx,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
use workstation_domain::planner::{NodeRowWrite, NodeRuntimeInfo};
use workstation_protocol::{
    GraphVersionEntry, TemplateDraftSaveResponse, TemplateInput, TemplatePublishResponse,
    WorkflowTemplateDetail, WorkflowTemplateDetailResponse,
};

/// Polls a ready future to completion without requiring an external async runtime.
pub(crate) fn block_on<F: Future>(fut: F) -> F::Output {
    fn clone_waker(_: *const ()) -> RawWaker {
        RawWaker::new(std::ptr::null(), &VTABLE)
    }
    fn noop(_: *const ()) {}
    static VTABLE: RawWakerVTable = RawWakerVTable::new(clone_waker, noop, noop, noop);

    // SAFETY: The vtable functions are pure no-ops and never dereference the null data pointer.
    let waker = unsafe { Waker::from_raw(RawWaker::new(std::ptr::null(), &VTABLE)) };
    let mut cx = Context::from_waker(&waker);
    let mut fut = pin!(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(out) => out,
        Poll::Pending => panic!("test future returned Poll::Pending in synchronous block_on"),
    }
}

pub(crate) struct FakeClock {
    now_ms: AtomicI64,
}

impl FakeClock {
    pub(crate) fn new(now_ms: i64) -> Self {
        Self {
            now_ms: AtomicI64::new(now_ms),
        }
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> i64 {
        self.now_ms.load(Ordering::SeqCst)
    }
}

pub(crate) struct FakeTemplateGateway {
    calls: Mutex<Vec<(String, TemplateInput)>>,
    create_response: WorkflowTemplateDetailResponse,
    save_response: TemplateDraftSaveResponse,
    publish_response: TemplatePublishResponse,
}

impl FakeTemplateGateway {
    pub(crate) fn new() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            create_response: WorkflowTemplateDetailResponse {
                template: WorkflowTemplateDetail {
                    id: "tpl-1".into(),
                    name: "Fake".into(),
                    description: String::new(),
                    category: "custom".into(),
                    tags: Vec::new(),
                    builtin: false,
                    head_version: 1,
                    published_spec: Value::Null,
                    layout: json!({}),
                    draft: Value::Null,
                    has_draft: false,
                    archived: false,
                    use_count: 0,
                    last_used_at: 0,
                    created_at: 0,
                    updated_at: 0,
                },
                versions: Vec::new(),
            },
            save_response: TemplateDraftSaveResponse {
                id: "tpl-1".into(),
                saved_at: 1,
                updated_at: 1,
                head_version: 0,
                has_draft: true,
                draft: json!({}),
            },
            publish_response: TemplatePublishResponse {
                id: "tpl-1".into(),
                version: 1,
                head_version: 1,
                spec: Value::Null,
                layout: json!({}),
                saved_at: 1,
                updated_at: 1,
                note: String::new(),
                validation: Default::default(),
            },
        }
    }

    pub(crate) fn calls(&self) -> Vec<(String, TemplateInput)> {
        self.calls.lock().unwrap().clone()
    }

    pub(crate) fn create_response(&self) -> WorkflowTemplateDetailResponse {
        self.create_response.clone()
    }

    pub(crate) fn publish_response(&self) -> TemplatePublishResponse {
        self.publish_response.clone()
    }

    fn record(&self, method: &str, input: TemplateInput) {
        self.calls.lock().unwrap().push((method.to_string(), input));
    }
}

impl TemplateGateway for FakeTemplateGateway {
    fn create_template(
        &self,
        input: TemplateInput,
    ) -> BoxFuture<'_, WorkflowTemplateDetailResponse> {
        self.record("create_template", input);
        let res = self.create_response.clone();
        Box::pin(std::future::ready(Ok(res)))
    }

    fn save_draft(&self, input: TemplateInput) -> BoxFuture<'_, TemplateDraftSaveResponse> {
        self.record("save_draft", input);
        let res = self.save_response.clone();
        Box::pin(std::future::ready(Ok(res)))
    }

    fn publish_template(&self, input: TemplateInput) -> BoxFuture<'_, TemplatePublishResponse> {
        self.record("publish_template", input);
        let res = self.publish_response.clone();
        Box::pin(std::future::ready(Ok(res)))
    }

    fn rollback_template(&self, input: TemplateInput) -> BoxFuture<'_, TemplatePublishResponse> {
        self.record("rollback_template", input);
        let res = self.publish_response.clone();
        Box::pin(std::future::ready(Ok(res)))
    }
}

#[derive(Debug, Clone)]
pub(crate) struct RecordedGraphVersion {
    pub(crate) task_id: String,
    pub(crate) graph_version: i64,
    pub(crate) previous_version: i64,
    pub(crate) actor: String,
    pub(crate) reason: String,
    pub(crate) idem_key: Option<String>,
    pub(crate) now_ms: i64,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct FakeUowState {
    pub(crate) tasks: HashMap<String, TaskHeader>,
    pub(crate) specs: HashMap<String, String>,
    pub(crate) layouts: HashMap<String, String>,
    pub(crate) version_specs: HashMap<(String, i64), Value>,
    pub(crate) version_entries: HashMap<(String, i64), Value>,
    pub(crate) runtime_states: HashMap<String, HashMap<String, NodeRuntimeInfo>>,
    pub(crate) idempotency: HashMap<(String, String, String), String>,
    pub(crate) open_gates: HashMap<(String, String), Vec<String>>,
    pub(crate) pruned_history: Vec<(String, i64, i64)>,
    pub(crate) inserted_versions: Vec<RecordedGraphVersion>,
    pub(crate) node_writes: Vec<(String, Vec<NodeRowWrite>, i64)>,
    pub(crate) revived_tasks: Vec<String>,
    pub(crate) cleared_waiting_gates: Vec<String>,
    pub(crate) outbox_events: Vec<OutboxEvent>,
    pub(crate) version_lookups: Vec<(String, i64, i64)>,
}

#[derive(Default)]
pub(crate) struct FakeUnitOfWork {
    state: Arc<Mutex<FakeUowState>>,
}

impl FakeUnitOfWork {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn with_state<F>(&self, f: F)
    where
        F: FnOnce(&mut FakeUowState),
    {
        let mut guard = self.state.lock().unwrap();
        f(&mut guard);
    }

    pub(crate) fn snapshot(&self) -> FakeUowState {
        self.state.lock().unwrap().clone()
    }
}

pub(crate) struct FakeUnitOfWorkTx {
    state: FakeUowState,
}

impl UnitOfWorkTx for FakeUnitOfWorkTx {
    fn idempotency_lookup(
        &mut self,
        scope: &str,
        task_id: &str,
        key: &str,
    ) -> Result<Option<String>, AppError> {
        Ok(self
            .state
            .idempotency
            .get(&(scope.to_string(), task_id.to_string(), key.to_string()))
            .cloned())
    }

    fn idempotency_record(
        &mut self,
        scope: &str,
        task_id: &str,
        key: &str,
        response_json: &str,
        _now_ms: i64,
    ) -> Result<(), AppError> {
        self.state.idempotency.insert(
            (scope.to_string(), task_id.to_string(), key.to_string()),
            response_json.to_string(),
        );
        Ok(())
    }

    fn task_header(&mut self, task_id: &str) -> Result<Option<TaskHeader>, AppError> {
        Ok(self.state.tasks.get(task_id).cloned())
    }

    fn load_spec_and_layout(
        &mut self,
        task_id: &str,
    ) -> Result<(Option<String>, Option<String>), AppError> {
        Ok((
            self.state.specs.get(task_id).cloned(),
            self.state.layouts.get(task_id).cloned(),
        ))
    }

    fn graph_version_spec(
        &mut self,
        task_id: &str,
        graph_version: i64,
        current_version: i64,
    ) -> Result<Option<String>, AppError> {
        self.state
            .version_lookups
            .push((task_id.to_string(), graph_version, current_version));
        Ok(self
            .state
            .version_specs
            .get(&(task_id.to_string(), graph_version))
            .map(Value::to_string))
    }

    fn graph_version_entry(
        &mut self,
        task_id: &str,
        graph_version: i64,
    ) -> Result<Option<GraphVersionEntry>, AppError> {
        self.state
            .version_entries
            .get(&(task_id.to_string(), graph_version))
            .cloned()
            .map(|v| {
                serde_json::from_value(v)
                    .map_err(|e| AppError::internal(format!("invalid fake graph version: {}", e)))
            })
            .transpose()
    }

    fn runtime_states(
        &mut self,
        task_id: &str,
    ) -> Result<HashMap<String, NodeRuntimeInfo>, AppError> {
        Ok(self
            .state
            .runtime_states
            .get(task_id)
            .cloned()
            .unwrap_or_default())
    }

    fn save_layout(
        &mut self,
        task_id: &str,
        layout_json: &str,
        _now_ms: i64,
    ) -> Result<(), AppError> {
        self.state
            .layouts
            .insert(task_id.to_string(), layout_json.to_string());
        Ok(())
    }

    fn save_graph_spec(
        &mut self,
        task_id: &str,
        spec_json: &str,
        layout_json: Option<&str>,
        next_version: i64,
        _now_ms: i64,
    ) -> Result<(), AppError> {
        self.state
            .specs
            .insert(task_id.to_string(), spec_json.to_string());
        if let Some(layout) = layout_json {
            self.state
                .layouts
                .insert(task_id.to_string(), layout.to_string());
        }
        if let Some(task) = self.state.tasks.get_mut(task_id) {
            task.graph_version = next_version;
        }
        Ok(())
    }

    fn write_node_rows(
        &mut self,
        task_id: &str,
        writes: &[NodeRowWrite],
        now_ms: i64,
    ) -> Result<(), AppError> {
        self.state
            .node_writes
            .push((task_id.to_string(), writes.to_vec(), now_ms));
        let entry = self
            .state
            .runtime_states
            .entry(task_id.to_string())
            .or_default();
        for w in writes {
            if w.mark_removed {
                entry.remove(&w.node_id);
            } else {
                let prev = entry.get(&w.node_id).cloned().unwrap_or_default();
                entry.insert(
                    w.node_id.clone(),
                    NodeRuntimeInfo {
                        status: w.status.clone(),
                        attempt: w.attempt.unwrap_or(prev.attempt),
                        summary: w.summary.clone(),
                        child_task_id: prev.child_task_id,
                    },
                );
            }
        }
        Ok(())
    }

    fn cancel_open_gates_for_nodes(
        &mut self,
        task_id: &str,
        node_ids: &[String],
        _now_ms: i64,
    ) -> Result<Vec<String>, AppError> {
        let mut cancelled = Vec::new();
        for nid in node_ids {
            if let Some(gates) = self
                .state
                .open_gates
                .remove(&(task_id.to_string(), nid.clone()))
            {
                cancelled.extend(gates);
            }
        }
        Ok(cancelled)
    }

    fn prune_graph_history(
        &mut self,
        task_id: &str,
        keep_from_version: i64,
        now_ms: i64,
    ) -> Result<(), AppError> {
        self.state
            .pruned_history
            .push((task_id.to_string(), keep_from_version, now_ms));
        Ok(())
    }

    fn insert_graph_version(&mut self, record: GraphVersionInsert<'_>) -> Result<(), AppError> {
        if let Ok(val) = serde_json::from_str::<Value>(record.spec_json) {
            self.state
                .version_specs
                .insert((record.task_id.to_string(), record.graph_version), val);
        }
        self.state.inserted_versions.push(RecordedGraphVersion {
            task_id: record.task_id.to_string(),
            graph_version: record.graph_version,
            previous_version: record.previous_version,
            actor: record.actor.to_string(),
            reason: record.reason.to_string(),
            idem_key: record.idem_key.map(str::to_string),
            now_ms: record.now_ms,
        });
        Ok(())
    }

    fn revive_task_to_ready(&mut self, task_id: &str) -> Result<(), AppError> {
        self.state.revived_tasks.push(task_id.to_string());
        if let Some(task) = self.state.tasks.get_mut(task_id) {
            task.status = "ready".to_string();
        }
        Ok(())
    }

    fn clear_waiting_gate_if_no_open_gates(&mut self, task_id: &str) -> Result<(), AppError> {
        self.state.cleared_waiting_gates.push(task_id.to_string());
        Ok(())
    }
}

impl UnitOfWork for FakeUnitOfWork {
    fn run<T: Send + 'static>(
        &self,
        work: UnitOfWorkFn<T>,
    ) -> Pin<Box<dyn Future<Output = Result<T, AppError>> + Send>> {
        let mut guard = self.state.lock().unwrap();
        let mut tx = FakeUnitOfWorkTx {
            state: guard.clone(),
        };
        let mut events = Vec::new();
        let result = work(&mut tx, &mut events);
        if result.is_ok() {
            tx.state.outbox_events.extend(events);
            *guard = tx.state;
        }
        Box::pin(std::future::ready(result))
    }
}

#[derive(Default)]
pub(crate) struct FakeBackgroundJobPort {
    names: Mutex<Vec<String>>,
    jobs: Mutex<Vec<BackgroundJob>>,
}

impl FakeBackgroundJobPort {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn scheduled_names(&self) -> Vec<String> {
        self.names.lock().unwrap().clone()
    }

    pub(crate) fn run_all(&self) {
        let jobs = std::mem::take(&mut *self.jobs.lock().unwrap());
        for job in jobs {
            block_on(job);
        }
    }
}

impl BackgroundJobPort for FakeBackgroundJobPort {
    fn spawn(&self, name: &'static str, job: BackgroundJob) {
        self.names.lock().unwrap().push(name.to_string());
        self.jobs.lock().unwrap().push(job);
    }
}
