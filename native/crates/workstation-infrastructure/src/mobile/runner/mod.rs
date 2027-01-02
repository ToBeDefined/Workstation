use super::devices::{acquire_session_with, cleanup_session};
use super::ports::MobileContext;
use super::ui::{step_result_error_screenshot, ui_text_haystack};
use super::{MobileRunResult, MobileStepResult, MobileVerifySpec};
use std::path::Path;
use std::sync::Arc;
use workstation_application::ports::{MobileShellRunner, MobileStore, MobileToolBins};
use workstation_domain::model::truncate_chars;
use workstation_protocol::{MobileRunEvidence, MobileVerifyCompletedEvent};

mod phases;
mod steps;

pub(super) use steps::exec_step;

use phases::{run_build_phase, run_install_phase, run_launch_phase, run_steps_phase};

fn new_mob_id() -> String {
    format!("mob_{}", uuid::Uuid::new_v4().simple())
}

pub async fn run_mobile_verify(
    store: &dyn MobileStore,
    shell_runner: Arc<dyn MobileShellRunner>,
    task_id: &str,
    cwd: &Path,
    spec: &MobileVerifySpec,
    tools: &MobileToolBins,
) -> MobileRunResult {
    run_mobile_verify_with_policy(store, shell_runner, task_id, cwd, spec, tools, "A2").await
}

pub async fn run_mobile_verify_with_policy(
    store: &dyn MobileStore,
    shell_runner: Arc<dyn MobileShellRunner>,
    task_id: &str,
    cwd: &Path,
    spec: &MobileVerifySpec,
    tools: &MobileToolBins,
    autonomy_profile: &str,
) -> MobileRunResult {
    run_mobile_verify_with_ctx(
        store,
        task_id,
        cwd,
        spec,
        tools,
        autonomy_profile,
        &MobileContext::system(Some(shell_runner)),
    )
    .await
}

struct RunState {
    platform: String,
    steps_out: Vec<MobileStepResult>,
    screenshots: Vec<String>,
    failure: Option<String>,
    bundle_id: String,
    pkg_name: String,
    activity: Option<String>,
}

fn build_acquire_failure_result(
    run_id: String,
    task_id: &str,
    platform: String,
    spec: &MobileVerifySpec,
    err: &str,
    started_ms: u64,
    ctx: &MobileContext,
) -> MobileRunResult {
    let msg = if err.contains("租约") || err.contains("占用") {
        "移动设备全部占用（infra_busy，未消耗模型预算）"
    } else {
        "移动设备准备失败"
    };
    MobileRunResult {
        id: run_id,
        task_id: task_id.into(),
        platform,
        device_id: spec.device_id.clone().unwrap_or_default(),
        status: if msg.contains("infra_busy") {
            "infra_busy".into()
        } else {
            "failed".into()
        },
        passed: false,
        summary: format!("{}: {}", msg, err),
        steps: Vec::new(),
        screenshots: Vec::new(),
        duration_ms: ctx.clock.elapsed_ms(started_ms),
        created_at: ctx.clock.now_epoch_ms(),
    }
}

pub(super) async fn run_mobile_verify_with_ctx(
    store: &dyn MobileStore,
    task_id: &str,
    cwd: &Path,
    spec: &MobileVerifySpec,
    tools: &MobileToolBins,
    autonomy_profile: &str,
    ctx: &MobileContext,
) -> MobileRunResult {
    let started_ms = ctx.clock.now_monotonic_ms();
    let run_id = new_mob_id();
    let platform = if spec.platform.to_lowercase().starts_with("android") {
        "android".to_string()
    } else {
        "ios".to_string()
    };
    let mut spec = spec.clone();
    spec.platform = platform.clone();

    let art_dir = store.artifacts_dir().join(task_id);
    let _ = std::fs::create_dir_all(&art_dir);

    let mut sess = match acquire_session_with(store, task_id, &spec, tools, ctx).await {
        Ok(s) => s,
        Err(e) => {
            let res =
                build_acquire_failure_result(run_id, task_id, platform, &spec, &e, started_ms, ctx);
            persist_run(store, &res).await;
            return res;
        }
    };

    let mut state = RunState {
        platform: platform.clone(),
        steps_out: Vec::new(),
        screenshots: Vec::new(),
        failure: None,
        bundle_id: spec.bundle_id.clone().unwrap_or_default(),
        pkg_name: spec.package_name.clone().unwrap_or_default(),
        activity: spec.activity.clone(),
    };

    run_build_phase(
        cwd,
        &art_dir,
        &sess,
        &mut spec,
        autonomy_profile,
        &mut state,
        ctx,
    )
    .await;
    run_install_phase(cwd, &art_dir, &sess, &spec, &mut state, ctx).await;
    run_launch_phase(&sess, &spec, &mut state, ctx).await;
    run_steps_phase(&art_dir, &mut sess, &spec, &mut state, ctx).await;

    // Automatic failure screenshot so evidence is never missing
    if state.failure.is_some()
        && let Some(p) =
            step_result_error_screenshot(&sess, &art_dir, state.steps_out.len(), ctx).await
        && !state.screenshots.contains(&p)
    {
        state.screenshots.push(p);
    }

    let passed = state.failure.is_none();
    let summary = if passed {
        let shots = state.screenshots.len();
        format!(
            "移动端验证通过：{} 平台设备 {}，共 {} 个步骤全部成功，{} 张截图证据。",
            platform,
            sess.udid_or_serial,
            state
                .steps_out
                .iter()
                .filter(|s| s.status == "passed")
                .count(),
            shots
        )
    } else {
        let mut msg = format!(
            "移动端验证未通过：{}",
            state.failure.unwrap_or_else(|| "未知原因".into())
        );
        msg.push_str(&format!(
            "\n证据截图 {} 张（路径随详情提供）。\n当前屏幕可读文本摘要：\n{}",
            state.screenshots.len(),
            truncate_chars(&ui_text_haystack(&sess, ctx).await, 700)
        ));
        msg
    };

    cleanup_session(
        store,
        task_id,
        &mut sess,
        spec.shutdown_after.unwrap_or(true),
        ctx,
    )
    .await;

    let res = MobileRunResult {
        id: run_id,
        task_id: task_id.into(),
        platform,
        device_id: sess.udid_or_serial.clone(),
        status: if passed {
            "passed".into()
        } else {
            "failed".into()
        },
        passed,
        summary,
        steps: state.steps_out,
        screenshots: state.screenshots.clone(),
        duration_ms: ctx.clock.elapsed_ms(started_ms),
        created_at: ctx.clock.now_epoch_ms(),
    };
    persist_run(store, &res).await;
    store
        .append_mobile_event(
            Some(task_id.to_string()),
            None,
            "mobile_verify_completed",
            MobileVerifyCompletedEvent {
                run_id: res.id.clone(),
                platform: res.platform.clone(),
                device_id: res.device_id.clone(),
                passed: res.passed,
                status: res.status.clone(),
                summary: res.summary.clone(),
                screenshots: res.screenshots.clone(),
                step_count: res.steps.len(),
            },
        )
        .await
        .ok();
    res
}

async fn persist_run(store: &dyn MobileStore, r: &MobileRunResult) {
    let evidence = MobileRunEvidence::from(r);
    store.insert_mobile_run(r, &evidence).await.ok();
}

#[cfg(test)]
mod tests {
    use super::super::MobileStep;
    use super::*;
    use crate::mobile::tests::{FakeMobileStore, NoopShellRunner};
    use workstation_application::mobile_policy::validate_mobile_spec;

    fn android_spec() -> MobileVerifySpec {
        MobileVerifySpec {
            platform: "android".into(),
            device_id: Some("emulator-5554".into()),
            package_name: Some("com.example.app".into()),
            activity: Some(".MainActivity".into()),
            ..Default::default()
        }
    }

    fn step(action: &str, text: Option<&str>, label: Option<&str>) -> MobileStep {
        MobileStep {
            action: action.into(),
            label: label.map(str::to_string),
            text: text.map(str::to_string),
            x: None,
            y: None,
            end_x: None,
            end_y: None,
            ms: None,
            timeout_ms: None,
            optional: None,
        }
    }

    #[test]
    fn validate_mobile_spec_accepts_valid_android_and_ios_specs() {
        let mut s = android_spec();
        s.apk_path = Some("/tmp/app-debug.apk".into());
        s.steps = vec![
            step("type_text", Some("hello world; $(id) 'ok'"), None),
            step("fill", Some("50% off & more"), Some("Email")),
            step("key", Some("enter"), None),
            step("key", Some("KEYCODE_HOME"), None),
            step("press_button", Some("66"), None),
        ];
        assert!(validate_mobile_spec(&s).is_ok());

        let mut tcp = android_spec();
        tcp.device_id = Some("android:127.0.0.1:5555".into());
        assert!(validate_mobile_spec(&tcp).is_ok());

        let ios = MobileVerifySpec {
            platform: "ios".into(),
            device_id: Some("Dedicated Test iPhone".into()),
            app_path: Some("/tmp/Prebuilt.app".into()),
            bundle_id: Some("com.example.wsmobile".into()),
            ..Default::default()
        };
        assert!(validate_mobile_spec(&ios).is_ok());
    }

    #[test]
    fn validate_mobile_spec_rejects_shell_metacharacters_and_leading_dashes() {
        for bad_pkg in [
            "com.example.app;id",
            "com.example.app|cat",
            "com.example.app&id",
            "com.example.$(id)",
            "com.example.`id`",
            "com.example.app\nid",
        ] {
            let mut s = android_spec();
            s.package_name = Some(bad_pkg.into());
            assert!(validate_mobile_spec(&s).is_err(), "pkg={:?}", bad_pkg);
        }

        for bad_act in [
            ".Main;id",
            ".Main|cat",
            ".Main&id",
            ".Main$(id)",
            ".Main`id`",
            ".Main\nid",
        ] {
            let mut s = android_spec();
            s.activity = Some(bad_act.into());
            assert!(validate_mobile_spec(&s).is_err(), "act={:?}", bad_act);
        }

        for bad_key in ["4;id", "4|cat", "4&id", "$(id)", "`id`", "4\nid", "--help"] {
            let mut s = android_spec();
            s.steps = vec![step("key", Some(bad_key), None)];
            assert!(validate_mobile_spec(&s).is_err(), "key={:?}", bad_key);
        }

        let mut newline_type = android_spec();
        newline_type.steps = vec![step("type_text", Some("hello\nid"), None)];
        assert!(validate_mobile_spec(&newline_type).is_err());

        let mut newline_fill = android_spec();
        newline_fill.steps = vec![step("fill", Some("hello\nid"), Some("Input"))];
        assert!(validate_mobile_spec(&newline_fill).is_err());

        for bad_id in ["-H", "--help", "android:-H", "avd:--help"] {
            let mut s = android_spec();
            s.device_id = Some(bad_id.into());
            assert!(validate_mobile_spec(&s).is_err(), "device_id={:?}", bad_id);
        }

        for bad_avd in ["-H", "--help", "avd:-H"] {
            let mut s = android_spec();
            s.avd_name = Some(bad_avd.into());
            assert!(validate_mobile_spec(&s).is_err(), "avd_name={:?}", bad_avd);
        }

        let mut bad_apk = android_spec();
        bad_apk.apk_path = Some("-r".into());
        assert!(validate_mobile_spec(&bad_apk).is_err());

        let bad_ios = MobileVerifySpec {
            platform: "ios".into(),
            app_path: Some("--help".into()),
            ..Default::default()
        };
        assert!(validate_mobile_spec(&bad_ios).is_err());

        let bad_bundle = MobileVerifySpec {
            platform: "ios".into(),
            bundle_id: Some("-H".into()),
            ..Default::default()
        };
        assert!(validate_mobile_spec(&bad_bundle).is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn android_runner_quotes_adb_shell_args_and_rejects_untrusted_payloads() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let ops_log = tmp.path().join("adb_ops.jsonl");
        let adb_path = tmp.path().join("fake-adb");
        let adb_script = format!(
            r#"#!/usr/bin/env python3
import json, sys
args = sys.argv[1:]
with open({ops_log:?}, "a") as f:
    f.write(json.dumps(args) + "\n")
if args[:1] == ["devices"]:
    print("List of devices attached\nemulator-5554\tdevice product:sdk\n127.0.0.1:5555\tdevice product:tcp\n")
elif "getprop" in args:
    print("1")
elif "wm" in args:
    print("Physical size: 1080x2400")
elif "uiautomator" in args:
    print("UI hierchary dumped")
elif "cat" in args:
    print('<hierarchy><node text="Email" bounds="[10,10][200,50]"/></hierarchy>')
else:
    print("OK")
"#,
            ops_log = ops_log.to_str().unwrap()
        );
        std::fs::write(&adb_path, adb_script).unwrap();
        std::fs::set_permissions(&adb_path, std::fs::Permissions::from_mode(0o755)).unwrap();

        let store = FakeMobileStore::with_artifacts_dir(tmp.path().join("artifacts"));
        let shell_runner = std::sync::Arc::new(NoopShellRunner);
        let tools = MobileToolBins {
            adb: Some(adb_path.to_string_lossy().into_owned()),
            ..Default::default()
        };

        // 1. Valid Android run with TCP serial, package/activity, metacharacters in type_text/fill, and keyevent
        let spec = MobileVerifySpec {
            platform: "android".into(),
            device_id: Some("android:127.0.0.1:5555".into()),
            package_name: Some("com.example.app".into()),
            activity: Some(".MainActivity".into()),
            skip_build: Some(true),
            skip_install: Some(true),
            shutdown_after: Some(false),
            steps: vec![
                step("type_text", Some("a;id|cat&$(whoami)`uname`'q' 50%"), None),
                step("fill", Some("x;rm -rf / & 'test'"), Some("Email")),
                step("key", Some("KEYCODE_HOME"), None),
                step("press_button", Some("enter"), None),
            ],
            ..Default::default()
        };
        let res = run_mobile_verify_with_policy(
            &store,
            shell_runner.clone(),
            "t1",
            tmp.path(),
            &spec,
            &tools,
            "A2",
        )
        .await;
        assert!(res.passed, "expected valid android run to pass: {:?}", res);

        let ops: Vec<Vec<String>> = std::fs::read_to_string(&ops_log)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();

        assert!(
            ops.iter().any(|a| {
                a == &[
                    "-s",
                    "127.0.0.1:5555",
                    "shell",
                    "am",
                    "start",
                    "-n",
                    "'com.example.app/com.example.app.MainActivity'",
                ]
            }),
            "expected quoted am start in ops: {:?}",
            ops
        );
        assert!(
            ops.iter().any(|a| {
                a == &[
                    "-s",
                    "127.0.0.1:5555",
                    "shell",
                    "input",
                    "text",
                    "'a;id|cat&$(whoami)`uname`'\\''q'\\''%s50%25'",
                ]
            }),
            "expected quoted type_text in ops: {:?}",
            ops
        );
        assert!(
            ops.iter().any(|a| {
                a == &[
                    "-s",
                    "127.0.0.1:5555",
                    "shell",
                    "input",
                    "text",
                    "'x;rm%s-rf%s/%s&%s'\\''test'\\'''",
                ]
            }),
            "expected quoted fill text in ops: {:?}",
            ops
        );
        assert!(
            ops.iter().any(|a| {
                a == &[
                    "-s",
                    "127.0.0.1:5555",
                    "shell",
                    "input",
                    "keyevent",
                    "'KEYCODE_HOME'",
                ]
            }),
            "expected quoted KEYCODE_HOME in ops: {:?}",
            ops
        );
        assert!(
            ops.iter()
                .any(|a| { a == &["-s", "127.0.0.1:5555", "shell", "input", "keyevent", "'66'",] }),
            "expected quoted numeric keyevent in ops: {:?}",
            ops
        );

        // 2. Reject unknown Android serial not in list_android_targets
        let unknown_spec = MobileVerifySpec {
            platform: "android".into(),
            device_id: Some("android:emulator-9999".into()),
            skip_build: Some(true),
            skip_install: Some(true),
            skip_launch: Some(true),
            ..Default::default()
        };
        let r_unknown = run_mobile_verify_with_policy(
            &store,
            shell_runner.clone(),
            "t2",
            tmp.path(),
            &unknown_spec,
            &tools,
            "A2",
        )
        .await;
        assert!(!r_unknown.passed);
        assert!(
            r_unknown.summary.contains("找不到指定的 Android 设备"),
            "summary={}",
            r_unknown.summary
        );

        // 3. Reject leading-dash device_id without invoking adb -s -H
        let dash_spec = MobileVerifySpec {
            platform: "android".into(),
            device_id: Some("-H".into()),
            skip_build: Some(true),
            skip_install: Some(true),
            skip_launch: Some(true),
            ..Default::default()
        };
        let r_dash = run_mobile_verify_with_policy(
            &store,
            shell_runner.clone(),
            "t3",
            tmp.path(),
            &dash_spec,
            &tools,
            "A2",
        )
        .await;
        assert!(!r_dash.passed);

        // 4. Reject malicious package_name, activity, and keyevent inside runner directly
        let bad_pkg_spec = MobileVerifySpec {
            platform: "android".into(),
            device_id: Some("emulator-5554".into()),
            package_name: Some("com.example.app;id".into()),
            skip_build: Some(true),
            skip_install: Some(true),
            shutdown_after: Some(false),
            ..Default::default()
        };
        let r_pkg = run_mobile_verify_with_policy(
            &store,
            shell_runner.clone(),
            "t4",
            tmp.path(),
            &bad_pkg_spec,
            &tools,
            "A2",
        )
        .await;
        assert!(!r_pkg.passed);

        let bad_key_spec = MobileVerifySpec {
            platform: "android".into(),
            device_id: Some("emulator-5554".into()),
            skip_build: Some(true),
            skip_install: Some(true),
            skip_launch: Some(true),
            shutdown_after: Some(false),
            steps: vec![step("key", Some("4;id"), None)],
            ..Default::default()
        };
        let r_key = run_mobile_verify_with_policy(
            &store,
            shell_runner.clone(),
            "t5",
            tmp.path(),
            &bad_key_spec,
            &tools,
            "A2",
        )
        .await;
        assert!(!r_key.passed);

        // Ensure no poisoned args ever reached adb
        let all_ops = std::fs::read_to_string(&ops_log).unwrap();
        assert!(!all_ops.contains("\"-H\""), "ops={}", all_ops);
        assert!(!all_ops.contains("com.example.app;id"), "ops={}", all_ops);
        assert!(!all_ops.contains("4;id"), "ops={}", all_ops);
    }
}
