use super::*;

pub fn checkpoint_ref_name(task_id: &str, run_id: &str) -> String {
    format!(
        "refs/workbench/checkpoints/{}/{}",
        sanitize_ref_segment(task_id),
        sanitize_ref_segment(run_id)
    )
}

pub(super) fn sanitize_ref_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' || ch == '.' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('.');
    if trimmed.is_empty() {
        "unknown".into()
    } else {
        trimmed.to_string()
    }
}

pub(super) struct TempFileGuard(PathBuf);
impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub(super) async fn resolve_repo_root(cwd: &Path) -> RpcResult<PathBuf> {
    let (code, out, err) = run_git(cwd, &["rev-parse", "--show-toplevel"], 10_000).await;
    if code != 0 || out.trim().is_empty() {
        return Err(RpcError::new(
            "WORKSPACE_ERROR",
            format!("git rev-parse --show-toplevel failed: {}", err.trim()),
        ));
    }
    Ok(PathBuf::from(out.trim()))
}

pub(super) fn is_protected_build_or_meta_path(rel: &str) -> bool {
    let norm = rel.trim_start_matches("./").replace('\\', "/");
    if norm.is_empty() || norm.starts_with('/') || norm.split('/').any(|s| s == "..") {
        return true;
    }
    let first = norm.split('/').next().unwrap_or("");
    matches!(
        first,
        ".git" | "target" | "node_modules" | ".workstation" | ".workbench"
    )
}

/// Captures a shadow-tree snapshot of the current working tree using an isolated temporary
/// `GIT_INDEX_FILE` under `<home>/checkpoints/<task_id>/` and pins it under
/// `refs/workbench/checkpoints/<task_id>/<run_id>`.
/// Returns `Ok(None)` if `cwd` is not inside a Git repository.
pub async fn create_checkpoint_snapshot(
    cwd: &Path,
    home: &Path,
    task_id: &str,
    run_id: &str,
) -> RpcResult<Option<(String, String)>> {
    if !is_git_repo(cwd).await {
        return Ok(None);
    }
    let repo_root = resolve_repo_root(cwd).await?;
    let cp_dir = home.join("checkpoints").join(sanitize_ref_segment(task_id));
    std::fs::create_dir_all(&cp_dir).map_err(RpcError::internal)?;

    let idx_path = cp_dir.join(format!(
        "{}-{}.index",
        sanitize_ref_segment(run_id),
        new_id("idx")
    ));
    let _ = std::fs::remove_file(&idx_path);
    let _guard = TempFileGuard(idx_path.clone());
    let idx_str = idx_path.to_string_lossy().into_owned();
    let envs = [("GIT_INDEX_FILE", idx_str.as_str())];

    let (code, _out, err) = run_git_with_env(
        &repo_root,
        &[
            "add",
            "-A",
            "--",
            ".",
            ":(exclude)target",
            ":(exclude)node_modules",
            ":(exclude).workstation",
            ":(exclude).workbench",
        ],
        &envs,
        60_000,
    )
    .await;
    if code != 0 {
        return Err(RpcError::new(
            "CHECKPOINT_ERROR",
            format!("git add -A failed: {}", err.trim()),
        ));
    }

    let (code, tree_out, err) = run_git_with_env(&repo_root, &["write-tree"], &envs, 30_000).await;
    if code != 0 {
        return Err(RpcError::new(
            "CHECKPOINT_ERROR",
            format!("git write-tree failed: {}", err.trim()),
        ));
    }
    let tree_oid = tree_out.trim().to_string();
    if tree_oid.is_empty() {
        return Err(RpcError::new(
            "CHECKPOINT_ERROR",
            "git write-tree returned empty tree oid",
        ));
    }

    let ref_name = checkpoint_ref_name(task_id, run_id);
    let (code, _out, err) =
        run_git(&repo_root, &["update-ref", &ref_name, &tree_oid], 15_000).await;
    if code != 0 {
        return Err(RpcError::new(
            "CHECKPOINT_ERROR",
            format!("git update-ref failed: {}", err.trim()),
        ));
    }

    Ok(Some((tree_oid, ref_name)))
}

/// Restores the working tree to `tree_oid` using an isolated temporary `GIT_INDEX_FILE`
/// under `<home>/checkpoints/<task_id>/` without touching `HEAD`, branches, stash, or `.git/index`.
/// Removes files created after the checkpoint while respecting ignored and build directories.
pub async fn restore_checkpoint_snapshot(
    cwd: &Path,
    home: &Path,
    task_id: &str,
    tree_oid: &str,
) -> RpcResult<Vec<String>> {
    if !is_git_repo(cwd).await {
        return Err(
            RpcError::invalid("workspace is not a git repository").with_reason("not_git_repo")
        );
    }
    let repo_root = resolve_repo_root(cwd).await?;

    let (code, kind_out, err) = run_git(&repo_root, &["cat-file", "-t", tree_oid], 10_000).await;
    if code != 0 || kind_out.trim() != "tree" {
        return Err(RpcError::not_found(format!(
            "checkpoint tree object not found: {}",
            err.trim()
        )));
    }

    let cp_dir = home.join("checkpoints").join(sanitize_ref_segment(task_id));
    std::fs::create_dir_all(&cp_dir).map_err(RpcError::internal)?;

    let idx_path = cp_dir.join(format!("restore-{}.index", new_id("idx")));
    let _ = std::fs::remove_file(&idx_path);
    let _guard = TempFileGuard(idx_path.clone());
    let idx_str = idx_path.to_string_lossy().into_owned();
    let envs = [("GIT_INDEX_FILE", idx_str.as_str())];

    let (code, _out, err) =
        run_git_with_env(&repo_root, &["read-tree", tree_oid], &envs, 30_000).await;
    if code != 0 {
        return Err(RpcError::new(
            "REWIND_ERROR",
            format!("git read-tree failed: {}", err.trim()),
        ));
    }

    // Files present in the worktree that are NOT in the target tree and NOT gitignored
    let (code, others_out, err) = run_git_with_env(
        &repo_root,
        &["ls-files", "--others", "--exclude-standard", "-z"],
        &envs,
        30_000,
    )
    .await;
    if code != 0 {
        return Err(RpcError::new(
            "REWIND_ERROR",
            format!("git ls-files failed: {}", err.trim()),
        ));
    }

    let mut removed = Vec::new();
    for rel in others_out.split('\0').filter(|s| !s.is_empty()) {
        if is_protected_build_or_meta_path(rel) {
            continue;
        }
        let full = repo_root.join(rel);
        if full.symlink_metadata().is_ok() {
            let res = if full.is_dir()
                && !full
                    .symlink_metadata()
                    .map(|m| m.file_type().is_symlink())
                    .unwrap_or(false)
            {
                std::fs::remove_dir_all(&full)
            } else {
                std::fs::remove_file(&full)
            };
            if res.is_ok() {
                removed.push(rel.to_string());
                // Prune any newly emptied parent directories up to repo_root
                let mut parent = full.parent();
                while let Some(dir) = parent {
                    if dir == repo_root || !dir.starts_with(&repo_root) {
                        break;
                    }
                    if std::fs::remove_dir(dir).is_err() {
                        break;
                    }
                    parent = dir.parent();
                }
            }
        }
    }

    let (code, _out, err) =
        run_git_with_env(&repo_root, &["checkout-index", "-a", "-f"], &envs, 60_000).await;
    if code != 0 {
        return Err(RpcError::new(
            "REWIND_ERROR",
            format!("git checkout-index failed: {}", err.trim()),
        ));
    }

    Ok(removed)
}

pub(super) const CHECKPOINT_REF_DELETE_BATCH_SIZE: usize = 500;
pub(super) const CHECKPOINT_REF_DELETE_TIMEOUT_MS: u64 = 30_000;

pub(super) async fn batch_delete_refs_stdin(cwd: &Path, refs: &[&str], timeout_ms: u64) -> bool {
    use tokio::io::AsyncWriteExt;

    if refs.is_empty() {
        return true;
    }
    if refs
        .iter()
        .any(|r| r.contains('\n') || r.contains('\r') || r.contains('\0'))
    {
        return false;
    }

    let mut cmd = build_tokio_git_command(
        cwd,
        &["update-ref", "--stdin"],
        &[],
        GitCommandProfile::read_only(),
    );
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);

    let Ok(mut child) = cmd.spawn() else {
        return false;
    };
    let Some(mut stdin) = child.stdin.take() else {
        return false;
    };

    let mut input = Vec::with_capacity(refs.iter().map(|r| r.len() + 8).sum());
    for ref_name in refs {
        input.extend_from_slice(b"delete ");
        input.extend_from_slice(ref_name.as_bytes());
        input.push(b'\n');
    }

    let fut = async move {
        let write_ok = stdin.write_all(&input).await.is_ok();
        let _ = stdin.shutdown().await;
        drop(stdin);
        let status_ok = child.wait().await.map(|s| s.success()).unwrap_or(false);
        write_ok && status_ok
    };

    tokio::time::timeout(std::time::Duration::from_millis(timeout_ms), fut)
        .await
        .unwrap_or(false)
}

pub async fn delete_checkpoint_refs(cwd: &Path, ref_names: &[&str]) {
    let mut seen = std::collections::HashSet::with_capacity(ref_names.len());
    let mut unique_refs = Vec::with_capacity(ref_names.len());
    for &ref_name in ref_names {
        if !ref_name.is_empty() && seen.insert(ref_name) {
            unique_refs.push(ref_name);
        }
    }
    if unique_refs.is_empty() || !is_git_repo(cwd).await {
        return;
    }

    for chunk in unique_refs.chunks(CHECKPOINT_REF_DELETE_BATCH_SIZE) {
        if !batch_delete_refs_stdin(cwd, chunk, CHECKPOINT_REF_DELETE_TIMEOUT_MS).await {
            for &ref_name in chunk {
                let _ = run_git(cwd, &["update-ref", "-d", ref_name], 10_000).await;
            }
        }
    }
}

pub async fn delete_checkpoint_ref(cwd: &Path, ref_name: &str) {
    delete_checkpoint_refs(cwd, &[ref_name]).await;
}

pub fn cleanup_checkpoint_dir(home: &Path, task_id: &str) {
    let dir = home.join("checkpoints").join(sanitize_ref_segment(task_id));
    if dir.exists() {
        let _ = std::fs::remove_dir_all(&dir);
    }
}
