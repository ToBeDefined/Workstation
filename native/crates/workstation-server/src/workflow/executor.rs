use crate::AppState;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use workstation_application::workflow_policy::is_child_hold_status;
use workstation_domain::{MobileVerifySpec, WorkflowNodeSpec};

#[derive(Debug, Clone, Copy, Default)]
pub struct WorkflowWakeupStats {
    pub workflow_loop_ticks: u64,
    pub child_status_wakeups: u64,
    pub cancel_mirror_wakeups: u64,
}

pub(super) static WORKFLOW_LOOP_TICKS: AtomicU64 = AtomicU64::new(0);
pub(super) static CHILD_STATUS_WAKEUPS: AtomicU64 = AtomicU64::new(0);
pub(super) static CANCEL_MIRROR_WAKEUPS: AtomicU64 = AtomicU64::new(0);

pub fn wakeup_stats() -> WorkflowWakeupStats {
    WorkflowWakeupStats {
        workflow_loop_ticks: WORKFLOW_LOOP_TICKS.load(Ordering::Relaxed),
        child_status_wakeups: CHILD_STATUS_WAKEUPS.load(Ordering::Relaxed),
        cancel_mirror_wakeups: CANCEL_MIRROR_WAKEUPS.load(Ordering::Relaxed),
    }
}

pub fn reset_wakeup_stats() {
    WORKFLOW_LOOP_TICKS.store(0, Ordering::Relaxed);
    CHILD_STATUS_WAKEUPS.store(0, Ordering::Relaxed);
    CANCEL_MIRROR_WAKEUPS.store(0, Ordering::Relaxed);
}

pub(super) const CHILD_STATUS_FALLBACK_INTERVAL: Duration = Duration::from_secs(30);

#[derive(Debug, Clone)]
pub struct ActiveTimeoutClock {
    timeout: Duration,
    active_elapsed: Duration,
    active_since: Option<tokio::time::Instant>,
}

impl ActiveTimeoutClock {
    pub fn new(timeout: Duration) -> Self {
        Self {
            timeout,
            active_elapsed: Duration::ZERO,
            active_since: None,
        }
    }

    pub fn on_status(&mut self, status: &str, now: tokio::time::Instant) {
        if let Some(started) = self.active_since.take() {
            self.active_elapsed += now.saturating_duration_since(started);
        }
        if !is_child_hold_status(status) {
            self.active_since = Some(now);
        }
    }

    pub fn active_elapsed_at(&self, now: tokio::time::Instant) -> Duration {
        match self.active_since {
            Some(started) => self.active_elapsed + now.saturating_duration_since(started),
            None => self.active_elapsed,
        }
    }

    pub fn is_timed_out(&self, now: tokio::time::Instant) -> bool {
        self.active_elapsed_at(now) >= self.timeout
    }

    pub fn next_wait(&self, now: tokio::time::Instant, fallback: Duration) -> Duration {
        if self.active_since.is_some() {
            let remaining = self.timeout.saturating_sub(self.active_elapsed_at(now));
            remaining.min(fallback)
        } else {
            fallback
        }
    }
}

#[derive(Debug, Clone)]
pub struct NodeOutcome {
    pub node_id: String,
    pub attempt: i64,
    pub ok: bool,
    pub cancelled: bool,
    pub infra_busy: bool,
    pub summary: String,
    pub child_task_id: Option<String>,
}

#[derive(Clone)]
pub struct ParentContext {
    pub verify_commands: Vec<String>,
    pub protected_paths: Vec<String>,
    pub autonomy_profile: String,
    pub driver_kind: String,
    pub max_attempts: i64,
    pub mobile: Option<MobileVerifySpec>,
    pub objective: String,
    pub base_cwd: String,
}

#[derive(Clone)]
pub struct NodeExecutionRequest {
    pub parent_task_id: String,
    pub node: WorkflowNodeSpec,
    pub attempt: i64,
    pub base_cwd: String,
    pub upstream_md: String,
    pub prev_summary: String,
    pub directives_md: String,
    pub attachments: Vec<crate::types::PromptAttachment>,
    pub parent_context: ParentContext,
    pub cancel: Arc<AtomicBool>,
    pub cancel_rx: tokio::sync::watch::Receiver<bool>,
}

pub type NodeExecutionFuture =
    std::pin::Pin<Box<dyn std::future::Future<Output = NodeOutcome> + Send>>;

/// Injectable workflow node execution seam.
/// Production uses `AppState`; unit tests can supply an in-memory fake.
pub trait WorkflowNodeExecutor: Send + Sync {
    fn execute_node(self: Arc<Self>, req: NodeExecutionRequest) -> NodeExecutionFuture;
}

impl WorkflowNodeExecutor for AppState {
    fn execute_node(self: Arc<Self>, req: NodeExecutionRequest) -> NodeExecutionFuture {
        Box::pin(async move { execute_node_inner(self, req).await })
    }
}

pub(crate) fn resolve_node_cwd(node_cwd: Option<&str>, base_cwd: &str) -> Result<PathBuf, String> {
    let base_pb = PathBuf::from(base_cwd);
    let canon_base = std::fs::canonicalize(&base_pb).map_err(|e| {
        format!(
            "base workspace cwd '{}' cannot be canonicalized: {}",
            base_cwd, e
        )
    })?;
    let Some(raw) = node_cwd.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(canon_base);
    };
    let pb = PathBuf::from(raw);
    let candidate = if pb.is_absolute() {
        pb
    } else {
        if pb.components().any(|c| {
            matches!(
                c,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        }) {
            return Err(format!(
                "workflow node cwd '{}' escapes workspace root '{}' (workspace_root_forbidden)",
                raw,
                canon_base.display()
            ));
        }
        canon_base.join(pb)
    };
    let canon = std::fs::canonicalize(&candidate).map_err(|_| {
        format!(
            "workflow node cwd '{}' does not exist or escapes workspace root '{}' (workspace_root_forbidden)",
            raw,
            canon_base.display()
        )
    })?;
    if !canon.starts_with(&canon_base) || crate::drivers::has_sensitive_dir_component(&canon) {
        return Err(format!(
            "workflow node cwd '{}' escapes workspace root '{}' (workspace_root_forbidden)",
            raw,
            canon_base.display()
        ));
    }
    Ok(canon)
}

async fn execute_node_inner(state: Arc<AppState>, req: NodeExecutionRequest) -> NodeOutcome {
    let NodeExecutionRequest {
        parent_task_id,
        node,
        attempt,
        base_cwd,
        upstream_md,
        prev_summary,
        directives_md,
        attachments,
        parent_context,
        cancel,
        cancel_rx,
    } = req;

    let cwd_pb = match resolve_node_cwd(node.cwd.as_deref(), &base_cwd) {
        Ok(p) => p,
        Err(e) => {
            return NodeOutcome {
                node_id: node.id.clone(),
                attempt,
                ok: false,
                cancelled: false,
                infra_busy: false,
                summary: e,
                child_task_id: None,
            };
        }
    };
    let effective_cwd = cwd_pb.to_string_lossy().into_owned();
    let timeout_secs = node.effective_timeout_sec().clamp(10, 4 * 60 * 60);
    let timeout_ms = timeout_secs * 1000;

    let Some(handler) = super::handlers::NodeHandlerRegistry::default_registry().get(&node.kind)
    else {
        return NodeOutcome {
            node_id: node.id.clone(),
            attempt,
            ok: false,
            cancelled: false,
            infra_busy: false,
            summary: format!("未知节点类型 {}", node.kind),
            child_task_id: None,
        };
    };

    handler
        .execute(super::handlers::NodeExecContext {
            state,
            parent_task_id,
            node,
            attempt,
            cwd_pb,
            effective_cwd,
            timeout_ms,
            upstream_md,
            prev_summary,
            directives_md,
            attachments,
            parent_context,
            cancel,
            cancel_rx,
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_timeout_clock_pauses_while_waiting_gate() {
        let t0 = tokio::time::Instant::now();
        let mut clock = ActiveTimeoutClock::new(Duration::from_secs(10));
        clock.on_status("running", t0);
        clock.on_status("waiting_gate", t0 + Duration::from_secs(4));
        // 30s spent waiting on a gate should not count toward active timeout
        assert!(!clock.is_timed_out(t0 + Duration::from_secs(34)));
        assert_eq!(
            clock.active_elapsed_at(t0 + Duration::from_secs(34)),
            Duration::from_secs(4)
        );
        clock.on_status("running", t0 + Duration::from_secs(34));
        assert!(clock.is_timed_out(t0 + Duration::from_secs(40)));
    }
}
