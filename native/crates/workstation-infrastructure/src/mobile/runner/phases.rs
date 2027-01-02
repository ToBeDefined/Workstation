use super::super::build::{
    build_android_apk, build_ios_app, read_ios_bundle_id, resolve_confined_mobile_artifact_path,
};
use super::super::devices::DeviceSession;
use super::super::ports::{MobileContext, run_tool_with};
use super::super::tools::{
    MobileToolBinsExt, shell_quote, svec, validate_android_activity, validate_android_package_name,
    validate_bundle_id, validate_no_leading_dash,
};
use super::{MobileStepResult, MobileVerifySpec, RunState, exec_step};
use std::path::Path;
use std::time::Duration;
use workstation_domain::model::truncate_chars;

pub(super) async fn run_build_phase(
    cwd: &Path,
    art_dir: &Path,
    sess: &DeviceSession,
    spec: &mut MobileVerifySpec,
    autonomy_profile: &str,
    state: &mut RunState,
    ctx: &MobileContext,
) {
    if spec.skip_build.unwrap_or(false) {
        return;
    }
    let build_start = ctx.clock.now_monotonic_ms();
    if let Some(bc) = spec
        .build_command
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        let r = ctx
            .runner
            .run_shell_with_policy(bc, cwd, 15 * 60_000, autonomy_profile)
            .await;
        let passed = r.exit_code == 0 && !r.timed_out;
        state.steps_out.push(MobileStepResult {
            index: state.steps_out.len(),
            action: "build".into(),
            label: bc.into(),
            status: if passed { "passed" } else { "failed" }.into(),
            detail: if passed {
                format!("构建成功 ({}ms)", r.duration_ms)
            } else {
                format!(
                    "构建失败 (exit={}):\n{}",
                    r.exit_code,
                    truncate_chars(&(r.stderr.clone() + "\n" + &r.stdout), 2000)
                )
            },
            screenshot_path: None,
            duration_ms: ctx.clock.elapsed_ms(build_start),
        });
        if !passed {
            state.failure = Some(
                if r.exit_code == 126 && r.stderr.contains("blocked by shell policy") {
                    format!("应用构建命令被安全策略拒绝: {}", r.stderr)
                } else {
                    "应用构建失败（build_command 非零退出）".into()
                },
            );
        }
    } else if state.platform == "ios" && spec.app_path.as_deref().unwrap_or("").is_empty() {
        match build_ios_app(cwd, &sess.udid_or_serial, spec, art_dir, &sess.tools, ctx).await {
            Ok((app_path, bid)) => {
                spec.app_path = Some(app_path);
                if state.bundle_id.is_empty() {
                    state.bundle_id = bid;
                }
                state.steps_out.push(MobileStepResult {
                    index: state.steps_out.len(),
                    action: "build".into(),
                    label: "xcodebuild build".into(),
                    status: "passed".into(),
                    detail: format!(
                        "xcodebuild 构建成功，产物 {}",
                        spec.app_path.as_deref().unwrap_or("")
                    ),
                    screenshot_path: None,
                    duration_ms: ctx.clock.elapsed_ms(build_start),
                });
            }
            Err(e) => {
                state.steps_out.push(MobileStepResult {
                    index: state.steps_out.len(),
                    action: "build".into(),
                    label: "xcodebuild".into(),
                    status: "failed".into(),
                    detail: e.clone(),
                    screenshot_path: None,
                    duration_ms: ctx.clock.elapsed_ms(build_start),
                });
                state.failure = Some(format!("iOS xcodebuild 失败: {}", e));
            }
        }
    } else if state.platform == "android" && spec.apk_path.as_deref().unwrap_or("").is_empty() {
        match build_android_apk(cwd, ctx).await {
            Ok((apk, pkg, act)) => {
                spec.apk_path = Some(apk);
                if state.pkg_name.is_empty() {
                    state.pkg_name = pkg;
                }
                if state.activity.is_none() {
                    state.activity = act;
                }
                state.steps_out.push(MobileStepResult {
                    index: state.steps_out.len(),
                    action: "build".into(),
                    label: "gradlew assembleDebug".into(),
                    status: "passed".into(),
                    detail: format!(
                        "Gradle 构建成功: {}",
                        spec.apk_path.as_deref().unwrap_or("")
                    ),
                    screenshot_path: None,
                    duration_ms: ctx.clock.elapsed_ms(build_start),
                });
            }
            Err(e) => {
                state.steps_out.push(MobileStepResult {
                    index: state.steps_out.len(),
                    action: "build".into(),
                    label: "gradle".into(),
                    status: "failed".into(),
                    detail: e.clone(),
                    screenshot_path: None,
                    duration_ms: ctx.clock.elapsed_ms(build_start),
                });
                state.failure = Some(format!("Android 构建失败: {}", e));
            }
        }
    }
}

pub(super) async fn run_install_phase(
    cwd: &Path,
    art_dir: &Path,
    sess: &DeviceSession,
    spec: &MobileVerifySpec,
    state: &mut RunState,
    ctx: &MobileContext,
) {
    if state.failure.is_some() || spec.skip_install.unwrap_or(false) {
        return;
    }
    let t0 = ctx.clock.now_monotonic_ms();
    if state.platform == "ios" {
        if let Some(ap) = spec.app_path.as_deref().filter(|p| !p.is_empty()) {
            let (ok, e) = if let Err(err) = validate_no_leading_dash("appPath", ap) {
                (false, err)
            } else {
                match resolve_confined_mobile_artifact_path(cwd, art_dir, ap, "appPath") {
                    Err(err) => (false, err),
                    Ok(canon_app) => {
                        if state.bundle_id.is_empty() {
                            state.bundle_id = read_ios_bundle_id(&canon_app, ctx)
                                .await
                                .unwrap_or_default();
                        }
                        let canon_str = canon_app.to_string_lossy().into_owned();
                        let (c, _, e, _) = run_tool_with(
                            ctx.runner.as_ref(),
                            &sess.tools.xcrun_bin_with(ctx.env.as_ref()),
                            &svec(&["simctl", "install", &sess.udid_or_serial, &canon_str]),
                            120_000,
                        )
                        .await;
                        (c == 0, e)
                    }
                }
            };
            if !ok {
                state.failure = Some(format!("simctl install 失败: {}", e));
            }
            state.steps_out.push(MobileStepResult {
                index: state.steps_out.len(),
                action: "install".into(),
                label: ap.into(),
                status: if ok { "passed" } else { "failed" }.into(),
                detail: if ok {
                    "simctl install 成功".into()
                } else {
                    e.clone()
                },
                screenshot_path: None,
                duration_ms: ctx.clock.elapsed_ms(t0),
            });
        }
    } else if let Some(ap) = spec.apk_path.as_deref().filter(|p| !p.is_empty()) {
        let (ok, o, e) = if let Err(err) = validate_no_leading_dash("apkPath", ap) {
            (false, String::new(), err)
        } else {
            match resolve_confined_mobile_artifact_path(cwd, art_dir, ap, "apkPath") {
                Err(err) => (false, String::new(), err),
                Ok(canon_apk) => {
                    let canon_str = canon_apk.to_string_lossy().into_owned();
                    let (c, o, e, _) = run_tool_with(
                        ctx.runner.as_ref(),
                        &sess.tools.adb_bin_with(ctx.env.as_ref()),
                        &svec(&["-s", &sess.udid_or_serial, "install", "-r", &canon_str]),
                        120_000,
                    )
                    .await;
                    (c == 0 && !o.contains("Failure"), o, e)
                }
            }
        };
        if !ok {
            state.failure = Some(format!("adb install 失败: {}{}", o, e));
        }
        state.steps_out.push(MobileStepResult {
            index: state.steps_out.len(),
            action: "install".into(),
            label: ap.into(),
            status: if ok { "passed" } else { "failed" }.into(),
            detail: if ok {
                "adb install 成功".into()
            } else {
                format!("{}{}", o, e).chars().take(600).collect()
            },
            screenshot_path: None,
            duration_ms: ctx.clock.elapsed_ms(t0),
        });
    }
}

pub(super) async fn run_launch_phase(
    sess: &DeviceSession,
    spec: &MobileVerifySpec,
    state: &mut RunState,
    ctx: &MobileContext,
) {
    if state.failure.is_some() || spec.skip_launch.unwrap_or(false) {
        return;
    }
    let t0 = ctx.clock.now_monotonic_ms();
    if state.platform == "ios" && !state.bundle_id.is_empty() {
        let (ok, e) = if let Err(err) = validate_bundle_id(&state.bundle_id) {
            (false, err)
        } else {
            let (c, _, e, _) = run_tool_with(
                ctx.runner.as_ref(),
                &sess.tools.baguette_bin_with(ctx.env.as_ref()),
                &svec(&[
                    "launch",
                    "--udid",
                    &sess.udid_or_serial,
                    "--bundle-id",
                    &state.bundle_id,
                    "--relaunch",
                ]),
                30_000,
            )
            .await;
            let mut ok = c == 0;
            if !ok {
                let (c2, _, _, _) = run_tool_with(
                    ctx.runner.as_ref(),
                    &sess.tools.xcrun_bin_with(ctx.env.as_ref()),
                    &svec(&["simctl", "launch", &sess.udid_or_serial, &state.bundle_id]),
                    30_000,
                )
                .await;
                ok = c2 == 0;
            }
            (ok, e)
        };
        if !ok {
            state.failure = Some(format!(
                "启动 iOS 应用失败 (bundleId={}): {}",
                state.bundle_id, e
            ));
        }
        state.steps_out.push(MobileStepResult {
            index: state.steps_out.len(),
            action: "launch".into(),
            label: state.bundle_id.clone(),
            status: if ok { "passed" } else { "failed" }.into(),
            detail: if ok { "应用已启动".into() } else { e },
            screenshot_path: None,
            duration_ms: ctx.clock.elapsed_ms(t0),
        });
    } else if state.platform == "android" && !state.pkg_name.is_empty() {
        let adb = sess.tools.adb_bin_with(ctx.env.as_ref());
        let mut ok = false;
        let mut err = String::new();
        let mut validation_err = false;
        if let Err(e) = validate_android_package_name(&state.pkg_name) {
            err = e;
            validation_err = true;
        } else if let Some(act) = state.activity.as_deref().filter(|a| !a.is_empty()) {
            if let Err(e) = validate_android_activity(act) {
                err = e;
                validation_err = true;
            } else {
                let comp = if act.starts_with('.') {
                    format!("{}{}", state.pkg_name, act)
                } else {
                    act.to_string()
                };
                let quoted_component = shell_quote(&format!("{}/{}", state.pkg_name, comp));
                let (c, o, e, _) = run_tool_with(
                    ctx.runner.as_ref(),
                    &adb,
                    &svec(&[
                        "-s",
                        &sess.udid_or_serial,
                        "shell",
                        "am",
                        "start",
                        "-n",
                        &quoted_component,
                    ]),
                    20_000,
                )
                .await;
                ok = c == 0 && !o.contains("Error");
                err = format!("{}{}", o, e);
            }
        }
        if !ok && !validation_err {
            let quoted_pkg = shell_quote(&state.pkg_name);
            let quoted_cat = shell_quote("android.intent.category.LAUNCHER");
            let (c, o, e, _) = run_tool_with(
                ctx.runner.as_ref(),
                &adb,
                &svec(&[
                    "-s",
                    &sess.udid_or_serial,
                    "shell",
                    "monkey",
                    "-p",
                    &quoted_pkg,
                    "-c",
                    &quoted_cat,
                    "1",
                ]),
                20_000,
            )
            .await;
            ok = c == 0 && !o.contains("No activities");
            if !ok {
                err = format!("{}{}", o, e);
            }
        }
        if !ok {
            state.failure = Some(format!(
                "启动 Android 应用失败 (package={}): {}",
                state.pkg_name, err
            ));
        }
        state.steps_out.push(MobileStepResult {
            index: state.steps_out.len(),
            action: "launch".into(),
            label: state.pkg_name.clone(),
            status: if ok { "passed" } else { "failed" }.into(),
            detail: if ok {
                "应用已启动".into()
            } else {
                err.chars().take(500).collect()
            },
            screenshot_path: None,
            duration_ms: ctx.clock.elapsed_ms(t0),
        });
    }
    if state.failure.is_none() {
        ctx.clock.sleep(Duration::from_millis(900)).await;
    }
}

pub(super) async fn run_steps_phase(
    art_dir: &Path,
    sess: &mut DeviceSession,
    spec: &MobileVerifySpec,
    state: &mut RunState,
    ctx: &MobileContext,
) {
    if state.failure.is_some() {
        return;
    }
    for (i, st) in spec.steps.iter().enumerate() {
        let t0 = ctx.clock.now_monotonic_ms();
        let label = st
            .label
            .clone()
            .or_else(|| st.text.clone())
            .unwrap_or_else(|| format!("步骤 {}", i + 1));
        let (ok, detail, shot) = exec_step(art_dir, i, sess, st, &mut state.screenshots, ctx).await;
        let status = if ok {
            "passed"
        } else if st.optional.unwrap_or(false) {
            "skipped"
        } else {
            "failed"
        };
        if !ok && !st.optional.unwrap_or(false) {
            state.failure = Some(format!("步骤 {}（{}）失败: {}", i + 1, st.action, detail));
        }
        state.steps_out.push(MobileStepResult {
            index: i,
            action: st.action.clone(),
            label,
            status: status.into(),
            detail,
            screenshot_path: shot,
            duration_ms: ctx.clock.elapsed_ms(t0),
        });
        if state.failure.is_some() {
            break;
        }
    }
}
