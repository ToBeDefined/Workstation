use super::*;

pub(in crate::mobile) fn parse_ios_simulators_json(out: &str) -> Vec<Value> {
    let Ok(v) = serde_json::from_str::<Value>(out) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    if let Some(map) = v.get("devices").and_then(Value::as_object) {
        let mut runtimes: Vec<String> = map.keys().cloned().collect();
        runtimes.sort();
        for rt in runtimes {
            let pretty_rt = rt
                .rsplit('.')
                .next()
                .unwrap_or(&rt)
                .replace('-', " ")
                .replace("iOS", "iOS ")
                .trim()
                .to_string();
            let pretty_rt = if pretty_rt.starts_with("iOS") {
                pretty_rt
            } else {
                format!("iOS {}", pretty_rt)
            };
            if let Some(arr) = map.get(&rt).and_then(Value::as_array) {
                for d in arr {
                    let name = d.get("name").and_then(Value::as_str).unwrap_or("iPhone");
                    let udid = d.get("udid").and_then(Value::as_str).unwrap_or("");
                    let state = d
                        .get("state")
                        .and_then(Value::as_str)
                        .unwrap_or("Shutdown")
                        .to_lowercase();
                    if udid.is_empty() {
                        continue;
                    }
                    items.push(json!({
                        "id": udid,
                        "udid": udid,
                        "name": name,
                        "platform": "ios",
                        "runtime": pretty_rt,
                        "state": state
                    }));
                }
            }
        }
    }
    items
}

pub(in crate::mobile) fn parse_adb_devices_output(out: &str) -> (Vec<Value>, HashSet<String>) {
    let mut out_items = Vec::new();
    let mut running_serials = HashSet::new();
    for line in out.lines().skip(1) {
        let line = line.trim();
        if line.is_empty() || line.starts_with('*') {
            continue;
        }
        let mut it = line.split_whitespace();
        if let Some(serial) = it.next() {
            let st = it.next().unwrap_or("");
            if st != "device" {
                continue;
            }
            running_serials.insert(serial.to_string());
            out_items.push(json!({
                "id": format!("android:{}", serial),
                "serial": serial,
                "name": serial,
                "platform": "android",
                "runtime": "ADB device",
                "state": "booted"
            }));
        }
    }
    (out_items, running_serials)
}

pub(in crate::mobile) fn parse_emulator_avds_output(
    out: &str,
    running_serials: &HashSet<String>,
) -> Vec<Value> {
    let mut out_items = Vec::new();
    for l in out.lines() {
        let avd = l.trim();
        if avd.is_empty() || avd.contains(' ') || avd.starts_with("INFO") {
            continue;
        }
        if running_serials
            .iter()
            .any(|s| s.contains(&avd.replace(' ', "_")))
        {
            continue;
        }
        out_items.push(json!({
            "id": format!("avd:{}", avd),
            "avdName": avd,
            "name": avd,
            "platform": "android",
            "runtime": "AVD",
            "state": "shutdown"
        }));
    }
    out_items
}

pub(in crate::mobile) fn parse_ios_screen_size_json(out: &str) -> (f64, f64) {
    if let Ok(v) = serde_json::from_str::<Value>(out)
        && let Some(sc) = v.get("screen")
    {
        let w = sc.get("width").and_then(Value::as_f64).unwrap_or(0.0);
        let h = sc.get("height").and_then(Value::as_f64).unwrap_or(0.0);
        if w > 10.0 && h > 10.0 {
            return (w, h);
        }
    }
    (402.0, 874.0)
}

pub(in crate::mobile) fn parse_android_screen_size_output(out: &str) -> (f64, f64) {
    if let Some(pos) = out.find(':') {
        let nums: Vec<f64> = out[pos + 1..]
            .split_whitespace()
            .filter_map(|x| x.parse::<f64>().ok())
            .collect();
        if nums.len() >= 2 {
            return (nums[0], nums[1]);
        }
    }
    (1080.0, 2400.0)
}

pub(in crate::mobile) async fn list_ios_simulators_with(
    tools: &MobileToolBins,
    ctx: &MobileContext,
) -> Vec<Value> {
    let (code, out, _, _) = run_tool_with(
        ctx.runner.as_ref(),
        &tools.xcrun_bin_with(ctx.env.as_ref()),
        &svec(&["simctl", "list", "devices", "available", "-j"]),
        20_000,
    )
    .await;
    if code != 0 {
        return Vec::new();
    }
    parse_ios_simulators_json(&out)
}

pub(in crate::mobile) async fn list_android_targets_with(
    tools: &MobileToolBins,
    ctx: &MobileContext,
) -> Vec<Value> {
    let adb = tools.adb_bin_with(ctx.env.as_ref());
    let emu = tools.emulator_bin_with(ctx.env.as_ref());
    let adb_args = svec(&["devices", "-l"]);
    let emu_args = svec(&["-list-avds"]);
    let ((code, out, _, _), (ec, eout, _, _)) = tokio::join!(
        run_tool_with(ctx.runner.as_ref(), &adb, &adb_args, 10_000),
        run_tool_with(ctx.runner.as_ref(), &emu, &emu_args, 10_000),
    );
    let (mut out_items, running_serials) = if code == 0 {
        parse_adb_devices_output(&out)
    } else {
        (Vec::new(), HashSet::new())
    };
    if ec == 0 {
        out_items.extend(parse_emulator_avds_output(&eout, &running_serials));
    }
    out_items
}

pub async fn list_mobile_devices(
    store: &dyn MobileDeviceLeaseStore,
    platform: Option<&str>,
    tools: &MobileToolBins,
    include_tool_paths: bool,
) -> Value {
    list_mobile_devices_with(
        store,
        platform,
        tools,
        include_tool_paths,
        &MobileContext::system_tools_only(),
    )
    .await
}

pub(in crate::mobile) async fn list_mobile_devices_with(
    store: &dyn MobileDeviceLeaseStore,
    platform: Option<&str>,
    tools: &MobileToolBins,
    include_tool_paths: bool,
    ctx: &MobileContext,
) -> Value {
    let want_ios = platform.map(|p| p != "android").unwrap_or(true);
    let want_android = platform.map(|p| p != "ios").unwrap_or(true);
    let (ios_items, android_items, leases): (Vec<Value>, Vec<Value>, Vec<DeviceLease>) = tokio::join!(
        async {
            if want_ios {
                list_ios_simulators_with(tools, ctx).await
            } else {
                Vec::new()
            }
        },
        async {
            if want_android {
                list_android_targets_with(tools, ctx).await
            } else {
                Vec::new()
            }
        },
        store.list_devices(),
    );
    let mut items = Vec::with_capacity(ios_items.len() + android_items.len());
    items.extend(ios_items);
    items.extend(android_items);
    let now = ctx.clock.now_epoch_ms();
    for it in items.iter_mut() {
        let key = lease_key_for(it);
        it["leaseKey"] = json!(key);
        let lease = leases.iter().find(|l| {
            l.device_id == key && l.lease_expires_at.map(|exp| exp > now).unwrap_or(false)
        });
        if let Some(l) = lease {
            it["leaseState"] = json!("leased");
            it["holderTaskId"] = json!(l.holder_task_id);
        } else {
            it["leaseState"] = json!("free");
        }
    }
    let mut resp = json!({ "devices": items });
    if include_tool_paths && let Some(obj) = resp.as_object_mut() {
        obj.insert(
            "tools".into(),
            json!({
                "baguette": tools.baguette_bin_with(ctx.env.as_ref()),
                "adb": tools.adb_bin_with(ctx.env.as_ref()),
                "xcrun": tools.xcrun_bin_with(ctx.env.as_ref()),
                "emulator": tools.emulator_bin_with(ctx.env.as_ref()),
            }),
        );
    }
    resp
}

pub(in crate::mobile) fn lease_key_for(item: &Value) -> String {
    let plat = item
        .get("platform")
        .and_then(Value::as_str)
        .unwrap_or("ios");
    if plat == "android" {
        if let Some(s) = item.get("serial").and_then(Value::as_str) {
            return format!("android:{}", s);
        }
        if let Some(a) = item.get("avdName").and_then(Value::as_str) {
            return format!("android-avd:{}", a);
        }
        return format!(
            "android:{}",
            item.get("id").and_then(Value::as_str).unwrap_or("")
        );
    }
    format!(
        "ios:{}",
        item.get("udid")
            .or_else(|| item.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("")
    )
}
