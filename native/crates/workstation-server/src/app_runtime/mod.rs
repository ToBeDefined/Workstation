use crate::AppState;
use crate::ServerConfig;
use crate::hub::Hub;
use crate::server::ConnAuth;
use crate::store::Store;
use crate::types::*;
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;
use workstation_application::MobileToolBins;
use workstation_application::{
    ActorContext, AppError, BackgroundJob, BackgroundJobPort, EventBroadcaster, GitOpsAppService,
    InstanceGraphAppService, MobileVerifyAppService, SystemOpsAppService, TaskGateAppService,
    TemplateAppService, WorkflowAppService,
};
use workstation_domain::MobileVerifySpec;
use workstation_infrastructure::mobile::{self as infra_mobile, MobileToolBinsExt};
use workstation_infrastructure::{SqliteUnitOfWork, SystemClock};
use workstation_protocol::EventEnvelope;
use workstation_protocol::MobileRunResult;

mod gitops_port;
mod launch_ops;
mod mobile_adapters;
mod mobile_port;
mod system_port;
mod task_gate_port;
mod workflow_port;
mod worktree_ops;

pub use mobile_adapters::*;
pub use workstation_infrastructure::mobile::{
    run_tool as mobile_run_tool, to_value as mobile_to_value,
};

#[cfg(test)]
pub(crate) use launch_ops::doctor_payload;

pub struct HubEventBroadcaster(pub Arc<Hub>);

impl EventBroadcaster for HubEventBroadcaster {
    fn broadcast(&self, ev: &EventEnvelope) {
        self.0.publish_event(ev.clone());
    }
}

pub struct TokioBackgroundJobPort;

impl BackgroundJobPort for TokioBackgroundJobPort {
    fn spawn(&self, _name: &'static str, job: BackgroundJob) {
        tokio::spawn(job);
    }
}

pub struct AppRuntime {
    pub graph: InstanceGraphAppService<SqliteUnitOfWork>,
    pub templates: Arc<TemplateAppService>,
    pub mobile: MobileVerifyAppService,
    pub gitops: GitOpsAppService,
}

impl AppRuntime {
    pub fn new(
        config: &ServerConfig,
        gitlab: &crate::gitlab::GitlabClient,
        roots: Arc<crate::workspace::WorkspaceRootsCache>,
        store: Store,
    ) -> Self {
        let graph = InstanceGraphAppService::new(store.repos.uow.clone(), Arc::new(SystemClock));
        let templates = Arc::new(TemplateAppService::new(store.repos.templates.clone()));
        let jobs: Arc<dyn BackgroundJobPort> = Arc::new(TokioBackgroundJobPort);

        let mobile = MobileVerifyAppService::new(
            Arc::new(mobile_port::ServerMobileVerifyPort {
                store: store.clone(),
                roots: roots.clone(),
                tools: mobile_tool_bins(config),
                home: config.home.clone(),
            }),
            jobs,
        );
        let gitlab = Arc::new(gitlab.clone());
        let gitops = GitOpsAppService::new(Arc::new(gitops_port::ServerGitOpsPort {
            store,
            roots,
            hosts: crate::code_host::default_code_host_registry(gitlab.clone()),
            gitlab,
            home: config.home.clone(),
            allow_hooks: config.git_allow_hooks,
            allow_custom_ssh_command: config.git_allow_custom_ssh_command,
        }));

        Self {
            graph,
            templates,
            mobile,
            gitops,
        }
    }
}

/// These adapters borrow the request's server handle. They cannot be retained
/// by the long-lived runtime or outlive the dispatch that created them.
pub(crate) struct RequestPorts<'a> {
    state: &'a Arc<AppState>,
}

impl<'a> RequestPorts<'a> {
    pub(crate) fn new(state: &'a Arc<AppState>) -> Self {
        Self { state }
    }

    pub(crate) fn system(&self) -> SystemOpsAppService<'_> {
        SystemOpsAppService::new(self)
    }

    pub(crate) fn task_gate(&self) -> TaskGateAppService<'_> {
        TaskGateAppService::new(self)
    }

    pub(crate) fn workflow(&self) -> WorkflowAppService<'_> {
        WorkflowAppService::new(self, self.state.app_runtime.templates.clone())
    }
}

pub(super) fn auth_from_actor(actor: &ActorContext) -> ConnAuth {
    ConnAuth {
        scopes: actor.scopes.clone(),
        full: actor.is_local_full(),
        principal: actor.actor_id.clone(),
        peer: String::new(),
    }
}

pub(crate) fn app_err_from_rpc(e: RpcError) -> AppError {
    AppError::Wire {
        code: e.code,
        domain_code: e.domain_code,
        message: e.message,
        reason_code: e.reason_code,
        retryable: e.retryable,
        http_status: e.http_status,
        details: e.details,
    }
}

pub(super) fn check_remote_verify_commands_app(
    commands: &[String],
    cwd: &str,
    autonomy_profile: &str,
) -> Result<(), AppError> {
    for cmd in commands {
        let (decision, analysis) = workstation_application::policy::evaluate_shell_with_analysis(
            cmd,
            cwd,
            autonomy_profile,
        );
        if !decision.allowed_without_gate || !analysis.parse_ok {
            return Err(AppError::forbidden_with_reason(
                format!(
                    "command '{}' blocked by shell policy on remote session (risk={}): {}",
                    cmd, decision.risk_class, decision.reason
                ),
                "command_policy_denied",
            ));
        }
    }
    Ok(())
}

pub fn mobile_resolve_xcrun_bin(tools: &MobileToolBins) -> String {
    tools.xcrun_bin()
}

pub fn mobile_resolve_adb_bin(tools: &MobileToolBins) -> String {
    tools.adb_bin()
}

pub async fn mobile_list_devices(
    store: &Store,
    platform: Option<&str>,
    tools: &MobileToolBins,
    include_host_details: bool,
) -> Value {
    let adapter = StoreMobileAdapter {
        store: store.clone(),
    };
    infra_mobile::list_mobile_devices(&adapter, platform, tools, include_host_details).await
}

pub async fn mobile_boot_device(device_key: &str, tools: &MobileToolBins) -> RpcResult<bool> {
    infra_mobile::boot_mobile_device(device_key, tools)
        .await
        .map_err(Into::into)
}

pub async fn mobile_shutdown_device(device_key: &str, tools: &MobileToolBins) -> RpcResult<bool> {
    infra_mobile::shutdown_mobile_device(device_key, tools)
        .await
        .map_err(Into::into)
}

pub async fn mobile_run_verify(
    store: &Store,
    task_id: &str,
    cwd: &Path,
    spec: &MobileVerifySpec,
    tools: &MobileToolBins,
) -> MobileRunResult {
    let adapter = StoreMobileAdapter {
        store: store.clone(),
    };
    infra_mobile::run_mobile_verify(
        &adapter,
        Arc::new(VerifyMobileShellRunner),
        task_id,
        cwd,
        spec,
        tools,
    )
    .await
}

pub async fn mobile_run_verify_with_policy(
    store: &Store,
    task_id: &str,
    cwd: &Path,
    spec: &MobileVerifySpec,
    tools: &MobileToolBins,
    autonomy_profile: &str,
) -> MobileRunResult {
    let adapter = StoreMobileAdapter {
        store: store.clone(),
    };
    infra_mobile::run_mobile_verify_with_policy(
        &adapter,
        Arc::new(VerifyMobileShellRunner),
        task_id,
        cwd,
        spec,
        tools,
        autonomy_profile,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn runtime_shares_repositories_without_retaining_server_state() {
        let (_dir, state) = AppState::for_test().await;
        let store = state.store.clone();
        assert!(Arc::ptr_eq(&store.repos, &state.store.repos));
        let runtime = state.app_runtime.clone();
        let handle = Arc::downgrade(&state);
        drop(state);
        assert!(handle.upgrade().is_none());
        let result = runtime.mobile.runs(None, 10).await.unwrap();
        assert_eq!(result["runs"], serde_json::json!([]));
    }
}
