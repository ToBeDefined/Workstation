use super::VerifyStepOutcome;
use crate::AppState;
use crate::drivers::DriverHandle;
use crate::types::*;
use crate::verify::VerificationRunResult;
use serde_json::{Value, json};
use std::sync::Arc;
use workstation_domain::TaskStatus;

pub(super) async fn run_if_needed(
    state: &Arc<AppState>,
    task: &TaskRecord,
    rt: &Arc<crate::supervisor::TaskRuntime>,
    eff_cwd: &str,
    attempt: i64,
    ver: &mut VerificationRunResult,
    handle: DriverHandle,
) -> Result<DriverHandle, VerifyStepOutcome> {
    let task_id = &task.id;
    if (ver.status == "passed" || ver.status == "none_configured")
        && task.mode != "session"
        && let Some(m_spec) = state.store.get_task_mobile_spec(task_id).await
    {
        state
            .store
            .record_task_event(
                task_id,
                None,
                "mobile_verify_started",
                json!({ "platform": m_spec.platform, "attempt": attempt }),
            )
            .await;
        let tools = crate::app_runtime::mobile_tool_bins(&state.config);
        let m_res = crate::app_runtime::mobile_run_verify(
            &state.store,
            task_id,
            std::path::Path::new(&eff_cwd),
            &m_spec,
            &tools,
        )
        .await;
        if m_res.status == "infra_busy" {
            state
                .store
                .create_gate(
                    Some(task_id.clone()),
                    "device_busy",
                    "移动设备/模拟器正被占用",
                    &m_res.summary,
                    "medium",
                    &json!({ "kind": "device_busy" }),
                    vec![
                        GateChoice {
                            id: "retry_pool".into(),
                            label: "重试验证".into(),
                            rule_prefixes: Vec::new(),
                        },
                        GateChoice {
                            id: "abort".into(),
                            label: "终止任务".into(),
                            rule_prefixes: Vec::new(),
                        },
                    ],
                    Some("retry_pool".into()),
                    json!({}),
                    None,
                )
                .await
                .ok();
            state
                .store
                .transition_task_status_with_patch(
                    task_id,
                    TaskStatus::Stagnated,
                    json!({ "activeRunId": Value::Null }),
                    None,
                )
                .await
                .ok();
            state.hub.publish_push(
                "overview",
                json!({ "reason": "device_busy", "taskId": task_id }),
            );
            *rt.driver.lock().await = Some(handle);
            return Err(VerifyStepOutcome::ExitLoop);
        }
        ver.summary = format!("{}\n\n[移动端验证] {}", ver.summary, m_res.summary);
        if let Some(obj) = ver.log_digest.as_object_mut() {
            obj.insert("mobile".into(), crate::app_runtime::mobile_to_value(&m_res));
            if !m_res.screenshots.is_empty() {
                obj.insert("mobileScreenshots".into(), json!(m_res.screenshots));
            }
        }
        if m_res.passed {
            ver.status = "passed".into();
        } else {
            ver.status = "failed".into();
            ver.signature_hash =
                sha256_hex(format!("mobile:{}:{}", m_res.platform, m_res.summary).as_bytes());
        }
    }
    Ok(handle)
}
