use super::autonomy_rank;
use crate::error::AppError;
use crate::policy::ActorContext;
use crate::ports::{
    BackgroundJobPort, MobileVerifyExecRequest, MobileVerifyPort, MobileVerifyRequest,
};
use crate::security_policy::reject_remote_mobile_build_override;
use serde_json::{Value, json};
use std::sync::Arc;

macro_rules! encode_response {
    ($value:expr $(,)?) => {
        serde_json::to_value(&$value)
            .map_err(|e| AppError::internal(format!("mobile response serialize failed: {}", e)))
    };
}

pub struct MobileVerifyAppService {
    port: Arc<dyn MobileVerifyPort>,
    jobs: Arc<dyn BackgroundJobPort>,
}

impl MobileVerifyAppService {
    pub fn new(port: Arc<dyn MobileVerifyPort>, jobs: Arc<dyn BackgroundJobPort>) -> Self {
        Self { port, jobs }
    }

    pub async fn devices(
        &self,
        platform: Option<String>,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        let res = self
            .port
            .list_devices(platform, actor.is_local_full())
            .await?;
        encode_response!(res)
    }

    pub async fn runs(&self, task_id: Option<String>, limit: i64) -> Result<Value, AppError> {
        let res = self.port.list_runs(task_id, limit).await?;
        encode_response!(res)
    }

    pub async fn artifact(&self, path: &str) -> Result<Value, AppError> {
        let res = self.port.read_artifact(path).await?;
        encode_response!(res)
    }

    pub async fn boot(&self, device_key: &str) -> Result<Value, AppError> {
        let ok = self.port.boot_device(device_key).await?;
        Ok(json!({ "ok": ok }))
    }

    pub async fn shutdown(&self, device_key: &str) -> Result<Value, AppError> {
        let ok = self.port.shutdown_device(device_key).await?;
        Ok(json!({ "ok": ok }))
    }

    pub async fn verify(
        &self,
        req: MobileVerifyRequest,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        let mut task_ctx = None;
        if let Some(tid) = &req.task_id {
            let ctx = self.port.get_task_mobile_context(tid).await?;
            if ctx.is_none() {
                return Err(AppError::not_found("task not found"));
            }
            task_ctx = ctx;
        }
        let inline_spec = req.inline_spec.is_some();
        let m_spec = if let Some(spec) = req.inline_spec {
            spec
        } else if let Some(ctx) = task_ctx.as_ref() {
            if let Some(ms) = ctx.mobile_spec.clone() {
                ms
            } else {
                return Err(AppError::invalid(
                    "no mobileSpec on task and no spec param provided",
                ));
            }
        } else {
            return Err(AppError::invalid("either taskId or spec is required"));
        };
        self.port.validate_mobile_spec(&m_spec)?;
        if inline_spec {
            reject_remote_mobile_build_override(actor, &m_spec)?;
        }
        let cwd_str = self
            .port
            .resolve_verify_cwd(
                req.explicit_cwd,
                task_ctx.as_ref().map(|t| t.effective_cwd.clone()),
                actor,
            )
            .await?;
        let task_profile = task_ctx
            .as_ref()
            .map(|t| t.autonomy_profile.as_str())
            .unwrap_or("A2");
        if !inline_spec
            && actor.is_remote()
            && let Some(bc) = m_spec
                .build_command
                .as_deref()
                .filter(|s| !s.trim().is_empty())
        {
            self.port
                .check_remote_build_command(bc, &cwd_str, task_profile)?;
        }
        let policy_profile = if actor.is_local_full() && autonomy_rank(task_profile) < 3 {
            "A3".to_string()
        } else {
            task_profile.to_string()
        };
        let run_task_id = req.task_id.unwrap_or_else(|| self.port.new_adhoc_task_id());
        let exec_req = MobileVerifyExecRequest {
            task_id: run_task_id.clone(),
            cwd: cwd_str,
            spec: m_spec,
            policy_profile,
        };
        if req.background {
            let port = self.port.clone();
            let bg_tid = run_task_id.clone();
            self.jobs.spawn(
                "mobile.verify",
                Box::pin(async move {
                    if let Ok(res) = port.run_mobile_verify(exec_req).await {
                        let _ = port.record_mobile_adhoc_done(&bg_tid, res.passed).await;
                    }
                }),
            );
            Ok(json!({ "started": true, "taskId": run_task_id }))
        } else {
            let res = self.port.run_mobile_verify(exec_req).await?;
            encode_response!(res.payload)
        }
    }
}
