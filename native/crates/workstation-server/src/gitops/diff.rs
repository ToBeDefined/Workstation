use super::*;

pub async fn repo_diff(cwd: &Path) -> RpcResult<(Vec<DiffFileEntry>, String, Value)> {
    repo_diff_with_options(cwd, RepoDiffMode::Full, None).await
}

pub async fn repo_diff_with_options(
    cwd: &Path,
    mode: RepoDiffMode,
    selected_path: Option<&str>,
) -> RpcResult<(Vec<DiffFileEntry>, String, Value)> {
    if !is_git_repo(cwd).await {
        return Ok((
            Vec::new(),
            String::new(),
            json!({ "cwd": cwd, "isGitRepo": false, "files": 0 }),
        ));
    }
    let (code, status_out, _) = run_git(
        cwd,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
        20_000,
    )
    .await;
    if code != 0 {
        return Err(RpcError::new("WORKSPACE_ERROR", "git status failed"));
    }

    let (parsed_entries, status_truncated) = parse_porcelain_z_entries(&status_out, 100);

    let want_patch = !matches!(mode, RepoDiffMode::Summary);
    let mut old_content_indices: Vec<usize> = Vec::new();
    let mut old_content_specs: Vec<String> = Vec::new();
    let mut tracked_diff_paths: Vec<String> = Vec::new();
    let mut read_plan: Vec<(usize, String, bool, bool)> = Vec::new();

    for (idx, entry) in parsed_entries.iter().enumerate() {
        let is_selected = selected_path.is_some_and(|sp| sp == entry.path);
        if !entry.is_untracked {
            tracked_diff_paths.push(entry.path.clone());
            if let Some(op) = &entry.old_path
                && op != &entry.path
            {
                tracked_diff_paths.push(op.clone());
            }
            let want_old = match mode {
                RepoDiffMode::Full => true,
                RepoDiffMode::Summary => is_selected,
                RepoDiffMode::Patch => false,
            };
            if want_old {
                old_content_indices.push(idx);
                let old_p = entry.old_path.as_deref().unwrap_or(&entry.path);
                old_content_specs.push(format!("HEAD:{}", old_p));
            }
        }
        let want_new_content = match mode {
            RepoDiffMode::Full => true,
            RepoDiffMode::Summary => is_selected,
            RepoDiffMode::Patch => entry.is_untracked,
        };
        let want_untracked_line_count = entry.is_untracked && !want_new_content;
        if want_new_content || want_untracked_line_count {
            read_plan.push((
                idx,
                entry.path.clone(),
                want_new_content,
                want_untracked_line_count,
            ));
        }
    }

    let cwd_for_reads = cwd.to_path_buf();
    let entry_count = parsed_entries.len();
    let read_new_contents_fut = tokio::task::spawn_blocking(move || {
        let canon_cwd =
            std::fs::canonicalize(&cwd_for_reads).unwrap_or_else(|_| cwd_for_reads.clone());
        let mut contents = vec![String::new(); entry_count];
        let mut untracked_line_counts = vec![0i64; entry_count];
        for (idx, rel_path, want_new_content, want_line_count) in read_plan {
            if want_new_content {
                let content = read_working_tree_file_sync(&cwd_for_reads, &canon_cwd, &rel_path);
                untracked_line_counts[idx] = content.lines().count() as i64;
                contents[idx] = content;
            } else if want_line_count {
                untracked_line_counts[idx] = count_lines_capped_sync(
                    &cwd_for_reads,
                    &canon_cwd,
                    &rel_path,
                    MAX_DIFF_FILE_BYTES,
                );
            }
        }
        (contents, untracked_line_counts)
    });

    let cat_file_fut = batch_git_cat_file(cwd, &old_content_specs, MAX_DIFF_FILE_BYTES, 30_000);
    let numstat_fut = git_diff_numstat(cwd, &tracked_diff_paths);

    let diff_fut = async {
        if !want_patch || tracked_diff_paths.is_empty() {
            return (0i64, String::new());
        }
        let mut args: Vec<&str> = Vec::with_capacity(6 + tracked_diff_paths.len());
        args.extend(["diff", "--no-ext-diff", "--no-textconv", "-M", "HEAD", "--"]);
        for p in &tracked_diff_paths {
            args.push(p.as_str());
        }
        let (dc, patch_txt, _) = run_git(cwd, &args, 30_000).await;
        if dc == 0 {
            (dc, patch_txt)
        } else {
            // Unborn HEAD (empty repo with staged files): fall back to a single --cached diff.
            let mut cached_args: Vec<&str> = Vec::with_capacity(5 + tracked_diff_paths.len());
            cached_args.extend(["diff", "--no-ext-diff", "--no-textconv", "--cached", "--"]);
            for p in &tracked_diff_paths {
                cached_args.push(p.as_str());
            }
            let (cc, cached_txt, _) = run_git(cwd, &cached_args, 30_000).await;
            (cc, cached_txt)
        }
    };

    let (new_contents_res, tracked_old_contents, numstat_map, (_diff_code, tracked_patch)) =
        tokio::join!(read_new_contents_fut, cat_file_fut, numstat_fut, diff_fut);
    let (new_contents, untracked_line_counts) = new_contents_res.map_err(RpcError::internal)?;

    let cwd_for_summary = cwd.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let mut old_contents = vec![String::new(); parsed_entries.len()];
        for (entry_idx, val) in old_content_indices.into_iter().zip(tracked_old_contents) {
            old_contents[entry_idx] = val;
        }

        let mut patches = String::new();
        if want_patch && !tracked_patch.is_empty() {
            patches.push_str(&tracked_patch);
            if !tracked_patch.ends_with('\n') {
                patches.push('\n');
            }
        }

        let mut files = Vec::with_capacity(parsed_entries.len());
        for (((entry, new_content), old_content), untracked_lines) in parsed_entries
            .into_iter()
            .zip(new_contents)
            .zip(old_contents)
            .zip(untracked_line_counts)
        {
            let (adds, dels) = if entry.is_untracked {
                (untracked_lines, 0)
            } else {
                numstat_map.get(&entry.path).copied().unwrap_or((0, 0))
            };
            if want_patch
                && (entry.is_untracked
                    || (tracked_patch.is_empty()
                        && entry.status_label == "added"
                        && !new_content.is_empty()))
            {
                patches.push_str(&format_untracked_patch(&entry.path, &new_content));
            }
            let (entry_old, entry_new) = if matches!(mode, RepoDiffMode::Patch) {
                (String::new(), String::new())
            } else {
                (old_content, new_content)
            };
            files.push(DiffFileEntry {
                path: entry.path,
                old_path: entry.old_path,
                status: entry.status_label.to_string(),
                old_content: entry_old,
                new_content: entry_new,
                additions: adds,
                deletions: dels,
                staged: entry.staged,
                unstaged: entry.unstaged,
            });
        }

        let summary = json!({
            "cwd": cwd_for_summary,
            "isGitRepo": true,
            "files": files.len(),
            "additions": files.iter().map(|f| f.additions).sum::<i64>(),
            "deletions": files.iter().map(|f| f.deletions).sum::<i64>(),
            "truncated": patches.len() > MAX_DIFF_PATCH_BYTES || status_truncated,
        });
        (
            files,
            if want_patch {
                truncate_bytes(&patches, MAX_DIFF_PATCH_BYTES)
            } else {
                String::new()
            },
            summary,
        )
    })
    .await
    .map_err(RpcError::internal)
}

pub async fn repo_diff_file(cwd: &Path, rel_path: &str) -> RpcResult<DiffFileEntry> {
    if !is_git_repo(cwd).await {
        return Err(RpcError::new("WORKSPACE_ERROR", "not a git repository"));
    }
    let norm = validate_repo_rel_path(cwd, rel_path)?;
    if crate::drivers::has_sensitive_dir_component(Path::new(&norm)) {
        return Err(RpcError::forbidden("sensitive path rejected").with_reason("sensitive_path"));
    }

    let (code, status_out, _) = run_git(
        cwd,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--",
            &norm,
        ],
        15_000,
    )
    .await;
    if code != 0 {
        return Err(RpcError::new("WORKSPACE_ERROR", "git status failed"));
    }

    let (entries, _) = parse_porcelain_z_entries(&status_out, 8);
    let parsed = entries.into_iter().find(|e| e.path == norm);
    let (old_path, status_label, staged, unstaged, is_untracked) = match parsed {
        Some(e) => (
            e.old_path,
            e.status_label,
            e.staged,
            e.unstaged,
            e.is_untracked,
        ),
        None => (None, "modified", false, false, false),
    };

    let cwd_owned = cwd.to_path_buf();
    let norm_for_read = norm.clone();
    let read_new_fut = tokio::task::spawn_blocking(move || {
        let canon_cwd = std::fs::canonicalize(&cwd_owned).unwrap_or_else(|_| cwd_owned.clone());
        read_working_tree_file_sync(&cwd_owned, &canon_cwd, &norm_for_read)
    });

    let old_specs = if is_untracked {
        Vec::new()
    } else {
        let old_p = old_path.as_deref().unwrap_or(&norm);
        vec![format!("HEAD:{}", old_p)]
    };
    let cat_file_fut = batch_git_cat_file(cwd, &old_specs, MAX_DIFF_FILE_BYTES, 15_000);

    let mut numstat_paths = Vec::new();
    if !is_untracked {
        numstat_paths.push(norm.clone());
        if let Some(op) = &old_path
            && op != &norm
        {
            numstat_paths.push(op.clone());
        }
    }
    let numstat_fut = git_diff_numstat(cwd, &numstat_paths);

    let (new_res, old_vec, numstat_map) = tokio::join!(read_new_fut, cat_file_fut, numstat_fut);
    let new_content = new_res.map_err(RpcError::internal)?;
    let old_content = old_vec.into_iter().next().unwrap_or_default();
    let (additions, deletions) = if is_untracked {
        (new_content.lines().count() as i64, 0)
    } else {
        numstat_map.get(&norm).copied().unwrap_or((0, 0))
    };

    Ok(DiffFileEntry {
        path: norm,
        old_path,
        status: status_label.to_string(),
        old_content,
        new_content,
        additions,
        deletions,
        staged,
        unstaged,
    })
}

pub(super) fn format_untracked_patch(path: &str, new_content: &str) -> String {
    if new_content.contains('\0') {
        return format!(
            "diff --git a/{path} b/{path}\nnew file mode 100644\nBinary files /dev/null and b/{path} differ\n"
        );
    }
    let lines: Vec<&str> = new_content.lines().take(2000).collect();
    if lines.is_empty() {
        return format!("diff --git a/{path} b/{path}\nnew file mode 100644\n");
    }
    let mut hunk = String::new();
    for l in &lines {
        hunk.push('+');
        hunk.push_str(l);
        hunk.push('\n');
    }
    format!(
        "diff --git a/{path} b/{path}\nnew file mode 100644\n--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,{} @@\n{hunk}",
        lines.len()
    )
}
