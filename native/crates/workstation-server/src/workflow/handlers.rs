use super::executor::{
    ActiveTimeoutClock, CHILD_STATUS_FALLBACK_INTERVAL, CHILD_STATUS_WAKEUPS, NodeExecutionFuture,
    NodeOutcome, ParentContext,
};
use crate::AppState;
use crate::types::{LaunchRequest, truncate_chars};
use crate::verify;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use workstation_application::workflow_policy::{build_agent_node_goal, union_strings};
use workstation_domain::WorkflowNodeSpec;

/// Normalized execution context passed to every registered [`NodeHandler`].
pub struct NodeExecContext {
    pub state: Arc<AppState>,
    pub parent_task_id: String,
    pub node: WorkflowNodeSpec,
    pub attempt: i64,
    pub cwd_pb: PathBuf,
    pub effective_cwd: String,
    pub timeout_ms: u64,
    pub upstream_md: String,
    pub prev_summary: String,
    pub directives_md: String,
    pub attachments: Vec<workstation_protocol::PromptAttachment>,
    pub parent_context: ParentContext,
    pub cancel: Arc<AtomicBool>,
    pub cancel_rx: tokio::sync::watch::Receiver<bool>,
}

/// Extension point for workflow node kinds (`SRV-05`).
///
/// New node kinds implement this trait and register into [`NodeHandlerRegistry`]
/// without modifying the central workflow dispatcher.
pub trait NodeHandler: Send + Sync {
    fn kind(&self) -> &'static str;
    fn execute(&self, ctx: NodeExecContext) -> NodeExecutionFuture;
}

/// Registry mapping workflow `node.kind` strings to concrete [`NodeHandler`] implementations.
#[derive(Default)]
pub struct NodeHandlerRegistry {
    handlers: BTreeMap<&'static str, Arc<dyn NodeHandler>>,
}

impl NodeHandlerRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_builtins() -> Self {
        let mut reg = Self::new();
        reg.register(Arc::new(AgentNodeHandler));
        reg.register(Arc::new(CommandNodeHandler));
        reg.register(Arc::new(MobileNodeHandler));
        reg
    }

    pub fn default_registry() -> &'static Self {
        static REGISTRY: OnceLock<NodeHandlerRegistry> = OnceLock::new();
        REGISTRY.get_or_init(Self::with_builtins)
    }

    pub fn register(&mut self, handler: Arc<dyn NodeHandler>) {
        self.handlers.insert(handler.kind(), handler);
    }

    pub fn get(&self, kind: &str) -> Option<Arc<dyn NodeHandler>> {
        self.handlers.get(kind).cloned()
    }

    #[cfg(test)]
    pub fn registered_kinds(&self) -> Vec<&'static str> {
        self.handlers.keys().copied().collect()
    }
}

mod agent;
use agent::AgentNodeHandler;

pub struct CommandNodeHandler;

impl NodeHandler for CommandNodeHandler {
    fn kind(&self) -> &'static str {
        "command"
    }

    fn execute(&self, ctx: NodeExecContext) -> NodeExecutionFuture {
        Box::pin(async move {
            let NodeExecContext {
                state,
                parent_task_id,
                node,
                attempt,
                cwd_pb,
                timeout_ms,
                parent_context: pctx,
                cancel,
                ..
            } = ctx;
            let cmds: Vec<String> =
                if let Some(c) = node.command.as_deref().filter(|s| !s.trim().is_empty()) {
                    vec![c.to_string()]
                } else if !node.verify_commands.is_empty() {
                    node.verify_commands.clone()
                } else if !pctx.verify_commands.is_empty() {
                    pctx.verify_commands.clone()
                } else {
                    verify::detect_verify_commands_async(&cwd_pb).await
                };
            if cmds.is_empty() {
                return NodeOutcome {
                    node_id: node.id.clone(),
                    attempt,
                    ok: false,
                    cancelled: false,
                    infra_busy: false,
                    summary: "命令节点未配置命令（节点 command / verifyCommands / 父级验收命令均为空且未探测到默认命令），拒绝默认放行；请编辑节点命令后重跑或人工跳过".into(),
                    child_task_id: None,
                };
            }
            let mut prot = union_strings(&pctx.protected_paths, &node.protected_paths);
            for sp in verify::extract_script_protected_paths(&cmds, &cwd_pb) {
                if !prot.contains(&sp) {
                    prot.push(sp);
                }
            }
            let snap = verify::snapshot_protected_async(&cwd_pb, &prot).await;
            let policy_profile = state
                .supervisor
                .effective_verify_policy_profile(&parent_task_id, &pctx.autonomy_profile);
            let res = verify::execute_verification_with_policy(
                &cmds,
                &cwd_pb,
                &snap,
                timeout_ms,
                Some(cancel),
                policy_profile,
            )
            .await;
            let ok = res.status == "passed";
            let cancelled = res.status == "cancelled";
            NodeOutcome {
                node_id: node.id.clone(),
                attempt,
                ok,
                cancelled,
                infra_busy: false,
                summary: truncate_chars(&res.summary, 1400),
                child_task_id: None,
            }
        })
    }
}

pub struct MobileNodeHandler;

impl NodeHandler for MobileNodeHandler {
    fn kind(&self) -> &'static str {
        "mobile"
    }

    fn execute(&self, ctx: NodeExecContext) -> NodeExecutionFuture {
        Box::pin(async move {
            let NodeExecContext {
                state,
                parent_task_id,
                node,
                attempt,
                cwd_pb,
                parent_context: pctx,
                ..
            } = ctx;
            let mut ms = node
                .mobile
                .clone()
                .or(pctx.mobile.clone())
                .unwrap_or_default();
            if ms.platform.trim().is_empty() {
                ms.platform = "ios".into();
            }
            let tools = crate::app_runtime::mobile_tool_bins(&state.config);
            let policy_profile = state
                .supervisor
                .effective_verify_policy_profile(&parent_task_id, &pctx.autonomy_profile);
            let res = crate::app_runtime::mobile_run_verify_with_policy(
                &state.store,
                &parent_task_id,
                &cwd_pb,
                &ms,
                &tools,
                policy_profile,
            )
            .await;
            NodeOutcome {
                node_id: node.id.clone(),
                attempt,
                ok: res.passed,
                cancelled: false,
                infra_busy: res.status == "infra_busy",
                summary: truncate_chars(&res.summary, 1400),
                child_task_id: None,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_registry_registers_all_builtin_node_kinds() {
        let reg = NodeHandlerRegistry::default_registry();
        let mut expected = workstation_domain::graph::EXECUTABLE_NODE_KINDS.to_vec();
        expected.sort_unstable();
        assert_eq!(reg.registered_kinds(), expected);
        assert!(reg.get("gate").is_none());
        assert!(reg.get("agent").is_some());
        assert!(reg.get("command").is_some());
        assert!(reg.get("mobile").is_some());
        assert!(reg.get("unknown").is_none());
    }
}
