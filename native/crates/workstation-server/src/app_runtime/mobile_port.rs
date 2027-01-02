use super::{
    app_err_from_rpc, auth_from_actor, check_remote_verify_commands_app, mobile_boot_device,
    mobile_list_devices, mobile_run_verify_with_policy, mobile_shutdown_device,
};

use crate::types::*;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use workstation_application::{
    ActorContext, AppError, BoxFuture, MobileArtifactResponse, MobileDeviceListResponse,
    MobileRunListResponse, MobileTaskContext, MobileVerifyExecRequest, MobileVerifyExecResult,
    MobileVerifyPayload, MobileVerifyPort,
};
use workstation_domain::MobileVerifySpec;

fn decode_dto<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, AppError> {
    serde_json::from_value(value).map_err(|e| AppError::internal(e.to_string()))
}

pub(super) struct ServerMobileVerifyPort {
    pub(super) roots: Arc<crate::workspace::WorkspaceRootsCache>,
    pub(super) store: crate::store::Store,
    pub(super) home: PathBuf,
    pub(super) tools: workstation_application::MobileToolBins,
}

impl MobileVerifyPort for ServerMobileVerifyPort {
    fn list_devices(
        &self,
        platform: Option<String>,
        include_full: bool,
    ) -> BoxFuture<'_, MobileDeviceListResponse> {
        Box::pin(async move {
            let tools = &self.tools;
            let raw =
                mobile_list_devices(&self.store, platform.as_deref(), tools, include_full).await;
            decode_dto(raw)
        })
    }

    fn list_runs(
        &self,
        task_id: Option<String>,
        limit: i64,
    ) -> BoxFuture<'_, MobileRunListResponse> {
        Box::pin(async move {
            let runs = self.store.list_mobile_runs(task_id, limit).await;
            decode_dto(json!({ "runs": runs }))
        })
    }

    fn read_artifact(&self, path: &str) -> BoxFuture<'_, MobileArtifactResponse> {
        let pstr = path.to_string();
        Box::pin(async move {
            let artifacts_dir = self.store.artifacts_dir();
            tokio::task::spawn_blocking(move || -> RpcResult<MobileArtifactResponse> {
                let base_dir = std::fs::canonicalize(artifacts_dir)
                    .map_err(|_| RpcError::not_found("artifacts dir not found"))?;
                let canon = std::fs::canonicalize(&pstr)
                    .map_err(|_| RpcError::not_found("screenshot artifact not found"))?;
                if !canon.starts_with(&base_dir) {
                    return Err(RpcError::forbidden(
                        "artifact path must be inside workstation-server artifacts dir",
                    ));
                }
                if canon.extension().and_then(|s| s.to_str()) != Some("png") {
                    return Err(RpcError::invalid(
                        "only png screenshot artifacts are served",
                    ));
                }
                let meta = std::fs::metadata(&canon).map_err(RpcError::internal)?;
                if meta.len() > 12 * 1024 * 1024 {
                    return Err(RpcError::invalid("screenshot file exceeds 12MB"));
                }
                use base64::Engine;
                let bytes = std::fs::read(&canon).map_err(RpcError::internal)?;
                let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                Ok(MobileArtifactResponse {
                    path: canon.to_string_lossy().into_owned(),
                    bytes: bytes.len() as u64,
                    base64: b64,
                })
            })
            .await
            .map_err(|e| AppError::internal(e.to_string()))?
            .map_err(app_err_from_rpc)
        })
    }

    fn boot_device(&self, device_key: &str) -> BoxFuture<'_, bool> {
        let dk = device_key.to_string();
        Box::pin(async move {
            let tools = &self.tools;
            mobile_boot_device(&dk, tools)
                .await
                .map_err(app_err_from_rpc)
        })
    }

    fn shutdown_device(&self, device_key: &str) -> BoxFuture<'_, bool> {
        let dk = device_key.to_string();
        Box::pin(async move {
            let tools = &self.tools;
            mobile_shutdown_device(&dk, tools)
                .await
                .map_err(app_err_from_rpc)
        })
    }

    fn get_task_mobile_context(&self, task_id: &str) -> BoxFuture<'_, Option<MobileTaskContext>> {
        let tid = task_id.to_string();
        Box::pin(async move {
            let Some(task) = self.store.get_task(&tid).await.map_err(app_err_from_rpc)? else {
                return Ok(None);
            };
            let mobile_spec = self.store.get_task_mobile_spec(&tid).await;
            Ok(Some(MobileTaskContext {
                task_id: task.id,
                effective_cwd: task.effective_cwd,
                autonomy_profile: task.autonomy_profile,
                mobile_spec,
            }))
        })
    }

    fn resolve_verify_cwd(
        &self,
        explicit_cwd: Option<String>,
        task_effective_cwd: Option<String>,
        actor: &ActorContext,
    ) -> BoxFuture<'_, String> {
        let auth = auth_from_actor(actor);
        Box::pin(async move {
            let cwd_p = if let Some(c) = explicit_cwd
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                crate::workspace::resolve_workspace_root(&self.roots, &self.store, &auth, c)
                    .await
                    .map_err(app_err_from_rpc)?
            } else if let Some(eff_raw) = task_effective_cwd {
                let eff = eff_raw.trim();
                let wt_root = self.home.join("worktrees");
                if let (Ok(canon_eff), Ok(canon_wt)) =
                    (std::fs::canonicalize(eff), std::fs::canonicalize(&wt_root))
                    && canon_eff.starts_with(&canon_wt)
                    && !crate::drivers::has_sensitive_dir_component(&canon_eff)
                {
                    canon_eff
                } else {
                    crate::workspace::resolve_workspace_root(&self.roots, &self.store, &auth, eff)
                        .await
                        .map_err(app_err_from_rpc)?
                }
            } else {
                crate::workspace::resolve_workspace_root(&self.roots, &self.store, &auth, ".")
                    .await
                    .map_err(app_err_from_rpc)?
            };
            Ok(cwd_p.to_string_lossy().into_owned())
        })
    }

    fn validate_mobile_spec(&self, spec: &MobileVerifySpec) -> Result<(), AppError> {
        workstation_application::validate_mobile_spec(spec).map_err(AppError::invalid)
    }

    fn check_remote_build_command(
        &self,
        cmd: &str,
        cwd: &str,
        autonomy_profile: &str,
    ) -> Result<(), AppError> {
        check_remote_verify_commands_app(&[cmd.to_string()], cwd, autonomy_profile)
    }

    fn run_mobile_verify(
        &self,
        req: MobileVerifyExecRequest,
    ) -> BoxFuture<'_, MobileVerifyExecResult> {
        Box::pin(async move {
            let tools = &self.tools;
            let cwd_p = PathBuf::from(&req.cwd);
            let r = mobile_run_verify_with_policy(
                &self.store,
                &req.task_id,
                &cwd_p,
                &req.spec,
                tools,
                &req.policy_profile,
            )
            .await;
            Ok(MobileVerifyExecResult {
                passed: r.passed,
                payload: MobileVerifyPayload::from(&r),
            })
        })
    }

    fn record_mobile_adhoc_done(&self, task_id: &str, passed: bool) -> BoxFuture<'_, ()> {
        let tid = task_id.to_string();
        Box::pin(async move {
            self.store.record_mobile_adhoc_done(&tid, passed).await.ok();
            Ok(())
        })
    }

    fn new_adhoc_task_id(&self) -> String {
        format!("adhoc_{}", &new_id("mvr")[..10])
    }
}
