use super::*;

async fn is_android_booted(serial: &str, tools: &MobileToolBins, ctx: &MobileContext) -> bool {
    let adb = tools.adb_bin_with(ctx.env.as_ref());
    let (c, out, _, _) = run_tool_with(
        ctx.runner.as_ref(),
        &adb,
        &svec(&["-s", serial, "shell", "getprop", "sys.boot_completed"]),
        10_000,
    )
    .await;
    c == 0 && out.trim() == "1"
}

pub(in crate::mobile) async fn free_emulator_port(
    tools: &MobileToolBins,
    ctx: &MobileContext,
) -> u16 {
    let adb = tools.adb_bin_with(ctx.env.as_ref());
    let (code, out, _, _) =
        run_tool_with(ctx.runner.as_ref(), &adb, &svec(&["devices"]), 5_000).await;
    if code != 0 {
        return 5560;
    }
    let mut occupied = HashSet::new();
    for line in out.lines().skip(1) {
        let line = line.trim();
        if line.is_empty() || line.starts_with('*') {
            continue;
        }
        if let Some(serial) = line.split_whitespace().next()
            && let Some(port_str) = serial.strip_prefix("emulator-")
            && let Ok(port) = port_str.parse::<u16>()
        {
            occupied.insert(port);
        }
    }
    for port in (5560u16..5660).step_by(2) {
        if !occupied.contains(&port) {
            return port;
        }
    }
    5680
}

pub(in crate::mobile) fn select_android_target(
    targets: &[Value],
    leases: &[DeviceLease],
    task_id: &str,
    spec: &MobileVerifySpec,
    now_epoch_ms: i64,
) -> Result<(Option<String>, Option<String>), String> {
    if let Some(raw_dev) = spec
        .device_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Some(s) = raw_dev.strip_prefix("android:") {
            validate_android_serial(s)?;
        } else if let Some(a) = raw_dev.strip_prefix("avd:") {
            validate_android_avd(a)?;
        } else {
            validate_android_serial(raw_dev)?;
        }
    }
    if let Some(raw_avd) = spec
        .avd_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let a = raw_avd.strip_prefix("avd:").unwrap_or(raw_avd);
        validate_android_avd(a)?;
    }

    if let Some(want) = spec
        .device_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            spec.avd_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
    {
        if let Some(s) = want.strip_prefix("android:") {
            validate_android_serial(s)?;
            if !targets
                .iter()
                .any(|t| t.get("serial").and_then(Value::as_str) == Some(s))
            {
                return Err(format!("找不到指定的 Android 设备: {}", want));
            }
            return Ok((Some(s.to_string()), None));
        }
        if let Some(a) = want.strip_prefix("avd:") {
            validate_android_avd(a)?;
            if !targets
                .iter()
                .any(|t| t.get("avdName").and_then(Value::as_str) == Some(a))
            {
                return Err(format!("找不到指定的 Android AVD: {}", want));
            }
            return Ok((None, Some(a.to_string())));
        }
        if targets
            .iter()
            .any(|t| t.get("serial").and_then(Value::as_str) == Some(want))
        {
            validate_android_serial(want)?;
            return Ok((Some(want.to_string()), None));
        }
        if targets
            .iter()
            .any(|t| t.get("avdName").and_then(Value::as_str) == Some(want))
        {
            validate_android_avd(want)?;
            return Ok((None, Some(want.to_string())));
        }
        return Err(format!("找不到指定的 Android 设备或 AVD: {}", want));
    }

    // Prefer already running free emulator/device, else first AVD (headless boot)
    for t in targets.iter().filter(|t| t.get("serial").is_some()) {
        let k = lease_key_for(t);
        let serial = t.get("serial").and_then(Value::as_str).unwrap_or("");
        if is_lease_free(leases, &k, task_id, now_epoch_ms)
            && validate_android_serial(serial).is_ok()
        {
            return Ok((Some(serial.to_string()), None));
        }
    }
    for t in targets.iter().filter(|t| t.get("avdName").is_some()) {
        let k = lease_key_for(t);
        let avd = t.get("avdName").and_then(Value::as_str).unwrap_or("");
        if is_lease_free(leases, &k, task_id, now_epoch_ms) && validate_android_avd(avd).is_ok() {
            return Ok((None, Some(avd.to_string())));
        }
    }
    Ok((None, None))
}

async fn acquire_android_serial_session(
    store: &dyn MobileDeviceLeaseStore,
    task_id: &str,
    serial: String,
    tools: &MobileToolBins,
    ctx: &MobileContext,
) -> Result<Option<DeviceSession>, String> {
    let dkey = format!("android:{}", serial);
    if store
        .acquire_device(&dkey, task_id, 45 * 60_000)
        .await
        .is_err()
    {
        return Ok(None);
    }
    let _ = store
        .upsert_devices(vec![DeviceLease {
            device_id: dkey.clone(),
            platform: "android".into(),
            name: serial.clone(),
            state: "leased".into(),
            holder_task_id: Some(task_id.into()),
            lease_expires_at: Some(ctx.clock.now_epoch_ms() + 45 * 60_000),
        }])
        .await;
    let was_booted = is_android_booted(&serial, tools, ctx).await;
    if !was_booted {
        let _ = run_tool_with(
            ctx.runner.as_ref(),
            &tools.adb_bin_with(ctx.env.as_ref()),
            &svec(&["-s", &serial, "wait-for-device"]),
            60_000,
        )
        .await;
        if !wait_android_boot(&serial, 90_000, tools, ctx).await {
            let _ = store.release_device(&dkey, task_id).await;
            return Err(format!(
                "Android 设备 {} 未能进入 boot_completed 状态",
                serial
            ));
        }
    }
    let (w, h) = android_screen_size(&serial, tools, ctx).await;
    Ok(Some(DeviceSession {
        platform: "android".into(),
        device_key: dkey,
        udid_or_serial: serial,
        screen_w: w,
        screen_h: h,
        booted_by_us: !was_booted,
        child_pgid: 0,
        tools: tools.clone(),
        runner: Arc::clone(&ctx.runner),
    }))
}

async fn acquire_android_avd_session(
    store: &dyn MobileDeviceLeaseStore,
    task_id: &str,
    avd: String,
    tools: &MobileToolBins,
    ctx: &MobileContext,
) -> Result<Option<DeviceSession>, String> {
    let dkey = format!("android-avd:{}", avd);
    if store
        .acquire_device(&dkey, task_id, 45 * 60_000)
        .await
        .is_err()
    {
        return Ok(None);
    }
    let _ = store
        .upsert_devices(vec![DeviceLease {
            device_id: dkey.clone(),
            platform: "android".into(),
            name: avd.clone(),
            state: "leased".into(),
            holder_task_id: Some(task_id.into()),
            lease_expires_at: Some(ctx.clock.now_epoch_ms() + 45 * 60_000),
        }])
        .await;
    let port = free_emulator_port(tools, ctx).await;
    let serial = format!("emulator-{}", port);
    let emu = tools.emulator_bin_with(ctx.env.as_ref());
    let port_str = port.to_string();
    let emu_args = svec(&[
        "-avd",
        &avd,
        "-port",
        &port_str,
        "-no-window",
        "-no-audio",
        "-no-boot-anim",
        "-no-snapshot-save",
    ]);
    match ctx.runner.spawn_background(&emu, &emu_args) {
        Ok(pid) => {
            if wait_android_boot(&serial, 150_000, tools, ctx).await {
                let (w, h) = android_screen_size(&serial, tools, ctx).await;
                Ok(Some(DeviceSession {
                    platform: "android".into(),
                    device_key: dkey,
                    udid_or_serial: serial,
                    screen_w: w,
                    screen_h: h,
                    booted_by_us: true,
                    child_pgid: pid,
                    tools: tools.clone(),
                    runner: Arc::clone(&ctx.runner),
                }))
            } else {
                ctx.runner.kill_process_group(pid, true);
                let _ = store.release_device(&dkey, task_id).await;
                Err(format!("无头模拟器 AVD {} 启动超时 (150s)", avd))
            }
        }
        Err(e) => {
            let _ = store.release_device(&dkey, task_id).await;
            Err(format!("无法启动 Android emulator 二进制 ({}): {}", emu, e))
        }
    }
}

pub(super) async fn try_acquire_android_session(
    store: &dyn MobileDeviceLeaseStore,
    task_id: &str,
    spec: &MobileVerifySpec,
    tools: &MobileToolBins,
    ctx: &MobileContext,
) -> Result<Option<DeviceSession>, String> {
    let targets = list_android_targets_with(tools, ctx).await;
    let leases = store.list_devices().await;
    let now = ctx.clock.now_epoch_ms();
    let (chosen_serial, chosen_avd) = select_android_target(&targets, &leases, task_id, spec, now)?;
    if let Some(serial) = chosen_serial {
        acquire_android_serial_session(store, task_id, serial, tools, ctx).await
    } else if let Some(avd) = chosen_avd {
        acquire_android_avd_session(store, task_id, avd, tools, ctx).await
    } else {
        Err("未找到可用 Android 设备或 AVD（或全部被租约占用）".into())
    }
}

async fn wait_android_boot(
    serial: &str,
    timeout_ms: u64,
    tools: &MobileToolBins,
    ctx: &MobileContext,
) -> bool {
    let adb = tools.adb_bin_with(ctx.env.as_ref());
    let _ = run_tool_with(
        ctx.runner.as_ref(),
        &adb,
        &svec(&["-s", serial, "wait-for-device"]),
        timeout_ms.min(60_000),
    )
    .await;
    let deadline = ctx.clock.deadline_after(timeout_ms);
    while !ctx.clock.is_past_deadline(deadline) {
        if is_android_booted(serial, tools, ctx).await {
            return true;
        }
        ctx.clock.sleep(Duration::from_millis(800)).await;
    }
    false
}

async fn android_screen_size(
    serial: &str,
    tools: &MobileToolBins,
    ctx: &MobileContext,
) -> (f64, f64) {
    let (_, out, _, _) = run_tool_with(
        ctx.runner.as_ref(),
        &tools.adb_bin_with(ctx.env.as_ref()),
        &svec(&["-s", serial, "shell", "wm", "size"]),
        8_000,
    )
    .await;
    parse_android_screen_size_output(&out)
}
