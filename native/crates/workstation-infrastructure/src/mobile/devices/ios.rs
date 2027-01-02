use super::*;

pub(in crate::mobile) async fn ios_screen_size(
    udid: &str,
    tools: &MobileToolBins,
    ctx: &MobileContext,
) -> (f64, f64) {
    let bg = tools.baguette_bin_with(ctx.env.as_ref());
    let (_, out, _, _) = run_tool_with(
        ctx.runner.as_ref(),
        &bg,
        &svec(&["describe-ui", "--udid", udid]),
        15_000,
    )
    .await;
    parse_ios_screen_size_json(&out)
}

async fn is_ios_booted(udid: &str, tools: &MobileToolBins, ctx: &MobileContext) -> bool {
    let sims = list_ios_simulators_with(tools, ctx).await;
    sims.iter().any(|d| {
        d.get("udid").and_then(Value::as_str) == Some(udid)
            && d.get("state").and_then(Value::as_str) == Some("booted")
    })
}

async fn boot_ios_simulator(
    udid: &str,
    tools: &MobileToolBins,
    ctx: &MobileContext,
) -> Result<(), String> {
    let (bc, _, be, _) = run_tool_with(
        ctx.runner.as_ref(),
        &tools.baguette_bin_with(ctx.env.as_ref()),
        &svec(&["boot", "--udid", udid]),
        90_000,
    )
    .await;
    let xcrun = tools.xcrun_bin_with(ctx.env.as_ref());
    if bc != 0 {
        let (sc, _, se, _) = run_tool_with(
            ctx.runner.as_ref(),
            &xcrun,
            &svec(&["simctl", "boot", udid]),
            60_000,
        )
        .await;
        if sc != 0 {
            return Err(format!("模拟器无头启动失败: {} {}", be, se));
        }
    }
    let _ = run_tool_with(
        ctx.runner.as_ref(),
        &xcrun,
        &svec(&["simctl", "bootstatus", udid, "-b"]),
        120_000,
    )
    .await;
    Ok(())
}

pub(super) async fn try_acquire_ios_session(
    store: &dyn MobileDeviceLeaseStore,
    task_id: &str,
    spec: &MobileVerifySpec,
    tools: &MobileToolBins,
    ctx: &MobileContext,
) -> Result<Option<DeviceSession>, String> {
    let sims = list_ios_simulators_with(tools, ctx).await;
    let candidate = if let Some(want) = spec.device_id.as_deref().filter(|s| !s.trim().is_empty()) {
        let found = sims
            .iter()
            .find(|d| {
                d.get("udid").and_then(Value::as_str) == Some(want)
                    || d.get("name").and_then(Value::as_str) == Some(want)
            })
            .cloned();
        if found.is_none() {
            return Err(format!("找不到指定的 iOS 模拟器: {}", want));
        }
        found
    } else {
        let leases = store.list_devices().await;
        let now = ctx.clock.now_epoch_ms();
        let free = |d: &Value| is_lease_free(&leases, &lease_key_for(d), task_id, now);
        // Prefer shutdown sims so we never disturb user's active booted simulators
        let found = sims
            .iter()
            .find(|d| free(d) && d.get("state").and_then(Value::as_str) != Some("booted"))
            .cloned()
            .or_else(|| sims.iter().find(|d| free(d)).cloned());
        if found.is_none() {
            return Err("所有 iOS 模拟器均被其他任务租约占用".into());
        }
        found
    };

    let cand = candidate.unwrap();
    let udid = cand
        .get("udid")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    validate_ios_udid(&udid)?;
    let dkey = format!("ios:{}", udid);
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
            platform: "ios".into(),
            name: cand
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("iPhone")
                .into(),
            state: "leased".into(),
            holder_task_id: Some(task_id.into()),
            lease_expires_at: Some(ctx.clock.now_epoch_ms() + 45 * 60_000),
        }])
        .await;
    let was_booted = is_ios_booted(&udid, tools, ctx).await;
    if !was_booted && let Err(e) = boot_ios_simulator(&udid, tools, ctx).await {
        let _ = store.release_device(&dkey, task_id).await;
        return Err(e);
    }
    let (w, h) = ios_screen_size(&udid, tools, ctx).await;
    Ok(Some(DeviceSession {
        platform: "ios".into(),
        device_key: dkey,
        udid_or_serial: udid,
        screen_w: w,
        screen_h: h,
        booted_by_us: !was_booted,
        child_pgid: 0,
        tools: tools.clone(),
        runner: Arc::clone(&ctx.runner),
    }))
}
