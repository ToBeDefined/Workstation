use super::MobileVerifySpec;
use super::build::{
    build_android_apk, build_ios_app, parse_aapt2_badging, parse_xcodebuild_schemes_json,
    read_ios_bundle_id,
};
use super::devices::{
    DeviceSession, acquire_session_with, lease_key_for, parse_adb_devices_output,
    parse_android_screen_size_output, parse_emulator_avds_output, parse_ios_screen_size_json,
    parse_ios_simulators_json,
};
use super::ports::MobileContext;
use super::runner::run_mobile_verify_with_ctx;
use super::tools::{
    adb_bin_with, android_home_with, baguette_bin_with, emulator_bin_with, safe_name, shell_quote,
    xcrun_bin_with,
};
use super::ui::{
    android_parse_nodes, collect_label_points, parse_ios_describe_ui_text, poll_text, xml_unescape,
};
use crate::clock::SystemClock;
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use workstation_application::ports::{
    CommandOutcome, MobileClock, MobileCommandRunner, MobileDeviceLeaseStore, MobileEnv,
    MobileRunPersistence, MobileShellRunner, MobileToolBins, PortFuture, ToolRawOutput,
};
use workstation_application::{AppError, BoxFuture, Clock};
use workstation_protocol::{
    DeviceLease, MobileRunEvidence, MobileRunResult, MobileVerifyCompletedEvent,
};

// ---------------------------------------------------------------------------
// Manual test fakes (zero external mocking crates, zero real sleeps)
// ---------------------------------------------------------------------------

type ToolResponder =
    Box<dyn Fn(&str, &[String], u64, Option<&Path>) -> ToolRawOutput + Send + Sync>;

struct FakeCommandRunner {
    calls: Mutex<Vec<(String, Vec<String>)>>,
    shell_calls: Mutex<Vec<(String, PathBuf, String)>>,
    spawn_calls: Mutex<Vec<(String, Vec<String>)>>,
    killed_pgids: Mutex<Vec<(i32, bool)>>,
    tool_responder: ToolResponder,
    shell_outcomes: Mutex<VecDeque<CommandOutcome>>,
    spawn_results: Mutex<VecDeque<Result<i32, String>>>,
}

impl FakeCommandRunner {
    fn new<F>(responder: F) -> Self
    where
        F: Fn(&str, &[String], u64, Option<&Path>) -> ToolRawOutput + Send + Sync + 'static,
    {
        Self {
            calls: Mutex::new(Vec::new()),
            shell_calls: Mutex::new(Vec::new()),
            spawn_calls: Mutex::new(Vec::new()),
            killed_pgids: Mutex::new(Vec::new()),
            tool_responder: Box::new(responder),
            shell_outcomes: Mutex::new(VecDeque::new()),
            spawn_results: Mutex::new(VecDeque::new()),
        }
    }

    fn push_shell_outcome(&self, outcome: CommandOutcome) {
        self.shell_outcomes.lock().push_back(outcome);
    }

    fn push_spawn_result(&self, res: Result<i32, String>) {
        self.spawn_results.lock().push_back(res);
    }

    fn tool_calls(&self) -> Vec<(String, Vec<String>)> {
        self.calls.lock().clone()
    }

    fn killed(&self) -> Vec<(i32, bool)> {
        self.killed_pgids.lock().clone()
    }
}

impl MobileCommandRunner for FakeCommandRunner {
    fn run_tool_raw<'a>(
        &'a self,
        program: &'a str,
        args: &'a [String],
        timeout_ms: u64,
        cwd: Option<&'a Path>,
    ) -> PortFuture<'a, ToolRawOutput> {
        self.calls.lock().push((program.to_string(), args.to_vec()));
        let out = (self.tool_responder)(program, args, timeout_ms, cwd);
        Box::pin(std::future::ready(out))
    }

    fn run_shell_with_policy<'a>(
        &'a self,
        command: &'a str,
        cwd: &'a Path,
        _timeout_ms: u64,
        autonomy_profile: &'a str,
    ) -> PortFuture<'a, CommandOutcome> {
        self.shell_calls.lock().push((
            command.to_string(),
            cwd.to_path_buf(),
            autonomy_profile.to_string(),
        ));
        let outcome = self
            .shell_outcomes
            .lock()
            .pop_front()
            .unwrap_or(CommandOutcome {
                command: command.to_string(),
                exit_code: 0,
                timed_out: false,
                cancelled: false,
                duration_ms: 12,
                stdout: String::new(),
                stderr: String::new(),
            });
        Box::pin(std::future::ready(outcome))
    }

    fn spawn_background(&self, program: &str, args: &[String]) -> Result<i32, String> {
        self.spawn_calls
            .lock()
            .push((program.to_string(), args.to_vec()));
        self.spawn_results.lock().pop_front().unwrap_or(Ok(4242))
    }

    fn kill_process_group(&self, pgid: i32, force: bool) {
        self.killed_pgids.lock().push((pgid, force));
    }
}

#[derive(Default)]
struct FakeMobileEnv {
    vars: HashMap<String, String>,
    files: HashSet<PathBuf>,
    dirs: HashSet<PathBuf>,
}

impl FakeMobileEnv {
    fn with_var(mut self, k: &str, v: &str) -> Self {
        self.vars.insert(k.to_string(), v.to_string());
        self
    }

    fn with_file(mut self, p: impl Into<PathBuf>) -> Self {
        self.files.insert(p.into());
        self
    }

    fn with_dir(mut self, p: impl Into<PathBuf>) -> Self {
        self.dirs.insert(p.into());
        self
    }
}

impl MobileEnv for FakeMobileEnv {
    fn var(&self, key: &str) -> Option<String> {
        self.vars.get(key).cloned()
    }

    fn is_file(&self, path: &Path) -> bool {
        self.files.contains(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.dirs.contains(path)
    }
}

struct FakeClockState {
    epoch_ms: i64,
    monotonic_ms: u64,
    sleeps: Vec<Duration>,
}

struct FakeMobileClock {
    state: Mutex<FakeClockState>,
}

impl FakeMobileClock {
    fn new(epoch_ms: i64) -> Self {
        Self {
            state: Mutex::new(FakeClockState {
                epoch_ms,
                monotonic_ms: 0,
                sleeps: Vec::new(),
            }),
        }
    }

    fn sleeps(&self) -> Vec<Duration> {
        self.state.lock().sleeps.clone()
    }
}

impl MobileClock for FakeMobileClock {
    fn now_epoch_ms(&self) -> i64 {
        self.state.lock().epoch_ms
    }

    fn now_monotonic_ms(&self) -> u64 {
        self.state.lock().monotonic_ms
    }

    fn sleep(&self, duration: Duration) -> PortFuture<'_, ()> {
        let mut st = self.state.lock();
        let ms = duration.as_millis() as u64;
        st.monotonic_ms = st.monotonic_ms.saturating_add(ms);
        st.epoch_ms = st.epoch_ms.saturating_add(ms as i64);
        st.sleeps.push(duration);
        Box::pin(std::future::ready(()))
    }
}

pub(super) struct NoopShellRunner;

impl MobileShellRunner for NoopShellRunner {
    fn run_shell_with_policy<'a>(
        &'a self,
        command: &'a str,
        _cwd: &'a Path,
        _timeout_ms: u64,
        _autonomy_profile: &'a str,
    ) -> PortFuture<'a, CommandOutcome> {
        let cmd = command.to_string();
        Box::pin(std::future::ready(CommandOutcome {
            command: cmd,
            exit_code: 0,
            timed_out: false,
            cancelled: false,
            duration_ms: 1,
            stdout: String::new(),
            stderr: String::new(),
        }))
    }
}

pub(super) struct FakeMobileStore {
    artifacts_dir: PathBuf,
    devices: Mutex<Vec<DeviceLease>>,
    runs: Mutex<Vec<MobileRunResult>>,
}

impl FakeMobileStore {
    pub(super) fn with_artifacts_dir(artifacts_dir: PathBuf) -> Self {
        Self {
            artifacts_dir,
            devices: Mutex::new(Vec::new()),
            runs: Mutex::new(Vec::new()),
        }
    }
}

impl MobileDeviceLeaseStore for FakeMobileStore {
    fn list_devices(&self) -> PortFuture<'_, Vec<DeviceLease>> {
        let mut out = self.devices.lock().clone();
        out.sort_by(|a, b| a.device_id.cmp(&b.device_id));
        Box::pin(std::future::ready(out))
    }

    fn acquire_device<'a>(
        &'a self,
        device_id: &'a str,
        task_id: &'a str,
        ttl_ms: i64,
    ) -> BoxFuture<'a, DeviceLease> {
        let now = SystemClock.now_ms();
        let exp = now + ttl_ms;
        let mut guard = self.devices.lock();
        if let Some(existing) = guard.iter_mut().find(|d| d.device_id == device_id) {
            if existing.state == "leased"
                && existing.holder_task_id.as_deref() != Some(task_id)
                && existing.lease_expires_at.unwrap_or(0) > now
            {
                return Box::pin(std::future::ready(Err(AppError::Infra {
                    code: "DEVICE_BUSY".into(),
                    message: format!("device {} is leased by another task", device_id),
                    retryable: true,
                })));
            }
            existing.state = "leased".into();
            existing.holder_task_id = Some(task_id.to_string());
            existing.lease_expires_at = Some(exp);
            return Box::pin(std::future::ready(Ok(existing.clone())));
        }
        let lease = DeviceLease {
            device_id: device_id.to_string(),
            platform: if device_id.starts_with("android") {
                "android".into()
            } else {
                "ios".into()
            },
            name: device_id.to_string(),
            state: "leased".into(),
            holder_task_id: Some(task_id.to_string()),
            lease_expires_at: Some(exp),
        };
        guard.push(lease.clone());
        Box::pin(std::future::ready(Ok(lease)))
    }

    fn release_device<'a>(&'a self, device_id: &'a str, task_id: &'a str) -> BoxFuture<'a, ()> {
        let mut guard = self.devices.lock();
        if let Some(existing) = guard.iter_mut().find(|d| d.device_id == device_id)
            && (existing.holder_task_id.as_deref() == Some(task_id)
                || existing.holder_task_id.is_none())
        {
            existing.state = "idle".into();
            existing.holder_task_id = None;
            existing.lease_expires_at = None;
        }
        Box::pin(std::future::ready(Ok(())))
    }

    fn upsert_devices(&self, devices: Vec<DeviceLease>) -> BoxFuture<'_, Vec<DeviceLease>> {
        let mut guard = self.devices.lock();
        for d in devices {
            if let Some(existing) = guard.iter_mut().find(|e| e.device_id == d.device_id) {
                existing.name = d.name;
                existing.platform = d.platform;
            } else {
                guard.push(DeviceLease {
                    state: "idle".into(),
                    holder_task_id: None,
                    lease_expires_at: None,
                    ..d
                });
            }
        }
        let mut out = guard.clone();
        out.sort_by(|a, b| a.device_id.cmp(&b.device_id));
        Box::pin(std::future::ready(Ok(out)))
    }
}

impl MobileRunPersistence for FakeMobileStore {
    fn artifacts_dir(&self) -> PathBuf {
        self.artifacts_dir.clone()
    }

    fn insert_mobile_run<'a>(
        &'a self,
        run: &'a MobileRunResult,
        _evidence: &'a MobileRunEvidence,
    ) -> BoxFuture<'a, ()> {
        self.runs.lock().push(run.clone());
        Box::pin(std::future::ready(Ok(())))
    }

    fn append_mobile_event<'a>(
        &'a self,
        _task_id: Option<String>,
        _run_id: Option<String>,
        _kind: &'a str,
        _payload: MobileVerifyCompletedEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(std::future::ready(Ok(())))
    }
}

async fn make_test_store() -> (tempfile::TempDir, FakeMobileStore) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = FakeMobileStore::with_artifacts_dir(dir.path().join("artifacts"));
    (dir, store)
}

fn default_spec(platform: &str) -> MobileVerifySpec {
    MobileVerifySpec {
        platform: platform.to_string(),
        device_id: None,
        avd_name: None,
        scheme: None,
        workspace: None,
        project: None,
        bundle_id: None,
        package_name: None,
        activity: None,
        app_path: None,
        apk_path: None,
        build_command: None,
        skip_build: Some(true),
        skip_install: Some(true),
        skip_launch: Some(true),
        shutdown_after: Some(true),
        lease_wait_ms: Some(3_000),
        steps: Vec::new(),
    }
}

fn default_tools() -> MobileToolBins {
    MobileToolBins {
        baguette: Some("baguette".into()),
        xcrun: Some("xcrun".into()),
        adb: Some("adb".into()),
        emulator: None,
    }
}

fn ios_simctl_list_json(udid: &str, name: &str, state: &str) -> String {
    json!({
        "devices": {
            "com.apple.CoreSimulator.SimRuntime.iOS-18-0": [
                { "udid": udid, "name": name, "state": state }
            ]
        }
    })
    .to_string()
}

// ---------------------------------------------------------------------------
// 1. Pure parser and helper unit tests (normal, empty, malformed)
// ---------------------------------------------------------------------------

#[test]
fn xml_unescape_handles_normal_empty_and_malformed() {
    assert_eq!(xml_unescape(""), "");
    assert_eq!(
        xml_unescape("Save &amp; Continue &lt;1&gt; &quot;ok&quot; &apos;y&apos;"),
        "Save & Continue <1> \"ok\" 'y'"
    );
    // Double-encoded &amp;lt; becomes &lt; because &amp; is unescaped last
    assert_eq!(xml_unescape("&amp;lt;"), "&lt;");
    // Malformed / unknown entities pass through unchanged
    assert_eq!(xml_unescape("&unknown; &amp"), "&unknown; &amp");
}

#[test]
fn android_parse_nodes_handles_normal_empty_and_malformed() {
    assert!(android_parse_nodes("").is_empty());
    assert!(android_parse_nodes("<hierarchy><node text=\"unclosed").is_empty());

    let xml = r#"
    <hierarchy rotation="0">
      <node text="" content-desc="" bounds="[0,0][100,100]" />
      <node text="Sign &amp; In" content-desc="login_btn" bounds="[100,200][300,400]" />
      <node text="" content-desc="Close &lt;X&gt;" bounds="[10,20][30,40]" />
      <node text="NoBounds" bounds="invalid" />
    </hierarchy>
    "#;
    let nodes = android_parse_nodes(xml);
    assert_eq!(nodes.len(), 3);
    assert_eq!(
        nodes[0],
        ("Sign & In".to_string(), "login_btn".to_string(), 200, 300)
    );
    assert_eq!(nodes[1], (String::new(), "Close <X>".to_string(), 20, 30));
    assert_eq!(nodes[2], ("NoBounds".to_string(), String::new(), -1, -1));
}

#[test]
fn collect_label_points_handles_normal_empty_and_malformed() {
    let mut pts = Vec::new();
    collect_label_points(&json!({}), "Submit", &mut pts);
    assert!(pts.is_empty());

    let tree = json!({
        "children": [
            {
                "label": "Submit Order",
                "frame": { "x": 10.0, "y": 20.0, "width": 100.0, "height": 40.0 }
            },
            {
                "identifier": "submit_secondary",
                "rect": { "x": 50.0, "y": 100.0, "width": 20.0, "height": 10.0 }
            },
            {
                "text": "Submit Invalid",
                "bounds": { "x": -5.0, "y": 10.0, "width": 0.0, "height": 10.0 }
            },
            {
                "title": "Submit NoFrame"
            }
        ]
    });
    collect_label_points(&tree, "Submit", &mut pts);
    assert_eq!(pts, vec![(60.0, 40.0)]);

    let mut pts2 = Vec::new();
    collect_label_points(&tree, "submit_secondary", &mut pts2);
    assert_eq!(pts2, vec![(60.0, 105.0)]);
}

#[test]
fn lease_key_for_handles_ios_android_and_missing_fields() {
    assert_eq!(
        lease_key_for(&json!({"platform": "ios", "udid": "UDID-1"})),
        "ios:UDID-1"
    );
    assert_eq!(
        lease_key_for(&json!({"platform": "ios", "id": "ID-FALLBACK"})),
        "ios:ID-FALLBACK"
    );
    assert_eq!(
        lease_key_for(&json!({"platform": "android", "serial": "emulator-5554"})),
        "android:emulator-5554"
    );
    assert_eq!(
        lease_key_for(&json!({"platform": "android", "avdName": "Pixel_8"})),
        "android-avd:Pixel_8"
    );
    assert_eq!(
        lease_key_for(&json!({"platform": "android", "id": "raw-id"})),
        "android:raw-id"
    );
    // Empty / malformed object defaults to ios:
    assert_eq!(lease_key_for(&json!({})), "ios:");
    assert_eq!(lease_key_for(&Value::Null), "ios:");
}

#[test]
fn shell_quote_and_safe_name_handle_edge_cases() {
    assert_eq!(shell_quote(""), "''");
    assert_eq!(shell_quote("./gradlew"), "'./gradlew'");
    assert_eq!(
        shell_quote("/path/with space/gradlew"),
        "'/path/with space/gradlew'"
    );
    assert_eq!(shell_quote("a 'quoted' path"), "'a '\\''quoted'\\'' path'");

    assert_eq!(safe_name("Hello World! /@#"), "Hello_World_____");
    assert_eq!(safe_name(""), "");
    let long = "a".repeat(80);
    let shortened = safe_name(&long);
    assert!(shortened.starts_with(&"a".repeat(40)));
    assert!(shortened.len() < long.len());
}

#[test]
fn device_and_build_output_parsers_handle_normal_empty_and_malformed() {
    assert!(parse_ios_simulators_json("").is_empty());
    assert!(parse_ios_simulators_json("not json").is_empty());
    let sims = parse_ios_simulators_json(&ios_simctl_list_json("U-1", "iPhone 16", "Shutdown"));
    assert_eq!(sims.len(), 1);
    assert_eq!(sims[0]["udid"], "U-1");
    assert_eq!(sims[0]["state"], "shutdown");
    assert_eq!(sims[0]["runtime"], "iOS  18 0");

    let (devs, serials) = parse_adb_devices_output(
        "List of devices attached\n* daemon started successfully\nemulator-5554 device product:sdk\n1234 offline\n",
    );
    assert_eq!(devs.len(), 1);
    assert_eq!(devs[0]["serial"], "emulator-5554");
    assert!(serials.contains("emulator-5554"));

    let avds = parse_emulator_avds_output(
        "INFO | Storing crashdata\nPixel_8_API_34\nSome line with spaces\n",
        &serials,
    );
    assert_eq!(avds.len(), 1);
    assert_eq!(avds[0]["avdName"], "Pixel_8_API_34");

    assert_eq!(
        parse_ios_screen_size_json(r#"{"screen":{"width":393.0,"height":852.0}}"#),
        (393.0, 852.0)
    );
    assert_eq!(parse_ios_screen_size_json("bad"), (402.0, 874.0));
    assert_eq!(
        parse_android_screen_size_output("Physical size: 1440 3120"),
        (1440.0, 3120.0)
    );
    assert_eq!(
        parse_android_screen_size_output("invalid"),
        (1080.0, 2400.0)
    );

    assert_eq!(
        parse_ios_describe_ui_text(
            r#"{"text":["Welcome"],"affordances":{"tap":{"names":["Continue"]}}}"#
        ),
        "Welcome\nContinue"
    );
    assert_eq!(parse_ios_describe_ui_text("plain text"), "plain text");

    assert_eq!(
        parse_xcodebuild_schemes_json(r#"{"workspace":{"schemes":["Other","MyApp"]}}"#, "MyApp"),
        Some("MyApp".into())
    );
    assert_eq!(
        parse_xcodebuild_schemes_json(r#"{"project":{"schemes":["First"]}}"#, "Other"),
        Some("First".into())
    );
    assert_eq!(parse_xcodebuild_schemes_json("not json", "MyApp"), None);

    let (pkg, act) = parse_aapt2_badging(
        "package: name='com.example.demo' versionCode='1'\nlaunchable-activity: name='.MainActivity' label='Demo'\n",
    );
    assert_eq!(pkg, "com.example.demo");
    assert_eq!(act.as_deref(), Some(".MainActivity"));
    assert_eq!(parse_aapt2_badging(""), (String::new(), None));
}

// ---------------------------------------------------------------------------
// 2. MobileEnv binary & SDK path discovery tests
// ---------------------------------------------------------------------------

#[test]
fn mobile_env_resolves_overrides_sdk_paths_and_fallbacks() {
    let env_override = FakeMobileEnv::default()
        .with_var("WORKSTATION_BAGUETTE_BIN", "/custom/baguette")
        .with_var("WORKSTATION_XCRUN_BIN", "/custom/xcrun")
        .with_var("WORKSTATION_ADB_BIN", "/custom/adb")
        .with_var("WORKSTATION_EMULATOR_BIN", "/custom/emulator");
    assert_eq!(baguette_bin_with(&env_override), "/custom/baguette");
    assert_eq!(xcrun_bin_with(&env_override), "/custom/xcrun");
    assert_eq!(adb_bin_with(&env_override), "/custom/adb");
    assert_eq!(emulator_bin_with(&env_override), "/custom/emulator");

    let env_sdk = FakeMobileEnv::default()
        .with_var("ANDROID_HOME", "/sdk/android")
        .with_dir("/sdk/android")
        .with_file("/sdk/android/platform-tools/adb")
        .with_file("/sdk/android/emulator/emulator")
        .with_var("PATH", "/usr/local/bin:/opt/bin")
        .with_file("/opt/bin/baguette")
        .with_file("/usr/bin/xcrun");
    assert_eq!(adb_bin_with(&env_sdk), "/sdk/android/platform-tools/adb");
    assert_eq!(
        emulator_bin_with(&env_sdk),
        "/sdk/android/emulator/emulator"
    );
    assert_eq!(
        android_home_with(&env_sdk),
        Some(PathBuf::from("/sdk/android"))
    );
    assert_eq!(baguette_bin_with(&env_sdk), "/opt/bin/baguette");
    assert_eq!(xcrun_bin_with(&env_sdk), "/usr/bin/xcrun");

    let env_empty = FakeMobileEnv::default();
    assert_eq!(baguette_bin_with(&env_empty), "baguette");
    assert_eq!(xcrun_bin_with(&env_empty), "xcrun");
    assert_eq!(adb_bin_with(&env_empty), "adb");
    assert_eq!(emulator_bin_with(&env_empty), "emulator");
    assert_eq!(android_home_with(&env_empty), None);
}

// ---------------------------------------------------------------------------
// 3. Lease contention, infra_busy, expired lease takeover, and boot fallbacks
// ---------------------------------------------------------------------------

#[tokio::test]
async fn acquire_session_reports_infra_busy_when_all_ios_sims_leased() {
    let (_tmp, store) = make_test_store().await;
    store
        .acquire_device("ios:SIM-BUSY", "other-task", 60_000)
        .await
        .expect("seed active lease");

    let runner = Arc::new(FakeCommandRunner::new(|prog, args, _, _| {
        if prog == "xcrun" && args.first().map(String::as_str) == Some("simctl") {
            return (
                0,
                ios_simctl_list_json("SIM-BUSY", "iPhone 16", "Shutdown").into_bytes(),
                String::new(),
                false,
            );
        }
        (0, Vec::new(), String::new(), false)
    }));
    let clock = Arc::new(FakeMobileClock::new(SystemClock.now_ms()));
    let ctx = MobileContext {
        runner,
        env: Arc::new(FakeMobileEnv::default()),
        clock: clock.clone(),
    };

    let spec = default_spec("ios");
    let res = run_mobile_verify_with_ctx(
        &store,
        "task-2",
        Path::new("/tmp"),
        &spec,
        &default_tools(),
        "A2",
        &ctx,
    )
    .await;

    assert_eq!(res.status, "infra_busy");
    assert!(!res.passed);
    assert!(res.summary.contains("infra_busy"));
    assert!(clock.sleeps().is_empty());
}

#[tokio::test]
async fn acquire_session_retries_with_fake_clock_until_lease_wait_timeout() {
    let (_tmp, store) = make_test_store().await;
    store
        .acquire_device("ios:SIM-LOCKED", "other-task", 60_000)
        .await
        .expect("seed active lease");

    let runner = Arc::new(FakeCommandRunner::new(|prog, args, _, _| {
        if prog == "xcrun" && args.first().map(String::as_str) == Some("simctl") {
            return (
                0,
                ios_simctl_list_json("SIM-LOCKED", "iPhone 16", "Shutdown").into_bytes(),
                String::new(),
                false,
            );
        }
        (0, Vec::new(), String::new(), false)
    }));
    let clock = Arc::new(FakeMobileClock::new(SystemClock.now_ms()));
    let ctx = MobileContext {
        runner,
        env: Arc::new(FakeMobileEnv::default()),
        clock: clock.clone(),
    };

    let mut spec = default_spec("ios");
    spec.device_id = Some("SIM-LOCKED".into());
    spec.lease_wait_ms = Some(3_000);

    let res = run_mobile_verify_with_ctx(
        &store,
        "task-waiter",
        Path::new("/tmp"),
        &spec,
        &default_tools(),
        "A2",
        &ctx,
    )
    .await;

    assert_eq!(res.status, "infra_busy");
    assert!(!res.passed);
    assert!(res.summary.contains("设备租约等待超时"));
    // 3 retries of 1s each, executed instantaneously via FakeMobileClock
    assert_eq!(clock.sleeps(), vec![Duration::from_secs(1); 3]);
}

#[tokio::test]
async fn acquire_session_takes_over_expired_lease() {
    let (_tmp, store) = make_test_store().await;
    // Negative TTL creates an already-expired lease held by another task
    store
        .acquire_device("ios:SIM-EXPIRED", "stale-task", -10_000)
        .await
        .expect("seed expired lease");

    let runner = Arc::new(FakeCommandRunner::new(|prog, args, _, _| {
        if prog == "xcrun" && args.get(1).map(String::as_str) == Some("list") {
            return (
                0,
                ios_simctl_list_json("SIM-EXPIRED", "iPhone 16", "Booted").into_bytes(),
                String::new(),
                false,
            );
        }
        if prog == "baguette" && args.first().map(String::as_str) == Some("describe-ui") {
            return (
                0,
                br#"{"screen":{"width":390.0,"height":844.0}}"#.to_vec(),
                String::new(),
                false,
            );
        }
        (0, Vec::new(), String::new(), false)
    }));
    let ctx = MobileContext {
        runner,
        env: Arc::new(FakeMobileEnv::default()),
        clock: Arc::new(FakeMobileClock::new(SystemClock.now_ms())),
    };

    let sess = acquire_session_with(
        &store,
        "task-new",
        &default_spec("ios"),
        &default_tools(),
        &ctx,
    )
    .await
    .expect("should take over expired lease");
    assert_eq!(sess.udid_or_serial, "SIM-EXPIRED");
    assert!(!sess.booted_by_us);
    assert_eq!((sess.screen_w, sess.screen_h), (390.0, 844.0));
}

#[tokio::test]
async fn ios_boot_falls_back_from_baguette_to_xcrun_simctl() {
    let (_tmp, store) = make_test_store().await;
    let runner = Arc::new(FakeCommandRunner::new(|prog, args, _, _| {
        if prog == "xcrun" && args.get(1).map(String::as_str) == Some("list") {
            return (
                0,
                ios_simctl_list_json("SIM-BOOT", "iPhone 16", "Shutdown").into_bytes(),
                String::new(),
                false,
            );
        }
        if prog == "baguette" && args.first().map(String::as_str) == Some("boot") {
            return (1, Vec::new(), "baguette boot unavailable".into(), false);
        }
        if prog == "xcrun" && args.get(1).map(String::as_str) == Some("boot") {
            return (0, Vec::new(), String::new(), false);
        }
        if prog == "xcrun" && args.get(1).map(String::as_str) == Some("bootstatus") {
            return (0, Vec::new(), String::new(), false);
        }
        (0, Vec::new(), String::new(), false)
    }));
    let ctx = MobileContext {
        runner: runner.clone(),
        env: Arc::new(FakeMobileEnv::default()),
        clock: Arc::new(FakeMobileClock::new(SystemClock.now_ms())),
    };

    let sess = acquire_session_with(
        &store,
        "task-boot",
        &default_spec("ios"),
        &default_tools(),
        &ctx,
    )
    .await
    .expect("fallback to simctl boot should succeed");
    assert!(sess.booted_by_us);

    let calls = runner.tool_calls();
    assert!(calls.iter().any(|(p, a)| p == "baguette" && a[0] == "boot"));
    assert!(
        calls
            .iter()
            .any(|(p, a)| p == "xcrun" && a[0] == "simctl" && a[1] == "boot")
    );
    assert!(
        calls
            .iter()
            .any(|(p, a)| p == "xcrun" && a[0] == "simctl" && a[1] == "bootstatus")
    );
}

#[tokio::test]
async fn ios_boot_double_failure_releases_lease() {
    let (_tmp, store) = make_test_store().await;
    let runner = Arc::new(FakeCommandRunner::new(|prog, args, _, _| {
        if prog == "xcrun" && args.get(1).map(String::as_str) == Some("list") {
            return (
                0,
                ios_simctl_list_json("SIM-FAIL", "iPhone 16", "Shutdown").into_bytes(),
                String::new(),
                false,
            );
        }
        if prog == "baguette" && args.first().map(String::as_str) == Some("boot") {
            return (1, Vec::new(), "baguette err".into(), false);
        }
        if prog == "xcrun" && args.get(1).map(String::as_str) == Some("boot") {
            return (1, Vec::new(), "simctl err".into(), false);
        }
        (0, Vec::new(), String::new(), false)
    }));
    let ctx = MobileContext {
        runner,
        env: Arc::new(FakeMobileEnv::default()),
        clock: Arc::new(FakeMobileClock::new(SystemClock.now_ms())),
    };

    let err = acquire_session_with(
        &store,
        "task-fail",
        &default_spec("ios"),
        &default_tools(),
        &ctx,
    )
    .await
    .err()
    .expect("both boot paths failing must error");
    assert!(err.contains("baguette err"));
    assert!(err.contains("simctl err"));

    // Lease must be released back to idle
    let devices = store.list_devices().await;
    let lease = devices
        .iter()
        .find(|d| d.device_id == "ios:SIM-FAIL")
        .expect("device record exists");
    assert_eq!(lease.state, "idle");
    assert!(lease.holder_task_id.is_none());
}

#[tokio::test]
async fn android_avd_boot_timeout_kills_process_group_and_releases_lease() {
    let (_tmp, store) = make_test_store().await;
    let runner = Arc::new(FakeCommandRunner::new(|prog, args, _, _| {
        if prog == "adb" && args.first().map(String::as_str) == Some("devices") {
            return (
                0,
                b"List of devices attached\n".to_vec(),
                String::new(),
                false,
            );
        }
        if prog == "emulator" && args.first().map(String::as_str) == Some("-list-avds") {
            return (0, b"Pixel_Test_AVD\n".to_vec(), String::new(), false);
        }
        if prog == "adb" && args.iter().any(|a| a == "sys.boot_completed") {
            return (0, b"0\n".to_vec(), String::new(), false);
        }
        (0, Vec::new(), String::new(), false)
    }));
    runner.push_spawn_result(Ok(9876));

    let clock = Arc::new(FakeMobileClock::new(SystemClock.now_ms()));
    let ctx = MobileContext {
        runner: runner.clone(),
        env: Arc::new(FakeMobileEnv::default()),
        clock: clock.clone(),
    };

    let err = acquire_session_with(
        &store,
        "task-avd-to",
        &default_spec("android"),
        &default_tools(),
        &ctx,
    )
    .await
    .err()
    .expect("boot timeout must return error");
    assert!(err.contains("Pixel_Test_AVD"));
    assert!(err.contains("启动超时"));

    // Must have sent SIGKILL (force=true) to spawned emulator process group
    assert_eq!(runner.killed(), vec![(9876, true)]);
    // Fake clock slept through the 150s timeout in 800ms increments with zero wall-clock wait
    assert!(clock.sleeps().len() >= 180);

    // Lease must be released back to idle
    let devices = store.list_devices().await;
    let lease = devices
        .iter()
        .find(|d| d.device_id == "android-avd:Pixel_Test_AVD")
        .expect("avd lease record exists");
    assert_eq!(lease.state, "idle");
    assert!(lease.holder_task_id.is_none());
}

#[tokio::test]
async fn android_avd_spawn_failure_releases_lease() {
    let (_tmp, store) = make_test_store().await;
    let runner = Arc::new(FakeCommandRunner::new(|prog, args, _, _| {
        if prog == "adb" && args.first().map(String::as_str) == Some("devices") {
            return (
                0,
                b"List of devices attached\n".to_vec(),
                String::new(),
                false,
            );
        }
        if prog == "emulator" && args.first().map(String::as_str) == Some("-list-avds") {
            return (0, b"Pixel_Broken\n".to_vec(), String::new(), false);
        }
        (0, Vec::new(), String::new(), false)
    }));
    runner.push_spawn_result(Err("No such file or directory".into()));

    let ctx = MobileContext {
        runner,
        env: Arc::new(FakeMobileEnv::default()),
        clock: Arc::new(FakeMobileClock::new(SystemClock.now_ms())),
    };

    let err = acquire_session_with(
        &store,
        "task-avd-err",
        &default_spec("android"),
        &default_tools(),
        &ctx,
    )
    .await
    .err()
    .expect("spawn error must fail");
    assert!(err.contains("无法启动 Android emulator"));
    let devices = store.list_devices().await;
    let lease = devices
        .iter()
        .find(|d| d.device_id == "android-avd:Pixel_Broken")
        .expect("avd lease exists");
    assert_eq!(lease.state, "idle");
}

// ---------------------------------------------------------------------------
// 4. iOS & Android build failure and success branches
// ---------------------------------------------------------------------------

#[tokio::test]
async fn build_ios_app_failure_and_success_branches() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let art_dir = tmp.path().join("artifacts");
    std::fs::create_dir_all(&art_dir).unwrap();

    // Case 1: Missing .xcworkspace / .xcodeproj
    let ctx_noop = MobileContext {
        runner: Arc::new(FakeCommandRunner::new(|_, _, _, _| {
            (0, Vec::new(), String::new(), false)
        })),
        env: Arc::new(FakeMobileEnv::default()),
        clock: Arc::new(FakeMobileClock::new(SystemClock.now_ms())),
    };
    let err = build_ios_app(
        tmp.path(),
        "SIM-1",
        &default_spec("ios"),
        &art_dir,
        &default_tools(),
        &ctx_noop,
    )
    .await
    .expect_err("missing project must error");
    assert!(err.contains("未找到 .xcworkspace 或 .xcodeproj"));

    // Create a fake Demo.xcodeproj directory
    std::fs::create_dir_all(tmp.path().join("Demo.xcodeproj")).unwrap();

    // Case 2: xcodebuild non-zero exit writes xcodebuild.log and returns error
    let ctx_fail = MobileContext {
        runner: Arc::new(FakeCommandRunner::new(|_, args, _, _| {
            if args.iter().any(|a| a == "-list") {
                return (
                    0,
                    br#"{"project":{"schemes":["Demo"]}}"#.to_vec(),
                    String::new(),
                    false,
                );
            }
            (
                65,
                b"CompileSwift failed".to_vec(),
                "error: cannot find 'Foo' in scope".into(),
                false,
            )
        })),
        env: Arc::new(FakeMobileEnv::default()),
        clock: Arc::new(FakeMobileClock::new(SystemClock.now_ms())),
    };
    let err = build_ios_app(
        tmp.path(),
        "SIM-1",
        &default_spec("ios"),
        &art_dir,
        &default_tools(),
        &ctx_fail,
    )
    .await
    .expect_err("xcodebuild failure must error");
    assert!(err.contains("xcodebuild exit=65"));
    assert!(art_dir.join("xcodebuild.log").is_file());

    // Case 3: xcodebuild succeeds but produces no .app
    let err = build_ios_app(
        tmp.path(),
        "SIM-1",
        &default_spec("ios"),
        &art_dir,
        &default_tools(),
        &ctx_noop,
    )
    .await
    .expect_err("missing .app must error");
    assert!(err.contains("找到 .app 产物"));

    // Case 4: xcodebuild succeeds with .app + Info.plist -> plutil resolves bundle id
    let app_dir = art_dir.join("derived-data/Build/Products/Debug-iphonesimulator/Demo.app");
    std::fs::create_dir_all(&app_dir).unwrap();
    std::fs::write(app_dir.join("Info.plist"), b"<plist/>").unwrap();
    let ctx_ok = MobileContext {
        runner: Arc::new(FakeCommandRunner::new(|prog, _, _, _| {
            if prog == "/usr/bin/plutil" {
                return (0, b"com.example.demo\n".to_vec(), String::new(), false);
            }
            (0, Vec::new(), String::new(), false)
        })),
        env: Arc::new(FakeMobileEnv::default()),
        clock: Arc::new(FakeMobileClock::new(SystemClock.now_ms())),
    };
    let (ap, bid) = build_ios_app(
        tmp.path(),
        "SIM-1",
        &default_spec("ios"),
        &art_dir,
        &default_tools(),
        &ctx_ok,
    )
    .await
    .expect("ios build should succeed");
    assert!(ap.ends_with("Demo.app"));
    assert_eq!(bid, "com.example.demo");
    assert_eq!(
        read_ios_bundle_id(&app_dir, &ctx_ok).await.as_deref(),
        Some("com.example.demo")
    );
}

#[tokio::test]
async fn build_android_apk_failure_timeout_and_success_branches() {
    let tmp = tempfile::tempdir().expect("tempdir");

    // Case 1: gradlew non-zero exit
    let runner_fail = Arc::new(FakeCommandRunner::new(|_, _, _, _| {
        (0, Vec::new(), String::new(), false)
    }));
    runner_fail.push_shell_outcome(CommandOutcome {
        command: "gradle :app:assembleDebug".into(),
        exit_code: 1,
        timed_out: false,
        cancelled: false,
        duration_ms: 50,
        stdout: "FAILURE: Build failed".into(),
        stderr: "Compilation error".into(),
    });
    let ctx_fail = MobileContext {
        runner: runner_fail,
        env: Arc::new(FakeMobileEnv::default()),
        clock: Arc::new(FakeMobileClock::new(SystemClock.now_ms())),
    };
    let err = build_android_apk(tmp.path(), &ctx_fail)
        .await
        .expect_err("gradle failure must error");
    assert!(err.contains("gradlew assembleDebug 失败 (exit=1, timeout=false)"));

    // Case 2: build succeeds but no .apk found
    let runner_empty = Arc::new(FakeCommandRunner::new(|_, _, _, _| {
        (0, Vec::new(), String::new(), false)
    }));
    let ctx_empty = MobileContext {
        runner: runner_empty,
        env: Arc::new(FakeMobileEnv::default()),
        clock: Arc::new(FakeMobileClock::new(SystemClock.now_ms())),
    };
    let err = build_android_apk(tmp.path(), &ctx_empty)
        .await
        .expect_err("missing apk must error");
    assert!(err.contains("未找到 .apk 文件"));

    // Case 3: build succeeds with .apk + fake aapt2
    let apk_path = tmp.path().join("app/build/outputs/apk/debug/app-debug.apk");
    std::fs::create_dir_all(apk_path.parent().unwrap()).unwrap();
    std::fs::write(&apk_path, b"PK\x03\x04").unwrap();

    let sdk_dir = tmp.path().join("android-sdk");
    let aapt2_path = sdk_dir.join("build-tools/34.0.0/aapt2");
    std::fs::create_dir_all(aapt2_path.parent().unwrap()).unwrap();
    std::fs::write(&aapt2_path, b"fake").unwrap();

    let runner_ok = Arc::new(FakeCommandRunner::new(|prog, _, _, _| {
        if prog.ends_with("aapt2") {
            return (
                0,
                b"package: name='com.example.app'\nlaunchable-activity: name='.HomeActivity'\n"
                    .to_vec(),
                String::new(),
                false,
            );
        }
        (0, Vec::new(), String::new(), false)
    }));
    let env_ok = FakeMobileEnv::default()
        .with_var("ANDROID_HOME", &sdk_dir.to_string_lossy())
        .with_dir(&sdk_dir);
    let ctx_ok = MobileContext {
        runner: runner_ok,
        env: Arc::new(env_ok),
        clock: Arc::new(FakeMobileClock::new(SystemClock.now_ms())),
    };
    let (apk, pkg, act) = build_android_apk(tmp.path(), &ctx_ok)
        .await
        .expect("android build should succeed");
    assert!(apk.ends_with("app-debug.apk"));
    assert_eq!(pkg, "com.example.app");
    assert_eq!(act.as_deref(), Some(".HomeActivity"));
}

// ---------------------------------------------------------------------------
// 5. Polling timeout & custom build_command policy block with fake clock
// ---------------------------------------------------------------------------

#[tokio::test]
async fn poll_text_times_out_deterministically_without_real_sleep() {
    let runner = Arc::new(FakeCommandRunner::new(|_, _, _, _| {
        (
            0,
            br#"{"text":["Loading..."]}"#.to_vec(),
            String::new(),
            false,
        )
    }));
    let clock = Arc::new(FakeMobileClock::new(SystemClock.now_ms()));
    let ctx = MobileContext {
        runner: runner.clone(),
        env: Arc::new(FakeMobileEnv::default()),
        clock: clock.clone(),
    };
    let sess = DeviceSession {
        platform: "ios".into(),
        device_key: "ios:SIM-1".into(),
        udid_or_serial: "SIM-1".into(),
        screen_w: 390.0,
        screen_h: 844.0,
        booted_by_us: false,
        child_pgid: 0,
        tools: default_tools(),
        runner,
    };

    let (ok, msg, _) = poll_text(&sess, "Dashboard", true, 1_200, &ctx).await;
    assert!(!ok);
    assert!(msg.contains("超时未找到预期文本 'Dashboard'"));
    assert_eq!(clock.sleeps(), vec![Duration::from_millis(400); 3]);
}

#[tokio::test]
async fn run_mobile_verify_reports_shell_policy_blocked_build_command() {
    let (_tmp, store) = make_test_store().await;
    let runner = Arc::new(FakeCommandRunner::new(|prog, args, _, _| {
        if prog == "xcrun" && args.get(1).map(String::as_str) == Some("list") {
            return (
                0,
                ios_simctl_list_json("SIM-POL", "iPhone 16", "Booted").into_bytes(),
                String::new(),
                false,
            );
        }
        (0, Vec::new(), String::new(), false)
    }));
    runner.push_shell_outcome(CommandOutcome {
        command: "rm -rf /".into(),
        exit_code: 126,
        timed_out: false,
        cancelled: false,
        duration_ms: 1,
        stdout: String::new(),
        stderr: "blocked by shell policy: high risk".into(),
    });
    let ctx = MobileContext {
        runner,
        env: Arc::new(FakeMobileEnv::default()),
        clock: Arc::new(FakeMobileClock::new(SystemClock.now_ms())),
    };

    let mut spec = default_spec("ios");
    spec.skip_build = Some(false);
    spec.build_command = Some("rm -rf /".into());

    let res = run_mobile_verify_with_ctx(
        &store,
        "task-pol",
        Path::new("/tmp"),
        &spec,
        &default_tools(),
        "A1",
        &ctx,
    )
    .await;

    assert_eq!(res.status, "failed");
    assert!(!res.passed);
    assert!(res.summary.contains("应用构建命令被安全策略拒绝"));
    assert_eq!(res.steps.len(), 1);
    assert_eq!(res.steps[0].action, "build");
    assert_eq!(res.steps[0].status, "failed");
}

#[tokio::test]
async fn run_install_phase_ios_confines_app_path_to_cwd_and_art_dir() {
    let (tmp, store) = make_test_store().await;
    let cwd = tmp.path().join("workspace");
    let outside = tmp.path().join("outside");
    let inside_app = cwd.join("build/Demo.app");
    let outside_app = outside.join("Evil.app");
    let git_app = cwd.join(".git/Evil.app");
    let ssh_app = cwd.join("build/.ssh/Secret.app");

    for dir in [&inside_app, &outside_app, &git_app, &ssh_app] {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("Info.plist"), b"plist").unwrap();
    }

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside_app, cwd.join("build/Escape.app")).unwrap();
        std::os::unix::fs::symlink(&git_app, cwd.join("build/GitLink.app")).unwrap();
    }

    let make_ios_runner = || {
        Arc::new(FakeCommandRunner::new(|prog, args, _, _| {
            if prog == "xcrun" && args.get(1).map(String::as_str) == Some("list") {
                return (
                    0,
                    ios_simctl_list_json("SIM-CONFINE", "iPhone 16", "Booted").into_bytes(),
                    String::new(),
                    false,
                );
            }
            if prog == "/usr/bin/plutil" {
                return (0, b"com.example.demo\n".to_vec(), String::new(), false);
            }
            (0, Vec::new(), String::new(), false)
        }))
    };

    // 1. Out-of-workspace, traversal, sensitive dir, and symlink escapes must fail closed
    //    before invoking /usr/bin/plutil or xcrun simctl install.
    let mut bad_paths: Vec<String> = vec![
        outside_app.to_string_lossy().into_owned(),
        "../outside/Evil.app".into(),
        ".git/Evil.app".into(),
        "build/.ssh/Secret.app".into(),
    ];
    #[cfg(unix)]
    {
        bad_paths.push("build/Escape.app".into());
        bad_paths.push("build/GitLink.app".into());
    }

    for (idx, bad) in bad_paths.iter().enumerate() {
        let runner = make_ios_runner();
        let ctx = MobileContext {
            runner: runner.clone(),
            env: Arc::new(FakeMobileEnv::default()),
            clock: Arc::new(FakeMobileClock::new(SystemClock.now_ms())),
        };
        let mut spec = default_spec("ios");
        spec.skip_build = Some(true);
        spec.skip_install = Some(false);
        spec.skip_launch = Some(true);
        spec.shutdown_after = Some(false);
        spec.app_path = Some(bad.clone());

        let res = run_mobile_verify_with_ctx(
            &store,
            &format!("ios-bad-{}", idx),
            &cwd,
            &spec,
            &default_tools(),
            "A2",
            &ctx,
        )
        .await;

        assert!(!res.passed, "expected rejection for appPath={}", bad);
        assert!(
            res.summary.contains("workspace_root_forbidden"),
            "appPath={} summary={}",
            bad,
            res.summary
        );
        let calls = runner.tool_calls();
        assert!(
            !calls.iter().any(|(prog, _)| prog == "/usr/bin/plutil"),
            "plutil must not be invoked for rejected appPath={}: {:?}",
            bad,
            calls
        );
        assert!(
            !calls.iter().any(|(prog, args)| prog == "xcrun"
                && args.get(1).map(String::as_str) == Some("install")),
            "simctl install must not be invoked for rejected appPath={}: {:?}",
            bad,
            calls
        );
    }

    // 2. Valid workspace-relative appPath succeeds and passes canonicalized paths to plutil & simctl install.
    let runner_rel = make_ios_runner();
    let ctx_rel = MobileContext {
        runner: runner_rel.clone(),
        env: Arc::new(FakeMobileEnv::default()),
        clock: Arc::new(FakeMobileClock::new(SystemClock.now_ms())),
    };
    let mut spec_rel = default_spec("ios");
    spec_rel.skip_build = Some(true);
    spec_rel.skip_install = Some(false);
    spec_rel.skip_launch = Some(true);
    spec_rel.shutdown_after = Some(false);
    spec_rel.app_path = Some("build/Demo.app".into());

    let res_rel = run_mobile_verify_with_ctx(
        &store,
        "ios-good-rel",
        &cwd,
        &spec_rel,
        &default_tools(),
        "A2",
        &ctx_rel,
    )
    .await;
    assert!(
        res_rel.passed,
        "expected relative appPath to pass: {:?}",
        res_rel
    );
    let canon_inside = std::fs::canonicalize(&inside_app)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let calls_rel = runner_rel.tool_calls();
    assert!(
        calls_rel.iter().any(|(prog, args)| {
            prog == "xcrun"
                && args
                    == &[
                        "simctl".to_string(),
                        "install".to_string(),
                        "SIM-CONFINE".to_string(),
                        canon_inside.clone(),
                    ]
        }),
        "expected canonicalized simctl install call: {:?}",
        calls_rel
    );
    assert!(
        calls_rel.iter().any(|(prog, args)| {
            prog == "/usr/bin/plutil"
                && args
                    .last()
                    .is_some_and(|p| p == &format!("{}/Info.plist", canon_inside))
        }),
        "expected canonicalized plutil call: {:?}",
        calls_rel
    );

    // 3. Server-built artifact inside art_dir is accepted.
    let art_task_id = "ios-good-art";
    let art_app = store
        .artifacts_dir()
        .join(art_task_id)
        .join("derived-data/Build/Products/Debug-iphonesimulator/Built.app");
    std::fs::create_dir_all(&art_app).unwrap();
    std::fs::write(art_app.join("Info.plist"), b"plist").unwrap();

    let runner_art = make_ios_runner();
    let ctx_art = MobileContext {
        runner: runner_art.clone(),
        env: Arc::new(FakeMobileEnv::default()),
        clock: Arc::new(FakeMobileClock::new(SystemClock.now_ms())),
    };
    let mut spec_art = default_spec("ios");
    spec_art.skip_build = Some(true);
    spec_art.skip_install = Some(false);
    spec_art.skip_launch = Some(true);
    spec_art.shutdown_after = Some(false);
    spec_art.app_path = Some(art_app.to_string_lossy().into_owned());

    let res_art = run_mobile_verify_with_ctx(
        &store,
        art_task_id,
        &cwd,
        &spec_art,
        &default_tools(),
        "A2",
        &ctx_art,
    )
    .await;
    assert!(
        res_art.passed,
        "expected art_dir appPath to pass: {:?}",
        res_art
    );
    let canon_art = std::fs::canonicalize(&art_app)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(
        runner_art.tool_calls().iter().any(|(prog, args)| {
            prog == "xcrun"
                && args
                    == &[
                        "simctl".to_string(),
                        "install".to_string(),
                        "SIM-CONFINE".to_string(),
                        canon_art.clone(),
                    ]
        }),
        "expected canonicalized art_dir simctl install call"
    );

    // 4. Symlinked Info.plist inside an otherwise valid .app must not invoke /usr/bin/plutil.
    #[cfg(unix)]
    {
        let plist_escape_app = cwd.join("build/SymlinkPlist.app");
        std::fs::create_dir_all(&plist_escape_app).unwrap();
        std::os::unix::fs::symlink(
            outside_app.join("Info.plist"),
            plist_escape_app.join("Info.plist"),
        )
        .unwrap();
        let runner_plist = make_ios_runner();
        let ctx_plist = MobileContext {
            runner: runner_plist.clone(),
            env: Arc::new(FakeMobileEnv::default()),
            clock: Arc::new(FakeMobileClock::new(SystemClock.now_ms())),
        };
        assert!(
            read_ios_bundle_id(&plist_escape_app, &ctx_plist)
                .await
                .is_none()
        );
        assert!(
            runner_plist.tool_calls().is_empty(),
            "plutil must not be invoked when Info.plist escapes .app"
        );
    }
}

#[tokio::test]
async fn run_install_phase_android_confines_apk_path_to_cwd_and_art_dir() {
    let (tmp, store) = make_test_store().await;
    let cwd = tmp.path().join("workspace");
    let outside = tmp.path().join("outside");
    let inside_apk = cwd.join("app/build/outputs/apk/debug/app-debug.apk");
    let outside_apk = outside.join("evil.apk");
    let git_apk = cwd.join(".git/evil.apk");
    let ssh_apk = cwd.join("build/.ssh/evil.apk");

    for f in [&inside_apk, &outside_apk, &git_apk, &ssh_apk] {
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, b"PK\x03\x04").unwrap();
    }

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside_apk, cwd.join("app/escape.apk")).unwrap();
        std::os::unix::fs::symlink(&git_apk, cwd.join("app/git-link.apk")).unwrap();
    }

    let make_android_runner = || {
        Arc::new(FakeCommandRunner::new(|prog, args, _, _| {
            if prog == "adb" && args.first().map(String::as_str) == Some("devices") {
                return (
                    0,
                    b"List of devices attached\nemulator-5554\tdevice product:sdk\n".to_vec(),
                    String::new(),
                    false,
                );
            }
            if prog == "adb" && args.iter().any(|a| a == "getprop") {
                return (0, b"1\n".to_vec(), String::new(), false);
            }
            if prog == "adb" && args.iter().any(|a| a == "wm") {
                return (
                    0,
                    b"Physical size: 1080x2400\n".to_vec(),
                    String::new(),
                    false,
                );
            }
            (0, b"Success\n".to_vec(), String::new(), false)
        }))
    };

    // 1. Reject absolute outside path, parent traversal, sensitive dir, and symlink escapes
    let mut bad_paths: Vec<String> = vec![
        outside_apk.to_string_lossy().into_owned(),
        "../outside/evil.apk".into(),
        ".git/evil.apk".into(),
        "build/.ssh/evil.apk".into(),
    ];
    #[cfg(unix)]
    {
        bad_paths.push("app/escape.apk".into());
        bad_paths.push("app/git-link.apk".into());
    }

    for (idx, bad) in bad_paths.iter().enumerate() {
        let runner = make_android_runner();
        let ctx = MobileContext {
            runner: runner.clone(),
            env: Arc::new(FakeMobileEnv::default()),
            clock: Arc::new(FakeMobileClock::new(SystemClock.now_ms())),
        };
        let mut spec = default_spec("android");
        spec.device_id = Some("emulator-5554".into());
        spec.skip_build = Some(true);
        spec.skip_install = Some(false);
        spec.skip_launch = Some(true);
        spec.shutdown_after = Some(false);
        spec.apk_path = Some(bad.clone());

        let res = run_mobile_verify_with_ctx(
            &store,
            &format!("android-bad-{}", idx),
            &cwd,
            &spec,
            &default_tools(),
            "A2",
            &ctx,
        )
        .await;

        assert!(!res.passed, "expected rejection for apkPath={}", bad);
        assert!(
            res.summary.contains("workspace_root_forbidden"),
            "apkPath={} summary={}",
            bad,
            res.summary
        );
        let calls = runner.tool_calls();
        assert!(
            !calls
                .iter()
                .any(|(prog, args)| prog == "adb" && args.iter().any(|a| a == "install")),
            "adb install must not be invoked for rejected apkPath={}: {:?}",
            bad,
            calls
        );
    }

    // 2. Valid workspace-relative apkPath succeeds and passes canonicalized path to adb install -r.
    let runner_rel = make_android_runner();
    let ctx_rel = MobileContext {
        runner: runner_rel.clone(),
        env: Arc::new(FakeMobileEnv::default()),
        clock: Arc::new(FakeMobileClock::new(SystemClock.now_ms())),
    };
    let mut spec_rel = default_spec("android");
    spec_rel.device_id = Some("emulator-5554".into());
    spec_rel.skip_build = Some(true);
    spec_rel.skip_install = Some(false);
    spec_rel.skip_launch = Some(true);
    spec_rel.shutdown_after = Some(false);
    spec_rel.apk_path = Some("app/build/outputs/apk/debug/app-debug.apk".into());

    let res_rel = run_mobile_verify_with_ctx(
        &store,
        "android-good-rel",
        &cwd,
        &spec_rel,
        &default_tools(),
        "A2",
        &ctx_rel,
    )
    .await;
    assert!(
        res_rel.passed,
        "expected relative apkPath to pass: {:?}",
        res_rel
    );
    let canon_inside = std::fs::canonicalize(&inside_apk)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(
        runner_rel.tool_calls().iter().any(|(prog, args)| {
            prog == "adb"
                && args
                    == &[
                        "-s".to_string(),
                        "emulator-5554".to_string(),
                        "install".to_string(),
                        "-r".to_string(),
                        canon_inside.clone(),
                    ]
        }),
        "expected canonicalized adb install call: {:?}",
        runner_rel.tool_calls()
    );

    // 3. Server-built artifact inside art_dir is accepted.
    let art_task_id = "android-good-art";
    let art_apk = store
        .artifacts_dir()
        .join(art_task_id)
        .join("app-built.apk");
    std::fs::create_dir_all(art_apk.parent().unwrap()).unwrap();
    std::fs::write(&art_apk, b"PK\x03\x04").unwrap();

    let runner_art = make_android_runner();
    let ctx_art = MobileContext {
        runner: runner_art.clone(),
        env: Arc::new(FakeMobileEnv::default()),
        clock: Arc::new(FakeMobileClock::new(SystemClock.now_ms())),
    };
    let mut spec_art = default_spec("android");
    spec_art.device_id = Some("emulator-5554".into());
    spec_art.skip_build = Some(true);
    spec_art.skip_install = Some(false);
    spec_art.skip_launch = Some(true);
    spec_art.shutdown_after = Some(false);
    spec_art.apk_path = Some(art_apk.to_string_lossy().into_owned());

    let res_art = run_mobile_verify_with_ctx(
        &store,
        art_task_id,
        &cwd,
        &spec_art,
        &default_tools(),
        "A2",
        &ctx_art,
    )
    .await;
    assert!(
        res_art.passed,
        "expected art_dir apkPath to pass: {:?}",
        res_art
    );
    let canon_art = std::fs::canonicalize(&art_apk)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(
        runner_art.tool_calls().iter().any(|(prog, args)| {
            prog == "adb"
                && args
                    == &[
                        "-s".to_string(),
                        "emulator-5554".to_string(),
                        "install".to_string(),
                        "-r".to_string(),
                        canon_art.clone(),
                    ]
        }),
        "expected canonicalized art_dir adb install call"
    );
}
