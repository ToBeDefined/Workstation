use super::*;

/// Bounded timeout for device discovery probes (`xcrun simctl`, `adb`) used by
/// `workstation.resources` / `device.list`. Kept well below the 10s desktop
/// `--self-test` RPC timeout so cold simulator daemons degrade gracefully
/// instead of timing out the RPC.
pub const DEVICE_PROBE_TIMEOUT_MS: u64 = 3_000;

fn parse_ios_simulators(stdout: &str) -> Vec<DeviceLease> {
    let mut devices = Vec::new();
    if stdout.trim().is_empty() {
        return devices;
    }
    if let Ok(v) = serde_json::from_str::<Value>(stdout)
        && let Some(map) = v.get("devices").and_then(Value::as_object)
    {
        for (runtime, list) in map {
            if !runtime.contains("iOS") {
                continue;
            }
            if let Some(arr) = list.as_array() {
                for d in arr {
                    let is_avail = d
                        .get("isAvailable")
                        .and_then(Value::as_bool)
                        .unwrap_or(true);
                    if !is_avail {
                        continue;
                    }
                    if let Some(udid) = d.get("udid").and_then(Value::as_str) {
                        devices.push(DeviceLease {
                            device_id: udid.to_string(),
                            platform: "ios".into(),
                            name: d
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("iOS Simulator")
                                .to_string(),
                            state: "idle".into(),
                            holder_task_id: None,
                            lease_expires_at: None,
                        });
                    }
                }
            }
        }
    }
    devices
}

fn parse_adb_devices(stdout: &str) -> Vec<DeviceLease> {
    let mut devices = Vec::new();
    for line in stdout.lines().skip(1) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 2 && parts[1] == "device" {
            devices.push(DeviceLease {
                device_id: format!("adb:{}", parts[0]),
                platform: "android".into(),
                name: format!("Android ({})", parts[0]),
                state: "idle".into(),
                holder_task_id: None,
                lease_expires_at: None,
            });
        }
    }
    devices
}

pub(crate) async fn discover_devices_with_tools(
    store: &Store,
    tools: &workstation_application::MobileToolBins,
    timeout_ms: u64,
) -> Vec<DeviceLease> {
    let xcrun_bin = crate::app_runtime::mobile_resolve_xcrun_bin(tools);
    let adb_bin = crate::app_runtime::mobile_resolve_adb_bin(tools);
    let sim_args: Vec<String> = ["simctl", "list", "devices", "available", "-j"]
        .into_iter()
        .map(String::from)
        .collect();
    let adb_args = vec!["devices".to_string()];

    let (
        (sim_code, sim_out, _sim_err, sim_timed_out),
        (adb_code, adb_out, _adb_err, adb_timed_out),
    ) = tokio::join!(
        crate::app_runtime::mobile_run_tool(&xcrun_bin, &sim_args, timeout_ms),
        crate::app_runtime::mobile_run_tool(&adb_bin, &adb_args, timeout_ms),
    );

    let mut devices = Vec::new();
    if sim_timed_out {
        eprintln!(
            "workstation: iOS simulator probe ({xcrun_bin} simctl) timed out after {timeout_ms}ms; degrading gracefully"
        );
    } else if sim_code == 0 {
        devices.extend(parse_ios_simulators(&sim_out));
    }

    if adb_timed_out {
        eprintln!(
            "workstation: Android device probe ({adb_bin} devices) timed out after {timeout_ms}ms; degrading gracefully"
        );
    } else if adb_code == 0 {
        devices.extend(parse_adb_devices(&adb_out));
    }

    if devices.is_empty() {
        return store.list_devices().await;
    }
    store.upsert_devices(devices).await.unwrap_or_default()
}
