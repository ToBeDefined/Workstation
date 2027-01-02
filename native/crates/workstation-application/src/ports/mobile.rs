use super::BoxFuture;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::Duration;
use workstation_protocol::{
    DeviceLease, MobileRunEvidence, MobileRunResult, MobileVerifyCompletedEvent,
};

pub type PortFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Raw output from executing an external mobile CLI tool:
/// `(exit_code, stdout_bytes, stderr_text, timed_out)`.
pub type ToolRawOutput = (i64, Vec<u8>, String, bool);

/// Text output from executing an external mobile CLI tool:
/// `(exit_code, stdout_text, stderr_text, timed_out)`.
pub type ToolTextOutput = (i64, String, String, bool);

#[derive(Debug, Clone)]
pub struct CommandOutcome {
    pub command: String,
    pub exit_code: i64,
    pub timed_out: bool,
    pub cancelled: bool,
    pub duration_ms: i64,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, Clone, Default)]
pub struct MobileToolBins {
    pub baguette: Option<String>,
    pub xcrun: Option<String>,
    pub adb: Option<String>,
    pub emulator: Option<String>,
}

/// Abstracts policy-checked shell command execution for mobile build commands.
pub trait MobileShellRunner: Send + Sync {
    fn run_shell_with_policy<'a>(
        &'a self,
        command: &'a str,
        cwd: &'a Path,
        timeout_ms: u64,
        autonomy_profile: &'a str,
    ) -> PortFuture<'a, CommandOutcome>;
}

/// Abstracts subprocess execution, background emulator spawning, and process-group teardown.
pub trait MobileCommandRunner: Send + Sync {
    fn run_tool_raw<'a>(
        &'a self,
        program: &'a str,
        args: &'a [String],
        timeout_ms: u64,
        cwd: Option<&'a Path>,
    ) -> PortFuture<'a, ToolRawOutput>;

    fn run_shell_with_policy<'a>(
        &'a self,
        command: &'a str,
        cwd: &'a Path,
        timeout_ms: u64,
        autonomy_profile: &'a str,
    ) -> PortFuture<'a, CommandOutcome>;

    fn spawn_background(&self, program: &str, args: &[String]) -> Result<i32, String>;

    fn kill_process_group(&self, pgid: i32, force: bool);
}

/// Abstracts environment variable lookups and filesystem path existence checks
/// for mobile tool binary and SDK path discovery.
pub trait MobileEnv: Send + Sync {
    fn var(&self, key: &str) -> Option<String>;

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }
}

/// Abstracts wall-clock timestamps, monotonic deadlines, and async sleeps.
pub trait MobileClock: Send + Sync {
    fn now_epoch_ms(&self) -> i64;
    fn now_monotonic_ms(&self) -> u64;
    fn sleep(&self, duration: Duration) -> PortFuture<'_, ()>;

    fn deadline_after(&self, timeout_ms: u64) -> u64 {
        self.now_monotonic_ms().saturating_add(timeout_ms)
    }

    fn is_past_deadline(&self, deadline_ms: u64) -> bool {
        self.now_monotonic_ms() >= deadline_ms
    }

    fn elapsed_ms(&self, start_monotonic_ms: u64) -> i64 {
        self.now_monotonic_ms().saturating_sub(start_monotonic_ms) as i64
    }
}

/// Abstracts device lease queries and lease acquisition/release.
pub trait MobileDeviceLeaseStore: Send + Sync {
    fn list_devices(&self) -> PortFuture<'_, Vec<DeviceLease>>;
    fn acquire_device<'a>(
        &'a self,
        device_id: &'a str,
        task_id: &'a str,
        ttl_ms: i64,
    ) -> BoxFuture<'a, DeviceLease>;
    fn release_device<'a>(&'a self, device_id: &'a str, task_id: &'a str) -> BoxFuture<'a, ()>;
    fn upsert_devices(&self, devices: Vec<DeviceLease>) -> BoxFuture<'_, Vec<DeviceLease>>;
}

/// Abstracts mobile verification artifact directory, run persistence, and event emission.
pub trait MobileRunPersistence: Send + Sync {
    fn artifacts_dir(&self) -> PathBuf;
    fn insert_mobile_run<'a>(
        &'a self,
        run: &'a MobileRunResult,
        evidence: &'a MobileRunEvidence,
    ) -> BoxFuture<'a, ()>;
    fn append_mobile_event<'a>(
        &'a self,
        task_id: Option<String>,
        run_id: Option<String>,
        kind: &'a str,
        payload: MobileVerifyCompletedEvent,
    ) -> BoxFuture<'a, ()>;
}

/// Combined store capability required by the end-to-end mobile verification runner.
pub trait MobileStore: MobileDeviceLeaseStore + MobileRunPersistence {}
impl<T: MobileDeviceLeaseStore + MobileRunPersistence + ?Sized> MobileStore for T {}
