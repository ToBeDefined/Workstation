use super::app_err_from_rpc;
use crate::{ServerConfig, store::Store};
use std::path::{Path, PathBuf};
use workstation_application::{
    AppError, BoxFuture, CommandOutcome, MobileDeviceLeaseStore, MobileRunPersistence,
    MobileShellRunner, MobileToolBins, PortFuture,
};
use workstation_protocol::{
    DeviceLease, MobileRunEvidence, MobileRunResult, MobileVerifyCompletedEvent,
};

pub struct StoreMobileAdapter {
    pub store: Store,
}

impl MobileDeviceLeaseStore for StoreMobileAdapter {
    fn list_devices(&self) -> PortFuture<'_, Vec<DeviceLease>> {
        let store = self.store.clone();
        Box::pin(async move { store.list_devices().await })
    }

    fn acquire_device<'a>(
        &'a self,
        device_id: &'a str,
        task_id: &'a str,
        ttl_ms: i64,
    ) -> BoxFuture<'a, DeviceLease> {
        let store = self.store.clone();
        let did = device_id.to_string();
        let tid = task_id.to_string();
        Box::pin(async move {
            store
                .acquire_device(&did, &tid, ttl_ms)
                .await
                .map_err(app_err_from_rpc)
        })
    }

    fn release_device<'a>(&'a self, device_id: &'a str, task_id: &'a str) -> BoxFuture<'a, ()> {
        let store = self.store.clone();
        let did = device_id.to_string();
        let tid = task_id.to_string();
        Box::pin(async move {
            store
                .release_device(&did, &tid)
                .await
                .map_err(app_err_from_rpc)
        })
    }

    fn upsert_devices(&self, devices: Vec<DeviceLease>) -> BoxFuture<'_, Vec<DeviceLease>> {
        let store = self.store.clone();
        Box::pin(async move {
            store
                .upsert_devices(devices)
                .await
                .map_err(app_err_from_rpc)
        })
    }
}

impl MobileRunPersistence for StoreMobileAdapter {
    fn artifacts_dir(&self) -> PathBuf {
        self.store.artifacts_dir()
    }

    fn insert_mobile_run<'a>(
        &'a self,
        run: &'a MobileRunResult,
        evidence: &'a MobileRunEvidence,
    ) -> BoxFuture<'a, ()> {
        let store = self.store.clone();
        let id = run.id.clone();
        let task_id = run.task_id.clone();
        let platform = run.platform.clone();
        let device_id = run.device_id.clone();
        let status = run.status.clone();
        let summary = run.summary.clone();
        let evidence = evidence.clone();
        Box::pin(async move {
            let evidence_value =
                serde_json::to_value(&evidence).map_err(|e| AppError::internal(e.to_string()))?;
            store
                .insert_mobile_run(
                    &id,
                    &task_id,
                    &platform,
                    &device_id,
                    &status,
                    &summary,
                    &evidence_value,
                )
                .await
                .map_err(app_err_from_rpc)
        })
    }

    fn append_mobile_event<'a>(
        &'a self,
        task_id: Option<String>,
        run_id: Option<String>,
        kind: &'a str,
        payload: MobileVerifyCompletedEvent,
    ) -> BoxFuture<'a, ()> {
        let store = self.store.clone();
        let kind = kind.to_string();
        Box::pin(async move {
            let payload_value =
                serde_json::to_value(&payload).map_err(|e| AppError::internal(e.to_string()))?;
            store
                .record_domain_event(task_id, run_id, &kind, payload_value)
                .await
                .map(|_| ())
                .map_err(app_err_from_rpc)
        })
    }
}

pub struct VerifyMobileShellRunner;

impl MobileShellRunner for VerifyMobileShellRunner {
    fn run_shell_with_policy<'a>(
        &'a self,
        command: &'a str,
        cwd: &'a Path,
        timeout_ms: u64,
        autonomy_profile: &'a str,
    ) -> PortFuture<'a, CommandOutcome> {
        Box::pin(crate::verify::run_shell_capture_with_policy(
            command,
            cwd,
            timeout_ms,
            None,
            autonomy_profile,
        ))
    }
}

pub fn mobile_tool_bins(cfg: &ServerConfig) -> MobileToolBins {
    MobileToolBins {
        baguette: cfg.baguette_bin.clone(),
        xcrun: cfg.xcrun_bin.clone(),
        adb: cfg.adb_bin.clone(),
        emulator: None,
    }
}
