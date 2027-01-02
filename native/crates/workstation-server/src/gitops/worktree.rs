use super::*;

pub(super) const MAX_GITDIR_FILE_BYTES: u64 = 64 * 1024;

pub(super) fn is_valid_git_dir(git_dir: &Path) -> bool {
    git_dir.is_dir() && git_dir.join("HEAD").is_file()
}

pub(super) fn parse_gitdir_file(dot_git_file: &Path, parent_dir: &Path) -> Option<PathBuf> {
    let meta = std::fs::metadata(dot_git_file).ok()?;
    if !meta.is_file() || meta.len() > MAX_GITDIR_FILE_BYTES {
        return None;
    }
    let content = std::fs::read_to_string(dot_git_file).ok()?;
    let first_line = content.lines().next()?;
    let raw_target = first_line.strip_prefix("gitdir:")?.trim();
    if raw_target.is_empty() {
        return None;
    }
    let target_path = Path::new(raw_target);
    if target_path.is_absolute() {
        Some(target_path.to_path_buf())
    } else {
        Some(parent_dir.join(target_path))
    }
}

pub(crate) fn is_git_repo_in_process(cwd: &Path) -> bool {
    let Ok(canon) = std::fs::canonicalize(cwd) else {
        return false;
    };
    if !canon.is_dir() {
        return false;
    }
    if canon
        .components()
        .any(|c| matches!(c, std::path::Component::Normal(name) if name == ".git"))
    {
        return false;
    }

    for dir in canon.ancestors() {
        let dot_git = dir.join(".git");
        let Ok(meta) = std::fs::metadata(&dot_git) else {
            continue;
        };
        if meta.is_dir() {
            if dot_git.join("HEAD").is_file() {
                return true;
            }
            continue;
        }
        if meta.is_file() {
            return parse_gitdir_file(&dot_git, dir)
                .is_some_and(|target| is_valid_git_dir(&target));
        }
    }
    false
}

pub(super) async fn is_git_repo_with_runner(runner: &impl CommandRunner, cwd: &Path) -> bool {
    runner.is_git_repo(cwd).await
}

pub async fn is_git_repo(cwd: &Path) -> bool {
    is_git_repo_with_runner(&TokioCommandRunner, cwd).await
}

pub async fn create_worktree(repo_cwd: &Path, target_dir: &Path) -> RpcResult<String> {
    if let Some(parent) = target_dir.parent() {
        std::fs::create_dir_all(parent).map_err(internal_err)?;
    }
    let t = target_dir.to_string_lossy().to_string();
    let (code, _out, err) = run_git(
        repo_cwd,
        &["worktree", "add", "--detach", &t, "HEAD"],
        60_000,
    )
    .await;
    if code != 0 {
        return Err(RpcError::new(
            "WORKSPACE_ERROR",
            format!("git worktree add failed: {}", err),
        )
        .with_reason("worktree_create_failed"));
    }
    Ok(t)
}

pub async fn remove_worktree(repo_cwd: &Path, target_dir: &Path) {
    let t = target_dir.to_string_lossy().to_string();
    let _ = run_git(repo_cwd, &["worktree", "remove", "--force", &t], 60_000).await;
}

/// Creates a detached worktree at `target_dir` and restores `tree_oid` inside it without
/// mutating `repo_cwd`. Cleans up `target_dir` and its git worktree entry if restoration fails.
pub async fn create_worktree_from_tree(
    repo_cwd: &Path,
    target_dir: &Path,
    home: &Path,
    task_id: &str,
    tree_oid: &str,
) -> RpcResult<String> {
    let wt_path = create_worktree(repo_cwd, target_dir).await?;
    if let Err(err) = restore_checkpoint_snapshot(target_dir, home, task_id, tree_oid).await {
        remove_worktree(repo_cwd, target_dir).await;
        if target_dir.exists() {
            let _ = std::fs::remove_dir_all(target_dir);
        }
        return Err(err);
    }
    Ok(wt_path)
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeInspection {
    pub exists: bool,
    pub dirty_count: i64,
    pub untracked_count: i64,
    pub staged_count: i64,
    pub unstaged_count: i64,
    pub ahead_of_repo_head: i64,
    pub branch: Option<String>,
    pub detached: bool,
    pub clean: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeRemovalResult {
    pub removed: bool,
    pub pruned: bool,
    pub already_missing: bool,
}

/// Resolve the parent repository root for a git worktree by inspecting its `.git`
/// gitdir file or falling back to `git rev-parse --git-common-dir`.
pub async fn resolve_worktree_repo_root(worktree_path: &Path) -> Option<PathBuf> {
    let dot_git = worktree_path.join(".git");
    if dot_git.is_file()
        && let Some(gitdir) = parse_gitdir_file(&dot_git, worktree_path)
    {
        // Typical worktree gitdir: <repo>/.git/worktrees/<name>
        if let Some(worktrees_dir) = gitdir.parent()
            && worktrees_dir.file_name().and_then(|n| n.to_str()) == Some("worktrees")
            && let Some(dot_git_dir) = worktrees_dir.parent()
            && dot_git_dir.file_name().and_then(|n| n.to_str()) == Some(".git")
            && let Some(repo_root) = dot_git_dir.parent()
        {
            return Some(repo_root.to_path_buf());
        }
    }
    if tokio::fs::try_exists(worktree_path).await.unwrap_or(false) {
        let (code, out, _) =
            run_git(worktree_path, &["rev-parse", "--git-common-dir"], 10_000).await;
        if code == 0 {
            let trimmed = out.trim();
            if !trimmed.is_empty() {
                let common = PathBuf::from(trimmed);
                let resolved = if common.is_absolute() {
                    common
                } else {
                    worktree_path.join(common)
                };
                let canon = tokio::fs::canonicalize(&resolved).await.unwrap_or(resolved);
                if canon.file_name().and_then(|n| n.to_str()) == Some(".git")
                    && let Some(parent) = canon.parent()
                {
                    return Some(parent.to_path_buf());
                }
            }
        }
    }
    None
}

/// Inspect a worktree for existence, dirty/untracked files, branch state, and commits ahead
/// of the main repository `HEAD`.
pub async fn inspect_worktree(
    repo_root: Option<&Path>,
    worktree_path: &Path,
) -> WorktreeInspection {
    if !tokio::fs::try_exists(worktree_path).await.unwrap_or(false) {
        return WorktreeInspection {
            exists: false,
            dirty_count: 0,
            untracked_count: 0,
            staged_count: 0,
            unstaged_count: 0,
            ahead_of_repo_head: 0,
            branch: None,
            detached: false,
            clean: true,
        };
    }

    let (status_code, status_out, _) = run_git(
        worktree_path,
        &[
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--untracked-files=all",
        ],
        15_000,
    )
    .await;

    let parsed = if status_code == 0 {
        parse_porcelain_v2_status(&status_out)
    } else {
        PorcelainV2Status::default()
    };

    let resolved_root = match repo_root {
        Some(r) => Some(r.to_path_buf()),
        None => resolve_worktree_repo_root(worktree_path).await,
    };

    let mut ahead_of_repo_head = 0i64;
    if let Some(root) = resolved_root.as_deref() {
        let (head_code, head_out, _) =
            run_git(root, &["rev-parse", "--verify", "HEAD"], 10_000).await;
        let main_head = head_out.trim();
        if head_code == 0 && !main_head.is_empty() {
            let range = format!("{main_head}..HEAD");
            let (rev_code, rev_out, _) =
                run_git(worktree_path, &["rev-list", "--count", &range], 10_000).await;
            if rev_code == 0
                && let Ok(n) = rev_out.trim().parse::<i64>()
            {
                ahead_of_repo_head = n;
            }
        }
    }

    let clean = parsed.dirty_count == 0 && ahead_of_repo_head == 0;
    WorktreeInspection {
        exists: true,
        dirty_count: parsed.dirty_count,
        untracked_count: parsed.untracked_count,
        staged_count: parsed.staged_count,
        unstaged_count: parsed.unstaged_count,
        ahead_of_repo_head,
        branch: parsed.branch,
        detached: parsed.detached,
        clean,
    }
}

/// Prune stale worktree administrative files in `repo_root`.
pub async fn prune_worktrees(repo_root: &Path) -> RpcResult<()> {
    if !tokio::fs::try_exists(repo_root).await.unwrap_or(false) || !is_git_repo(repo_root).await {
        return Ok(());
    }
    let (code, _out, err) = run_git(repo_root, &["worktree", "prune"], 30_000).await;
    if code != 0 {
        return Err(RpcError::new(
            "WORKSPACE_ERROR",
            format!("git worktree prune failed: {}", err.trim()),
        )
        .with_reason("worktree_prune_failed"));
    }
    Ok(())
}

/// Safely remove a git worktree after checking for uncommitted/untracked files and
/// commits ahead of the main repo `HEAD` (unless `force` is true), then run `git worktree prune`.
pub async fn remove_worktree_safe(
    repo_root: &Path,
    worktree_path: &Path,
    force: bool,
) -> RpcResult<WorktreeRemovalResult> {
    if !tokio::fs::try_exists(worktree_path).await.unwrap_or(false) {
        let _ = prune_worktrees(repo_root).await;
        return Ok(WorktreeRemovalResult {
            removed: false,
            pruned: true,
            already_missing: true,
        });
    }

    if !force {
        let insp = inspect_worktree(Some(repo_root), worktree_path).await;
        if !insp.clean {
            return Err(RpcError::conflict(
                "WORKTREE_DIRTY",
                format!(
                    "worktree has uncommitted or unmerged changes (dirty={}, untracked={}, ahead={})",
                    insp.dirty_count, insp.untracked_count, insp.ahead_of_repo_head
                ),
            )
            .with_reason("worktree_dirty")
            .with_details(json!({
                "worktreePath": worktree_path.to_string_lossy(),
                "repoRoot": repo_root.to_string_lossy(),
                "dirtyCount": insp.dirty_count,
                "untrackedCount": insp.untracked_count,
                "stagedCount": insp.staged_count,
                "unstagedCount": insp.unstaged_count,
                "aheadOfRepoHead": insp.ahead_of_repo_head,
            })));
        }
    }

    let t = worktree_path.to_string_lossy().to_string();
    let args: Vec<&str> = if force {
        vec!["worktree", "remove", "--force", &t]
    } else {
        vec!["worktree", "remove", &t]
    };
    let (code, _out, err) = run_git(repo_root, &args, 60_000).await;
    if code != 0 {
        // If git no longer tracks this directory as a registered worktree, remove it directly
        // now that cleanliness (or force) has already been verified.
        if tokio::fs::try_exists(worktree_path).await.unwrap_or(false) {
            let lower = err.to_ascii_lowercase();
            if lower.contains("not a working tree") || !is_git_repo(repo_root).await {
                tokio::fs::remove_dir_all(worktree_path)
                    .await
                    .map_err(|e| {
                        RpcError::new(
                            "WORKSPACE_ERROR",
                            format!("failed to remove orphan worktree dir: {e}"),
                        )
                        .with_reason("worktree_remove_failed")
                    })?;
            } else {
                return Err(RpcError::new(
                    "WORKSPACE_ERROR",
                    format!("git worktree remove failed: {}", err.trim()),
                )
                .with_reason("worktree_remove_failed"));
            }
        }
    }

    let _ = prune_worktrees(repo_root).await;
    Ok(WorktreeRemovalResult {
        removed: true,
        pruned: true,
        already_missing: false,
    })
}
