mod hunk_validation;
pub use hunk_validation::*;
mod github_comments;
pub use github_comments::*;
mod apply_base;
mod branch_metadata;
mod branch_push;
mod checkpoints;
mod diff;
mod diff_io;
mod github_pr;
mod github_response;
mod index_hunk;
#[cfg(test)]
mod tests;
mod tree_files;
mod worktree;

pub use apply_base::*;
pub use branch_metadata::*;
pub use branch_push::*;
pub use checkpoints::*;
pub use diff::*;
pub use diff_io::*;
pub use github_pr::*;
use github_response::*;
pub use index_hunk::*;
pub use tree_files::*;
pub use worktree::*;

use crate::types::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::process::Command;
use workstation_git_cmd::{GitCommandProfile, HardenedGitCommand};

/// Local trust opt-ins for write Git operations (`repo.commit` and `repo.push`).
/// Both default to `false` (strict hardening).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GitTrustOptions {
    pub allow_hooks: bool,
    pub allow_custom_ssh_command: bool,
}

pub(super) fn build_tokio_git_command(
    cwd: &Path,
    args: &[&str],
    envs: &[(&str, &str)],
    profile: GitCommandProfile,
) -> Command {
    let std_cmd = HardenedGitCommand::new(cwd, profile)
        .args(args)
        .envs(envs.iter().copied())
        .build_std();
    Command::from(std_cmd)
}

pub(super) enum GhCommandOutcome {
    Output {
        success: bool,
        stdout: String,
        stderr: String,
    },
    NotFound,
    SpawnError(String),
    TimedOut,
}

pub(super) trait CommandRunner {
    async fn run_git_with_profile(
        &self,
        cwd: &Path,
        args: &[&str],
        envs: &[(&str, &str)],
        profile: GitCommandProfile,
        timeout_ms: u64,
    ) -> (i64, String, String);

    async fn run_git_with_env(
        &self,
        cwd: &Path,
        args: &[&str],
        envs: &[(&str, &str)],
        timeout_ms: u64,
    ) -> (i64, String, String) {
        self.run_git_with_profile(cwd, args, envs, GitCommandProfile::read_only(), timeout_ms)
            .await
    }

    async fn run_git(&self, cwd: &Path, args: &[&str], timeout_ms: u64) -> (i64, String, String) {
        self.run_git_with_env(cwd, args, &[], timeout_ms).await
    }

    async fn run_gh(&self, cwd: &Path, args: &[&str], timeout_ms: u64) -> GhCommandOutcome;

    async fn is_git_repo(&self, cwd: &Path) -> bool {
        let (code, _, _) = self
            .run_git(cwd, &["rev-parse", "--is-inside-work-tree"], 10_000)
            .await;
        code == 0
    }
}

pub(super) struct TokioCommandRunner;

impl CommandRunner for TokioCommandRunner {
    async fn run_git_with_profile(
        &self,
        cwd: &Path,
        args: &[&str],
        envs: &[(&str, &str)],
        profile: GitCommandProfile,
        timeout_ms: u64,
    ) -> (i64, String, String) {
        #[cfg(test)]
        let _ = TEST_GIT_SPAWN_COUNT.try_with(|c| {
            c.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        });
        let mut cmd = build_tokio_git_command(cwd, args, envs, profile);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let res =
            tokio::time::timeout(std::time::Duration::from_millis(timeout_ms), cmd.output()).await;
        match res {
            Ok(Ok(out)) => (
                out.status.code().unwrap_or(-1) as i64,
                String::from_utf8_lossy(&out.stdout).into_owned(),
                String::from_utf8_lossy(&out.stderr).into_owned(),
            ),
            Ok(Err(e)) => (127, String::new(), e.to_string()),
            Err(_) => (-9, String::new(), "git command timed out".into()),
        }
    }

    async fn run_gh(&self, cwd: &Path, args: &[&str], timeout_ms: u64) -> GhCommandOutcome {
        let gh_bin = std::env::var("WORKSTATION_GH_BIN")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "gh".to_string());

        let mut cmd = Command::new(&gh_bin);
        cmd.current_dir(cwd)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GH_PROMPT_DISABLED", "1");

        match tokio::time::timeout(std::time::Duration::from_millis(timeout_ms), cmd.output()).await
        {
            Ok(Ok(out)) => GhCommandOutcome::Output {
                success: out.status.success(),
                stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            },
            Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => GhCommandOutcome::NotFound,
            Ok(Err(e)) => GhCommandOutcome::SpawnError(e.to_string()),
            Err(_) => GhCommandOutcome::TimedOut,
        }
    }

    async fn is_git_repo(&self, cwd: &Path) -> bool {
        let cwd = cwd.to_path_buf();
        tokio::task::spawn_blocking(move || is_git_repo_in_process(&cwd))
            .await
            .unwrap_or(false)
    }
}

pub async fn run_git(cwd: &Path, args: &[&str], timeout_ms: u64) -> (i64, String, String) {
    run_git_with_env(cwd, args, &[], timeout_ms).await
}

#[cfg(test)]
tokio::task_local! {
    static TEST_GIT_SPAWN_COUNT: std::sync::atomic::AtomicUsize;
}

pub async fn run_git_with_env(
    cwd: &Path,
    args: &[&str],
    envs: &[(&str, &str)],
    timeout_ms: u64,
) -> (i64, String, String) {
    TokioCommandRunner
        .run_git_with_env(cwd, args, envs, timeout_ms)
        .await
}

pub async fn run_git_with_profile(
    cwd: &Path,
    args: &[&str],
    envs: &[(&str, &str)],
    profile: GitCommandProfile,
    timeout_ms: u64,
) -> (i64, String, String) {
    TokioCommandRunner
        .run_git_with_profile(cwd, args, envs, profile, timeout_ms)
        .await
}
