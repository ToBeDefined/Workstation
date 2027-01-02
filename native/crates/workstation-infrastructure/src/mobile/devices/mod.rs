use super::MobileVerifySpec;
use super::ports::{MobileContext, run_tool_with};
use super::tools::{
    MobileToolBinsExt, svec, validate_android_avd, validate_android_serial, validate_ios_udid,
};
use workstation_application::AppError;
use workstation_application::ports::{MobileCommandRunner, MobileDeviceLeaseStore, MobileToolBins};
use workstation_protocol::DeviceLease;

fn invalid_err(msg: impl Into<String>) -> AppError {
    AppError::Infra {
        code: "INVALID_INPUT".into(),
        message: msg.into(),
        retryable: false,
    }
}

fn upstream_err(msg: impl Into<String>) -> AppError {
    AppError::Infra {
        code: "UPSTREAM_ERROR".into(),
        message: msg.into(),
        retryable: false,
    }
}
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

mod android;
mod ios;
mod probe;

#[cfg(test)]
pub(in crate::mobile) use android::free_emulator_port;
pub(in crate::mobile) use ios::ios_screen_size;
pub use probe::list_mobile_devices;
pub(in crate::mobile) use probe::{
    lease_key_for, list_android_targets_with, list_ios_simulators_with,
    parse_android_screen_size_output, parse_ios_screen_size_json,
};

#[cfg(test)]
pub(in crate::mobile) use probe::{
    parse_adb_devices_output, parse_emulator_avds_output, parse_ios_simulators_json,
};

use android::try_acquire_android_session;
use ios::try_acquire_ios_session;

pub(super) struct DeviceSession {
    pub(super) platform: String,
    pub(super) device_key: String,
    pub(super) udid_or_serial: String,
    pub(super) screen_w: f64,
    pub(super) screen_h: f64,
    pub(super) booted_by_us: bool,
    pub(super) child_pgid: i32,
    pub(super) tools: MobileToolBins,
    pub(super) runner: Arc<dyn MobileCommandRunner>,
}

impl Drop for DeviceSession {
    fn drop(&mut self) {
        if self.child_pgid > 0 {
            self.runner.kill_process_group(self.child_pgid, true);
            self.child_pgid = 0;
        }
    }
}

fn is_lease_free(leases: &[DeviceLease], key: &str, task_id: &str, now_epoch_ms: i64) -> bool {
    !leases.iter().any(|l| {
        l.device_id == key
            && l.holder_task_id.as_deref() != Some(task_id)
            && l.lease_expires_at
                .map(|e| e > now_epoch_ms)
                .unwrap_or(false)
    })
}

pub(super) async fn acquire_session_with(
    store: &dyn MobileDeviceLeaseStore,
    task_id: &str,
    spec: &MobileVerifySpec,
    tools: &MobileToolBins,
    ctx: &MobileContext,
) -> Result<DeviceSession, String> {
    let platform = if spec.platform.starts_with("android") {
        "android"
    } else {
        "ios"
    };
    let deadline = ctx
        .clock
        .deadline_after(spec.lease_wait_ms.unwrap_or(20_000));
    loop {
        let attempt = match platform {
            "ios" => try_acquire_ios_session(store, task_id, spec, tools, ctx).await?,
            _ => try_acquire_android_session(store, task_id, spec, tools, ctx).await?,
        };
        if let Some(sess) = attempt {
            return Ok(sess);
        }
        if ctx.clock.is_past_deadline(deadline) {
            return Err("设备租约等待超时（其他任务正在使用模拟器）".into());
        }
        ctx.clock.sleep(Duration::from_secs(1)).await;
    }
}

pub(super) async fn cleanup_session(
    store: &dyn MobileDeviceLeaseStore,
    task_id: &str,
    sess: &mut DeviceSession,
    shutdown_after: bool,
    ctx: &MobileContext,
) {
    let _ = store.release_device(&sess.device_key, task_id).await;
    let _ = store
        .upsert_devices(vec![DeviceLease {
            device_id: sess.device_key.clone(),
            platform: sess.platform.clone(),
            name: sess.udid_or_serial.clone(),
            state: "idle".into(),
            holder_task_id: None,
            lease_expires_at: None,
        }])
        .await;
    if sess.booted_by_us && shutdown_after {
        if sess.platform == "ios" {
            let _ = run_tool_with(
                ctx.runner.as_ref(),
                &sess.tools.xcrun_bin_with(ctx.env.as_ref()),
                &svec(&["simctl", "shutdown", &sess.udid_or_serial]),
                30_000,
            )
            .await;
        } else {
            let _ = run_tool_with(
                ctx.runner.as_ref(),
                &sess.tools.adb_bin_with(ctx.env.as_ref()),
                &svec(&["-s", &sess.udid_or_serial, "emu", "kill"]),
                10_000,
            )
            .await;
        }
        if sess.child_pgid > 0 {
            ctx.runner.kill_process_group(sess.child_pgid, false);
            sess.child_pgid = 0;
        }
    } else if sess.child_pgid > 0 {
        // Leave emulator process alive (caller requested shutdown_after=false)
        sess.child_pgid = 0;
    }
}

pub async fn shutdown_mobile_device(
    device_key: &str,
    tools: &MobileToolBins,
) -> Result<bool, AppError> {
    shutdown_mobile_device_with(device_key, tools, &MobileContext::system_tools_only()).await
}

pub(super) async fn shutdown_mobile_device_with(
    device_key: &str,
    tools: &MobileToolBins,
    ctx: &MobileContext,
) -> Result<bool, AppError> {
    if let Some(udid) = device_key.strip_prefix("ios:") {
        validate_ios_udid(udid).map_err(invalid_err)?;
        let (c, _, e, _) = run_tool_with(
            ctx.runner.as_ref(),
            &tools.xcrun_bin_with(ctx.env.as_ref()),
            &svec(&["simctl", "shutdown", udid]),
            30_000,
        )
        .await;
        if c != 0 {
            return Err(upstream_err(format!("simctl shutdown failed: {}", e)));
        }
        Ok(true)
    } else if let Some(avd) = device_key.strip_prefix("android-avd:") {
        validate_android_avd(avd).map_err(invalid_err)?;
        Err(invalid_err(
            "shut down Android emulator by its serial (android:emulator-XXXX)",
        ))
    } else if let Some(serial) = device_key.strip_prefix("android:") {
        validate_android_serial(serial).map_err(invalid_err)?;
        let adb = tools.adb_bin_with(ctx.env.as_ref());
        let (c, _, _e, _) = run_tool_with(
            ctx.runner.as_ref(),
            &adb,
            &svec(&["-s", serial, "emu", "kill"]),
            15_000,
        )
        .await;
        if c != 0 {
            let _ = run_tool_with(
                ctx.runner.as_ref(),
                &adb,
                &svec(&["-s", serial, "reboot", "-p"]),
                15_000,
            )
            .await;
        }
        Ok(true)
    } else {
        Err(invalid_err(
            "invalid deviceKey (expected ios:<udid> or android:<serial>)",
        ))
    }
}

pub async fn boot_mobile_device(
    device_key: &str,
    tools: &MobileToolBins,
) -> Result<bool, AppError> {
    boot_mobile_device_with(device_key, tools, &MobileContext::system_tools_only()).await
}

pub(super) async fn boot_mobile_device_with(
    device_key: &str,
    tools: &MobileToolBins,
    ctx: &MobileContext,
) -> Result<bool, AppError> {
    if let Some(udid) = device_key.strip_prefix("ios:") {
        validate_ios_udid(udid).map_err(invalid_err)?;
        let (c, _, e, _) = run_tool_with(
            ctx.runner.as_ref(),
            &tools.baguette_bin_with(ctx.env.as_ref()),
            &svec(&["boot", "--udid", udid]),
            90_000,
        )
        .await;
        let xcrun = tools.xcrun_bin_with(ctx.env.as_ref());
        if c != 0 {
            let _ = run_tool_with(
                ctx.runner.as_ref(),
                &xcrun,
                &svec(&["simctl", "boot", udid]),
                60_000,
            )
            .await;
        }
        let (bc, _, be, _) = run_tool_with(
            ctx.runner.as_ref(),
            &xcrun,
            &svec(&["simctl", "bootstatus", udid, "-b"]),
            120_000,
        )
        .await;
        if bc != 0 {
            return Err(upstream_err(format!("bootstatus failed: {} {}", e, be)));
        }
        Ok(true)
    } else {
        Err(invalid_err(
            "boot via task verification for Android AVDs (or start emulator)",
        ))
    }
}

#[cfg(test)]
mod tests;

#[cfg(all(test, unix))]
mod unix_tests;
