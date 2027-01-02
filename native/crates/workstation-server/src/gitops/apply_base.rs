use super::*;

pub(super) async fn run_git_bytes_with_profile(
    cwd: &Path,
    args: &[&str],
    profile: GitCommandProfile,
    timeout_ms: u64,
) -> (i64, Vec<u8>, String) {
    let mut cmd = build_tokio_git_command(cwd, args, &[], profile);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    match tokio::time::timeout(std::time::Duration::from_millis(timeout_ms), cmd.output()).await {
        Ok(Ok(out)) => (
            out.status.code().unwrap_or(-1) as i64,
            out.stdout,
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ),
        Ok(Err(e)) => (127, Vec::new(), e.to_string()),
        Err(_) => (-9, Vec::new(), "git command timed out".into()),
    }
}

pub(super) async fn run_git_with_stdin_profile(
    cwd: &Path,
    args: &[&str],
    stdin_bytes: &[u8],
    profile: GitCommandProfile,
    timeout_ms: u64,
) -> (i64, String, String) {
    use tokio::io::AsyncWriteExt;

    let mut cmd = build_tokio_git_command(cwd, args, &[], profile);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return (127, String::new(), e.to_string()),
    };
    if let Some(mut stdin) = child.stdin.take() {
        let payload = stdin_bytes.to_vec();
        let write_res = tokio::time::timeout(std::time::Duration::from_millis(timeout_ms), async {
            stdin.write_all(&payload).await?;
            stdin.shutdown().await
        })
        .await;
        if let Err(_) | Ok(Err(_)) = write_res {
            let _ = child.kill().await;
            return (
                -9,
                String::new(),
                "failed writing patch to git stdin".into(),
            );
        }
    }
    match tokio::time::timeout(
        std::time::Duration::from_millis(timeout_ms),
        child.wait_with_output(),
    )
    .await
    {
        Ok(Ok(out)) => (
            out.status.code().unwrap_or(-1) as i64,
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ),
        Ok(Err(e)) => (127, String::new(), e.to_string()),
        Err(_) => (-9, String::new(), "git command timed out".into()),
    }
}

pub(super) fn parse_porcelain_v1_z_entries(status_out: &str) -> (Vec<String>, Vec<String>) {
    let parts: Vec<&str> = status_out.split('\0').collect();
    let mut tracked = Vec::new();
    let mut untracked = Vec::new();
    let mut i = 0usize;
    while i < parts.len() {
        let entry = parts[i];
        i += 1;
        if entry.len() < 4 {
            continue;
        }
        let xy = &entry[..2];
        let path = entry[3..].to_string();
        let mut old_path = None;
        if (xy.starts_with('R') || xy.starts_with('C')) && i < parts.len() {
            old_path = Some(parts[i].to_string());
            i += 1;
        }
        if is_unsafe_relative_patch_path(&path) {
            continue;
        }
        if xy == "??" {
            untracked.push(path);
        } else {
            tracked.push(path);
            if let Some(op) = old_path
                && !is_unsafe_relative_patch_path(&op)
            {
                tracked.push(op);
            }
        }
    }
    tracked.sort();
    tracked.dedup();
    untracked.sort();
    untracked.dedup();
    (tracked, untracked)
}

pub(super) fn is_unsafe_relative_patch_path(rel: &str) -> bool {
    let norm = rel.replace('\\', "/");
    norm.is_empty()
        || norm.starts_with('/')
        || norm.split('/').any(|s| s == ".." || s == ".git")
        || crate::drivers::has_sensitive_dir_component(Path::new(rel))
}

pub(super) fn parse_apply_conflict_files(stderr: &str) -> Vec<String> {
    let mut files = Vec::new();
    for line in stderr.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("error: patch failed:") {
            let file = rest
                .trim()
                .rsplit_once(':')
                .map(|(p, _)| p)
                .unwrap_or(rest.trim())
                .trim();
            if !file.is_empty() {
                files.push(file.to_string());
            }
        } else if let Some(rest) = trimmed.strip_prefix("error: ")
            && let Some((file, _msg)) = rest.split_once(':')
        {
            let file = file.trim();
            if !file.is_empty() && !file.contains(' ') {
                files.push(file.to_string());
            }
        }
    }
    files.sort();
    files.dedup();
    files
}

pub(super) fn parse_numstat_totals(numstat_out: &str) -> (i64, i64) {
    let mut additions = 0i64;
    let mut deletions = 0i64;
    for line in numstat_out.lines() {
        let mut cols = line.split('\t');
        let add = cols.next().and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
        let del = cols.next().and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
        additions += add;
        deletions += del;
    }
    (additions, deletions)
}

/// Applies tracked modifications and untracked new files from an isolated task worktree
/// onto its base repository checkout after verifying base cleanliness and dry-run apply.
/// Leaves the task worktree intact.
pub async fn repo_apply_to_base_with_options(
    worktree_path: &Path,
    base_path: &Path,
    task_id: &str,
    trust: GitTrustOptions,
) -> RpcResult<RepoApplyToBaseResponse> {
    if !is_git_repo(worktree_path).await {
        return Err(RpcError::invalid("worktree path is not a git repository")
            .with_reason("not_a_git_repo"));
    }
    if !is_git_repo(base_path).await {
        return Err(
            RpcError::invalid("base checkout path is not a git repository")
                .with_reason("not_a_git_repo"),
        );
    }

    let wt_root = resolve_repo_root(worktree_path).await?;
    let base_root = resolve_repo_root(base_path).await?;
    let canon_wt = std::fs::canonicalize(&wt_root).unwrap_or(wt_root);
    let canon_base = std::fs::canonicalize(&base_root).unwrap_or(base_root);
    if canon_wt == canon_base {
        return Err(
            RpcError::invalid("task is not isolated in a separate worktree")
                .with_reason("not_worktree_task"),
        );
    }

    // 1. Preflight cleanliness check on base checkout.
    let (status_code, base_status_out, base_status_err) = run_git(
        &canon_base,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
        20_000,
    )
    .await;
    if status_code != 0 {
        return Err(RpcError::new(
            "WORKSPACE_ERROR",
            format!(
                "git status on base checkout failed: {}",
                base_status_err.trim()
            ),
        ));
    }
    let (base_tracked_dirty, base_untracked_dirty) = parse_porcelain_v1_z_entries(&base_status_out);
    let mut dirty_files = Vec::with_capacity(base_tracked_dirty.len() + base_untracked_dirty.len());
    dirty_files.extend(base_tracked_dirty);
    dirty_files.extend(base_untracked_dirty);
    dirty_files.sort();
    dirty_files.dedup();
    if !dirty_files.is_empty() {
        let preview = dirty_files
            .iter()
            .take(8)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        let suffix = if dirty_files.len() > 8 {
            format!(" (+{} more)", dirty_files.len() - 8)
        } else {
            String::new()
        };
        let mut err = RpcError::new(
            "DIRTY_BASE",
            format!(
                "Base checkout has uncommitted changes ({}{}). Commit or stash them before applying.",
                preview, suffix
            ),
        )
        .with_reason("dirty_base_checkout")
        .with_details(json!({
            "dirtyFiles": dirty_files,
            "basePath": canon_base.to_string_lossy(),
        }));
        err.http_status = 409;
        return Err(err);
    }

    // 2. Collect worktree tracked and untracked changes.
    let (wt_code, wt_status_out, wt_status_err) = run_git(
        &canon_wt,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
        20_000,
    )
    .await;
    if wt_code != 0 {
        return Err(RpcError::new(
            "WORKSPACE_ERROR",
            format!("git status on worktree failed: {}", wt_status_err.trim()),
        ));
    }
    let (tracked_paths, untracked_paths) = parse_porcelain_v1_z_entries(&wt_status_out);
    if tracked_paths.is_empty() && untracked_paths.is_empty() {
        return Err(RpcError::invalid("worktree has no local changes to apply")
            .with_reason("no_worktree_changes"));
    }

    // 3. Preflight untracked file collisions and symlink safety before mutating anything.
    let mut untracked_conflicts = Vec::new();
    let mut untracked_additions = 0i64;
    for rel in &untracked_paths {
        let src = canon_wt.join(rel);
        let meta = std::fs::symlink_metadata(&src).map_err(|e| {
            RpcError::new(
                "WORKSPACE_ERROR",
                format!("failed to stat untracked file '{}': {}", rel, e),
            )
        })?;
        if meta.file_type().is_symlink() {
            let target_canon = std::fs::canonicalize(&src).map_err(|_| {
                RpcError::forbidden(format!("untracked symlink '{}' is invalid", rel))
                    .with_reason("symlink_escape")
            })?;
            if !target_canon.starts_with(&canon_wt) {
                return Err(RpcError::forbidden(format!(
                    "untracked symlink '{}' escapes worktree root",
                    rel
                ))
                .with_reason("symlink_escape"));
            }
        }
        let dst = canon_base.join(rel);
        if dst.exists() || std::fs::symlink_metadata(&dst).is_ok() {
            untracked_conflicts.push(rel.clone());
        } else if let Ok(bytes) = std::fs::read(&src) {
            untracked_additions += bytes.iter().filter(|&&b| b == b'\n').count() as i64
                + i64::from(!bytes.is_empty() && !bytes.ends_with(b"\n"));
        }
    }
    if !untracked_conflicts.is_empty() {
        let mut err = RpcError::new(
            "APPLY_CONFLICT",
            format!(
                "Cannot apply untracked files because they already exist in base checkout: {}",
                untracked_conflicts.join(", ")
            ),
        )
        .with_reason("patch_conflict")
        .with_details(json!({
            "conflictFiles": untracked_conflicts,
            "basePath": canon_base.to_string_lossy(),
        }));
        err.http_status = 409;
        return Err(err);
    }

    // 4. Generate tracked patch bundle and compute line stats.
    let apply_profile = GitCommandProfile::commit(trust.allow_hooks);
    let mut patch_bytes = Vec::new();
    let mut additions = untracked_additions;
    let mut deletions = 0i64;
    if !tracked_paths.is_empty() {
        let mut diff_args: Vec<&str> = Vec::with_capacity(7 + tracked_paths.len());
        diff_args.extend([
            "diff",
            "--binary",
            "--no-ext-diff",
            "--no-textconv",
            "HEAD",
            "--",
        ]);
        for p in &tracked_paths {
            diff_args.push(p.as_str());
        }
        let (dc, bytes, derr) = run_git_bytes_with_profile(
            &canon_wt,
            &diff_args,
            GitCommandProfile::read_only(),
            30_000,
        )
        .await;
        if dc != 0 {
            return Err(RpcError::new(
                "WORKSPACE_ERROR",
                format!("git diff on worktree failed: {}", derr.trim()),
            ));
        }
        patch_bytes = bytes;

        let mut stat_args: Vec<&str> = Vec::with_capacity(6 + tracked_paths.len());
        stat_args.extend(["diff", "--numstat", "--no-ext-diff", "HEAD", "--"]);
        for p in &tracked_paths {
            stat_args.push(p.as_str());
        }
        let (sc, stat_out, _) = run_git(&canon_wt, &stat_args, 20_000).await;
        if sc == 0 {
            let (ta, td) = parse_numstat_totals(&stat_out);
            additions += ta;
            deletions += td;
        }
    }

    // 5. Preflight dry-run via `git apply --check` before writing any files.
    if !patch_bytes.is_empty() {
        let (check_code, _out, check_err) = run_git_with_stdin_profile(
            &canon_base,
            &["apply", "--check", "--whitespace=nowarn", "-"],
            &patch_bytes,
            apply_profile,
            30_000,
        )
        .await;
        if check_code != 0 {
            let conflict_files = parse_apply_conflict_files(&check_err);
            let summary = if conflict_files.is_empty() {
                check_err.trim().to_string()
            } else {
                format!(
                    "Patch conflicts with base checkout in: {}",
                    conflict_files.join(", ")
                )
            };
            let mut err = RpcError::new("APPLY_CONFLICT", summary)
                .with_reason("patch_conflict")
                .with_details(json!({
                    "conflictFiles": conflict_files,
                    "stderr": check_err.trim(),
                    "basePath": canon_base.to_string_lossy(),
                }));
            err.http_status = 409;
            return Err(err);
        }
    }

    // 6. Apply tracked patch to base checkout.
    if !patch_bytes.is_empty() {
        let (apply_code, _out, apply_err) = run_git_with_stdin_profile(
            &canon_base,
            &["apply", "--whitespace=nowarn", "-"],
            &patch_bytes,
            apply_profile,
            30_000,
        )
        .await;
        if apply_code != 0 {
            let conflict_files = parse_apply_conflict_files(&apply_err);
            let mut err = RpcError::new(
                "APPLY_ERROR",
                format!("git apply failed: {}", apply_err.trim()),
            )
            .with_reason("patch_apply_failed")
            .with_details(json!({
                "conflictFiles": conflict_files,
                "stderr": apply_err.trim(),
            }));
            err.http_status = 409;
            return Err(err);
        }
    }

    // 7. Copy untracked new files into base checkout.
    for rel in &untracked_paths {
        let src = canon_wt.join(rel);
        let dst = canon_base.join(rel);
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).map_err(internal_err)?;
        }
        std::fs::copy(&src, &dst).map_err(|e| {
            RpcError::new(
                "APPLY_ERROR",
                format!("failed to copy untracked file '{}': {}", rel, e),
            )
        })?;
    }

    let mut applied_files = Vec::with_capacity(tracked_paths.len() + untracked_paths.len());
    applied_files.extend(tracked_paths);
    applied_files.extend(untracked_paths.iter().cloned());
    applied_files.sort();
    applied_files.dedup();

    Ok(RepoApplyToBaseResponse {
        ok: true,
        task_id: task_id.to_string(),
        worktree_path: canon_wt.to_string_lossy().into_owned(),
        base_path: canon_base.to_string_lossy().into_owned(),
        applied_files,
        untracked_files: untracked_paths,
        additions,
        deletions,
        worktree_kept: true,
    })
}
