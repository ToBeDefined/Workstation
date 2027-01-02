use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufReader, Cursor};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::sync::Semaphore;
use workstation_log_digest::{DigestLimits, LogDigestAccumulator};

pub const VERIFY_TIMEOUT_MS: u64 = 10 * 60_000;
pub(super) const MAX_CAPTURE_BYTES: usize = 2 * 1024 * 1024;
pub const TREE_HASH_MAX_CONCURRENCY: usize = 2;

pub fn tree_hash_semaphore() -> &'static Arc<Semaphore> {
    static SEM: OnceLock<Arc<Semaphore>> = OnceLock::new();
    SEM.get_or_init(|| Arc::new(Semaphore::new(TREE_HASH_MAX_CONCURRENCY)))
}

pub use workstation_application::ports::CommandOutcome;

pub(crate) fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'@' | b':' | b'-')
        })
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

mod detect;
mod protected;
mod runner;

pub use detect::{detect_verify_commands, tree_hash_of};
pub(crate) use detect::{detect_verify_commands_async, extract_script_protected_paths};
pub(crate) use protected::check_and_restore_protected_async;
pub use protected::{ProtectedSnapshot, snapshot_protected_async};
pub use runner::{VerificationRunResult, execute_verification, run_shell_capture_with_policy};
pub(crate) use runner::{
    execute_verification_with_policy, run_shell_capture, write_artifact_async,
};

#[cfg(test)]
pub(in crate::verify) use detect::is_valid_xcode_scheme_stem;
#[cfg(test)]
pub(crate) use protected::{check_and_restore_protected, snapshot_protected};
#[cfg(test)]
pub(in crate::verify) use runner::resolve_shell_with;

#[cfg(test)]
mod tests;
