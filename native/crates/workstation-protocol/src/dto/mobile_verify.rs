use super::workspace::{MobileRunResult, MobileStepResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileToolPaths {
    pub baguette: String,
    pub adb: String,
    pub xcrun: String,
    pub emulator: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileDeviceInfo {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub runtime: String,
    pub state: String,
    pub lease_key: String,
    pub lease_state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holder_task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub udid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avd_name: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileDeviceListResponse {
    pub devices: Vec<MobileDeviceInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<MobileToolPaths>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileRunEvidence {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<Vec<MobileStepResult>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screenshots: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<i64>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl From<&MobileRunResult> for MobileRunEvidence {
    fn from(r: &MobileRunResult) -> Self {
        Self {
            id: Some(r.id.clone()),
            task_id: Some(r.task_id.clone()),
            platform: Some(r.platform.clone()),
            device_id: Some(r.device_id.clone()),
            status: Some(r.status.clone()),
            passed: Some(r.passed),
            summary: Some(r.summary.clone()),
            steps: Some(r.steps.clone()),
            screenshots: Some(r.screenshots.clone()),
            duration_ms: Some(r.duration_ms),
            created_at: Some(r.created_at),
            extra: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileRunListResponse {
    pub runs: Vec<MobileRunEvidence>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileArtifactResponse {
    pub path: String,
    pub bytes: u64,
    pub base64: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileVerifyPayload {
    pub id: String,
    pub task_id: String,
    pub platform: String,
    pub device_id: String,
    pub status: String,
    pub passed: bool,
    pub summary: String,
    pub steps: Vec<MobileStepResult>,
    pub screenshots: Vec<String>,
    pub duration_ms: i64,
    pub created_at: i64,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl From<&MobileRunResult> for MobileVerifyPayload {
    fn from(r: &MobileRunResult) -> Self {
        Self {
            id: r.id.clone(),
            task_id: r.task_id.clone(),
            platform: r.platform.clone(),
            device_id: r.device_id.clone(),
            status: r.status.clone(),
            passed: r.passed,
            summary: r.summary.clone(),
            steps: r.steps.clone(),
            screenshots: r.screenshots.clone(),
            duration_ms: r.duration_ms,
            created_at: r.created_at,
            extra: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileVerifyCompletedEvent {
    pub run_id: String,
    pub platform: String,
    pub device_id: String,
    pub passed: bool,
    pub status: String,
    pub summary: String,
    pub screenshots: Vec<String>,
    pub step_count: usize,
}
