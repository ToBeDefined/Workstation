use super::*;

pub fn validate_repo_rel_path(cwd: &Path, rel_path: &str) -> RpcResult<String> {
    let raw = rel_path.trim();
    if raw.is_empty() || raw.contains('\0') {
        return Err(RpcError::invalid("path required"));
    }
    let norm_slashes = raw.replace('\\', "/");
    if norm_slashes.starts_with('/') || Path::new(raw).is_absolute() {
        return Err(RpcError::forbidden("不允许使用绝对路径").with_reason("path_traversal"));
    }
    let mut clean_parts: Vec<&str> = Vec::new();
    for seg in norm_slashes.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." || seg == ".git" {
            return Err(
                RpcError::forbidden("不允许路径穿越或访问 .git 目录").with_reason("path_traversal")
            );
        }
        clean_parts.push(seg);
    }
    if clean_parts.is_empty() {
        return Err(RpcError::invalid("path required"));
    }
    let norm = clean_parts.join("/");
    let root = std::fs::canonicalize(cwd)
        .map_err(|e| RpcError::not_found(format!("工程目录不存在: {}", e)))?;
    let target = root.join(&norm);
    // Verify nearest existing ancestor stays inside repo root to prevent symlink escape.
    let mut cur = target.parent().unwrap_or(&root);
    while !cur.exists() {
        match cur.parent() {
            Some(p) => cur = p,
            None => break,
        }
    }
    let canon_ancestor = std::fs::canonicalize(cur)
        .map_err(|_| RpcError::forbidden("路径越界不允许").with_reason("path_traversal"))?;
    if !canon_ancestor.starts_with(&root) {
        return Err(RpcError::forbidden("路径越界不允许").with_reason("path_traversal"));
    }
    Ok(norm)
}

pub fn is_protected_path(norm_rel: &str, protected_paths: &[String]) -> bool {
    let target = norm_rel.trim().trim_start_matches("./").replace('\\', "/");
    protected_paths.iter().any(|p| {
        let r = p
            .trim()
            .trim_start_matches("./")
            .trim_end_matches('/')
            .replace('\\', "/");
        if r.is_empty() {
            return false;
        }
        target == r
            || target.starts_with(&format!("{}/", r))
            || target.ends_with(&format!("/{}", r))
    })
}

pub async fn repo_stage(cwd: &Path, rel_path: &str) -> RpcResult<Value> {
    if !is_git_repo(cwd).await {
        return Err(RpcError::new("WORKSPACE_ERROR", "not a git repository"));
    }
    let norm = validate_repo_rel_path(cwd, rel_path)?;
    let (code, _out, err) = run_git(cwd, &["add", "--", &norm], 15_000).await;
    if code != 0 {
        return Err(RpcError::new(
            "WORKSPACE_ERROR",
            format!("git add failed: {}", err.trim()),
        ));
    }
    Ok(json!({ "ok": true, "path": norm, "action": "stage" }))
}

pub async fn repo_unstage(cwd: &Path, rel_path: &str) -> RpcResult<Value> {
    if !is_git_repo(cwd).await {
        return Err(RpcError::new("WORKSPACE_ERROR", "not a git repository"));
    }
    let norm = validate_repo_rel_path(cwd, rel_path)?;
    let (has_head, _, _) = run_git(cwd, &["rev-parse", "--verify", "HEAD"], 5_000).await;
    let (code, _out, err) = if has_head == 0 {
        run_git(cwd, &["reset", "HEAD", "--", &norm], 15_000).await
    } else {
        run_git(cwd, &["rm", "--cached", "--", &norm], 15_000).await
    };
    if code != 0 {
        return Err(RpcError::new(
            "WORKSPACE_ERROR",
            format!("git unstage failed: {}", err.trim()),
        ));
    }
    Ok(json!({ "ok": true, "path": norm, "action": "unstage" }))
}

pub async fn repo_discard(
    cwd: &Path,
    rel_path: &str,
    protected_paths: &[String],
) -> RpcResult<Value> {
    if !is_git_repo(cwd).await {
        return Err(RpcError::new("WORKSPACE_ERROR", "not a git repository"));
    }
    let norm = validate_repo_rel_path(cwd, rel_path)?;
    if is_protected_path(&norm, protected_paths) {
        return Err(
            RpcError::forbidden(format!("受保护路径不允许丢弃: {}", norm))
                .with_reason("protected_path"),
        );
    }
    let (in_head, _, _) = run_git(cwd, &["cat-file", "-e", &format!("HEAD:{}", norm)], 5_000).await;
    if in_head == 0 {
        let _ = run_git(cwd, &["reset", "HEAD", "--", &norm], 15_000).await;
        let (code, _out, err) = run_git(cwd, &["checkout", "HEAD", "--", &norm], 15_000).await;
        if code != 0 {
            return Err(RpcError::new(
                "WORKSPACE_ERROR",
                format!("git checkout HEAD failed: {}", err.trim()),
            ));
        }
        Ok(json!({ "ok": true, "path": norm, "action": "discard", "mode": "restored_head" }))
    } else {
        let _ = run_git(
            cwd,
            &["rm", "--cached", "-f", "--ignore-unmatch", "--", &norm],
            15_000,
        )
        .await;
        let full = cwd.join(&norm);
        if full.symlink_metadata().is_ok() {
            if full.is_dir()
                && !full
                    .symlink_metadata()
                    .map(|m| m.file_type().is_symlink())
                    .unwrap_or(false)
            {
                return Err(RpcError::forbidden("不允许直接删除目录"));
            }
            std::fs::remove_file(&full).map_err(|e| {
                RpcError::new(
                    "WORKSPACE_ERROR",
                    format!("delete untracked file failed: {}", e),
                )
            })?;
        }
        Ok(json!({ "ok": true, "path": norm, "action": "discard", "mode": "deleted_untracked" }))
    }
}

pub(super) async fn run_git_with_stdin(
    cwd: &Path,
    args: &[&str],
    stdin_data: &[u8],
    timeout_ms: u64,
) -> (i64, String, String) {
    use tokio::io::AsyncWriteExt;
    #[cfg(test)]
    let _ = TEST_GIT_SPAWN_COUNT.try_with(|c| {
        c.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    });
    let mut cmd = build_tokio_git_command(cwd, args, &[], GitCommandProfile::read_only());
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return (127, String::new(), e.to_string()),
    };
    let mut stdin = child.stdin.take();
    let payload = stdin_data.to_vec();
    let fut = async move {
        if let Some(mut s) = stdin.take() {
            let _ = s.write_all(&payload).await;
            let _ = s.shutdown().await;
            drop(s);
        }
        child.wait_with_output().await
    };
    match tokio::time::timeout(std::time::Duration::from_millis(timeout_ms), fut).await {
        Ok(Ok(out)) => (
            out.status.code().unwrap_or(-1) as i64,
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ),
        Ok(Err(e)) => (127, String::new(), e.to_string()),
        Err(_) => (-9, String::new(), "git command timed out".into()),
    }
}

pub(super) async fn apply_hunk_patch(
    cwd: &Path,
    norm: &str,
    patch: &str,
    check_args: &[&str],
    apply_args: &[&str],
    action: &str,
) -> RpcResult<Value> {
    let normalized_patch = validate_single_file_hunk_patch(norm, patch)?;
    let (check_code, _out, check_err) =
        run_git_with_stdin(cwd, check_args, normalized_patch.as_bytes(), 15_000).await;
    if check_code != 0 {
        return Err(RpcError::new(
            "WORKSPACE_ERROR",
            format!(
                "stale or inapplicable hunk patch (git apply --check failed): {}",
                check_err.trim()
            ),
        ));
    }
    let (apply_code, _out, apply_err) =
        run_git_with_stdin(cwd, apply_args, normalized_patch.as_bytes(), 15_000).await;
    if apply_code != 0 {
        return Err(RpcError::new(
            "WORKSPACE_ERROR",
            format!("git apply failed: {}", apply_err.trim()),
        ));
    }
    Ok(json!({ "ok": true, "path": norm, "action": action }))
}

pub async fn repo_stage_hunk(cwd: &Path, rel_path: &str, patch: &str) -> RpcResult<Value> {
    if !is_git_repo(cwd).await {
        return Err(RpcError::new("WORKSPACE_ERROR", "not a git repository"));
    }
    let norm = validate_repo_rel_path(cwd, rel_path)?;
    apply_hunk_patch(
        cwd,
        &norm,
        patch,
        &["apply", "--check", "--cached", "--unidiff-zero"],
        &["apply", "--cached", "--unidiff-zero"],
        "stageHunk",
    )
    .await
}

pub async fn repo_unstage_hunk(cwd: &Path, rel_path: &str, patch: &str) -> RpcResult<Value> {
    if !is_git_repo(cwd).await {
        return Err(RpcError::new("WORKSPACE_ERROR", "not a git repository"));
    }
    let norm = validate_repo_rel_path(cwd, rel_path)?;
    apply_hunk_patch(
        cwd,
        &norm,
        patch,
        &["apply", "--check", "--cached", "-R", "--unidiff-zero"],
        &["apply", "--cached", "-R", "--unidiff-zero"],
        "unstageHunk",
    )
    .await
}

pub async fn repo_discard_hunk(
    cwd: &Path,
    rel_path: &str,
    patch: &str,
    protected_paths: &[String],
) -> RpcResult<Value> {
    if !is_git_repo(cwd).await {
        return Err(RpcError::new("WORKSPACE_ERROR", "not a git repository"));
    }
    let norm = validate_repo_rel_path(cwd, rel_path)?;
    if is_protected_path(&norm, protected_paths) {
        return Err(
            RpcError::forbidden(format!("受保护路径不允许丢弃: {}", norm))
                .with_reason("protected_path"),
        );
    }
    apply_hunk_patch(
        cwd,
        &norm,
        patch,
        &["apply", "--check", "-R", "--unidiff-zero"],
        &["apply", "-R", "--unidiff-zero"],
        "discardHunk",
    )
    .await
}
