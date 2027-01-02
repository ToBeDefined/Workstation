use super::*;

pub async fn repo_branch_info(cwd: &Path, task_hint: Option<&str>) -> RpcResult<RepoBranchInfo> {
    repo_branch_info_with_runner(&TokioCommandRunner, cwd, task_hint).await
}

pub(super) async fn repo_branch_info_with_runner(
    runner: &impl CommandRunner,
    cwd: &Path,
    task_hint: Option<&str>,
) -> RpcResult<RepoBranchInfo> {
    let ((status_code, status_out, _), (remote_code, remote_out, _), (refs_code, refs_out, _)) = tokio::join!(
        runner.run_git(
            cwd,
            &[
                "status",
                "--porcelain=v2",
                "--branch",
                "-z",
                "--untracked-files=all",
            ],
            15_000,
        ),
        runner.run_git(cwd, &["remote", "-v"], 5_000),
        runner.run_git(
            cwd,
            &[
                "for-each-ref",
                "--format=%(refname)%09%(symref:short)",
                "refs/heads/main",
                "refs/heads/master",
                "refs/remotes/*/HEAD",
                "refs/remotes/*/main",
                "refs/remotes/*/master",
            ],
            5_000,
        ),
    );

    if status_code != 0 && !is_git_repo_with_runner(runner, cwd).await {
        return Ok(RepoBranchInfo {
            is_git_repo: false,
            branch: None,
            detached: false,
            default_target_branch: "main".into(),
            dirty_count: 0,
            staged_count: 0,
            unstaged_count: 0,
            ahead: 0,
            behind: 0,
            remote_name: None,
            remote_url: None,
            provider: "unknown".into(),
            repo_slug: None,
            suggested_branch: None,
        });
    }

    let parsed = if status_code == 0 {
        parse_porcelain_v2_status(&status_out)
    } else {
        PorcelainV2Status::default()
    };

    let (remote_name, raw_remote_url) = if remote_code == 0 {
        parse_remote_v(&remote_out)
    } else {
        (None, None)
    };

    let effective_remote = remote_name.as_deref().unwrap_or("origin");
    let default_target_branch = if refs_code == 0 {
        resolve_default_target_branch(&refs_out, effective_remote)
    } else {
        "main".to_string()
    };

    let (provider, repo_slug, remote_url) = match raw_remote_url.as_deref() {
        Some(u) => {
            let (p, slug, clean) = parse_remote_provider(u);
            (p, slug, Some(clean))
        }
        None => ("unknown".to_string(), None, None),
    };

    let (ahead, behind) = match (
        !parsed.detached && parsed.branch.is_some(),
        parsed.ahead_behind,
    ) {
        (true, Some(ab)) => ab,
        _ => {
            let target_ref = format!("{}/{}", effective_remote, default_target_branch);
            let (t_c, t_o, _) = runner
                .run_git(
                    cwd,
                    &[
                        "rev-list",
                        "--left-right",
                        "--count",
                        &format!("{}...HEAD", target_ref),
                    ],
                    5_000,
                )
                .await;
            if t_c == 0 {
                parse_ahead_behind(&t_o)
            } else {
                (0, 0)
            }
        }
    };

    let suggested_branch = if parsed.detached {
        let suffix = task_hint
            .map(sanitize_ref_segment)
            .filter(|s| !s.is_empty() && s != "unknown")
            .unwrap_or_else(|| match parsed.oid.as_deref() {
                Some(oid) if !oid.is_empty() && oid != "(initial)" => oid.chars().take(7).collect(),
                _ => "changes".to_string(),
            });
        Some(format!("workstation/{}", suffix))
    } else {
        parsed.branch.clone()
    };

    Ok(RepoBranchInfo {
        is_git_repo: true,
        branch: parsed.branch,
        detached: parsed.detached,
        default_target_branch,
        dirty_count: parsed.dirty_count,
        staged_count: parsed.staged_count,
        unstaged_count: parsed.unstaged_count,
        ahead,
        behind,
        remote_name,
        remote_url,
        provider,
        repo_slug,
        suggested_branch,
    })
}

pub(super) fn parse_ahead_behind(out: &str) -> (i64, i64) {
    let mut parts = out.split_whitespace();
    let behind = parts
        .next()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);
    let ahead = parts
        .next()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);
    (ahead, behind)
}

pub async fn repo_commit(cwd: &Path, req: &RepoCommitRequest) -> RpcResult<RepoCommitResponse> {
    repo_commit_with_options(cwd, req, GitTrustOptions::default()).await
}

pub async fn repo_commit_with_options(
    cwd: &Path,
    req: &RepoCommitRequest,
    trust: GitTrustOptions,
) -> RpcResult<RepoCommitResponse> {
    repo_commit_with_runner_and_options(&TokioCommandRunner, cwd, req, trust).await
}

#[cfg(test)]
pub(super) async fn repo_commit_with_runner(
    runner: &impl CommandRunner,
    cwd: &Path,
    req: &RepoCommitRequest,
) -> RpcResult<RepoCommitResponse> {
    repo_commit_with_runner_and_options(runner, cwd, req, GitTrustOptions::default()).await
}

pub(super) async fn repo_commit_with_runner_and_options(
    runner: &impl CommandRunner,
    cwd: &Path,
    req: &RepoCommitRequest,
    trust: GitTrustOptions,
) -> RpcResult<RepoCommitResponse> {
    if !is_git_repo_with_runner(runner, cwd).await {
        return Err(
            RpcError::invalid("workspace is not a git repository").with_reason("not_git_repo")
        );
    }
    let message = req.message.trim();
    if message.is_empty() {
        return Err(
            RpcError::invalid("提交信息 message 不能为空").with_reason("empty_commit_message")
        );
    }

    // Validate explicit paths first before any git state mutation.
    let mut clean_paths = Vec::with_capacity(req.paths.len());
    for raw_p in &req.paths {
        clean_paths.push(validate_repo_rel_path(cwd, raw_p)?);
    }

    let (sym_code, sym_out, _) = runner
        .run_git(cwd, &["symbolic-ref", "--quiet", "--short", "HEAD"], 5_000)
        .await;
    let current_branch = if sym_code == 0 && !sym_out.trim().is_empty() {
        Some(sym_out.trim().to_string())
    } else {
        None
    };

    let requested_branch = match req
        .branch
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(b) => Some(validate_branch_name_with_runner(runner, cwd, b).await?),
        None => None,
    };

    if current_branch.is_none() && requested_branch.is_none() {
        return Err(RpcError::invalid(
            "当前处于 Detached HEAD 状态，提交时必须指定新分支名 branch",
        )
        .with_reason("detached_head_branch_required"));
    }

    // Stage files according to paths / stageAll before checking for staged diff.
    let stage_all = req.stage_all.unwrap_or(clean_paths.is_empty());
    if !clean_paths.is_empty() {
        let mut args: Vec<&str> = vec!["add", "--"];
        for p in &clean_paths {
            args.push(p.as_str());
        }
        let (code, _, err) = runner.run_git(cwd, &args, 30_000).await;
        if code != 0 {
            return Err(RpcError::new(
                "WORKSPACE_ERROR",
                format!("git add failed: {}", err.trim()),
            ));
        }
    } else if stage_all {
        let (code, _, err) = runner
            .run_git(
                cwd,
                &[
                    "add",
                    "-A",
                    "--",
                    ".",
                    ":(exclude).workstation",
                    ":(exclude).workbench",
                ],
                30_000,
            )
            .await;
        if code != 0 {
            return Err(RpcError::new(
                "WORKSPACE_ERROR",
                format!("git add -A failed: {}", err.trim()),
            ));
        }
    }

    // Ensure there is something staged to commit before creating a branch or committing.
    let (staged_code, staged_names, _) = runner
        .run_git(
            cwd,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--cached",
                "--name-only",
                "-z",
            ],
            15_000,
        )
        .await;
    let committed_files = if staged_code == 0 {
        staged_names.split('\0').filter(|s| !s.is_empty()).count()
    } else {
        0
    };
    if committed_files == 0 {
        return Err(RpcError::invalid("没有可提交的已暂存改动").with_reason("nothing_to_commit"));
    }

    let mut created_branch = false;
    let active_branch = if let Some(target_branch) = requested_branch {
        if current_branch.as_deref() == Some(target_branch.as_str()) {
            target_branch
        } else {
            let (exists_code, _, _) = runner
                .run_git(
                    cwd,
                    &[
                        "show-ref",
                        "--verify",
                        "--quiet",
                        &format!("refs/heads/{}", target_branch),
                    ],
                    5_000,
                )
                .await;
            if exists_code == 0 {
                return Err(RpcError::conflict(
                    "BRANCH_EXISTS",
                    format!("分支 '{}' 已存在，请换一个分支名", target_branch),
                )
                .with_reason("branch_already_exists"));
            }
            let (cb_code, _, cb_err) = runner
                .run_git(cwd, &["checkout", "-b", &target_branch], 15_000)
                .await;
            if cb_code != 0 {
                return Err(RpcError::new(
                    "WORKSPACE_ERROR",
                    format!(
                        "git checkout -b {} failed: {}",
                        target_branch,
                        cb_err.trim()
                    ),
                ));
            }
            created_branch = true;
            target_branch
        }
    } else {
        current_branch.unwrap_or_default()
    };

    let (commit_code, _, commit_err) = runner
        .run_git_with_profile(
            cwd,
            &["commit", "-m", message],
            &[],
            GitCommandProfile::commit(trust.allow_hooks),
            30_000,
        )
        .await;
    if commit_code != 0 {
        return Err(RpcError::new(
            "GIT_COMMIT_ERROR",
            format!("git commit failed: {}", commit_err.trim()),
        ));
    }

    let (_, sha_out, _) = runner.run_git(cwd, &["rev-parse", "HEAD"], 5_000).await;
    let commit_sha = sha_out.trim().to_string();
    let short_sha = commit_sha.chars().take(7).collect();

    Ok(RepoCommitResponse {
        ok: true,
        branch: active_branch,
        commit_sha,
        short_sha,
        message: message.to_string(),
        created_branch,
        committed_files,
    })
}

pub async fn repo_push(cwd: &Path, req: &RepoPushRequest) -> RpcResult<RepoPushResponse> {
    repo_push_with_options(cwd, req, GitTrustOptions::default()).await
}

pub async fn repo_push_with_options(
    cwd: &Path,
    req: &RepoPushRequest,
    trust: GitTrustOptions,
) -> RpcResult<RepoPushResponse> {
    repo_push_with_runner_and_options(&TokioCommandRunner, cwd, req, trust).await
}

#[cfg(test)]
pub(super) async fn repo_push_with_runner(
    runner: &impl CommandRunner,
    cwd: &Path,
    req: &RepoPushRequest,
) -> RpcResult<RepoPushResponse> {
    repo_push_with_runner_and_options(runner, cwd, req, GitTrustOptions::default()).await
}

pub(super) async fn repo_push_with_runner_and_options(
    runner: &impl CommandRunner,
    cwd: &Path,
    req: &RepoPushRequest,
    trust: GitTrustOptions,
) -> RpcResult<RepoPushResponse> {
    if !is_git_repo_with_runner(runner, cwd).await {
        return Err(
            RpcError::invalid("workspace is not a git repository").with_reason("not_git_repo")
        );
    }
    if req.force == Some(true) || req.force_with_lease == Some(true) {
        return Err(
            RpcError::forbidden("安全策略严禁 force push（--force / --force-with-lease）")
                .with_reason("force_push_forbidden"),
        );
    }

    let remote = validate_remote_name(req.remote.as_deref().unwrap_or("origin"))?;

    let (sym_code, sym_out, _) = runner
        .run_git(cwd, &["symbolic-ref", "--quiet", "--short", "HEAD"], 5_000)
        .await;
    let current_branch = if sym_code == 0 && !sym_out.trim().is_empty() {
        Some(sym_out.trim().to_string())
    } else {
        None
    };

    let branch = match req
        .branch
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(b) => validate_branch_name_with_runner(runner, cwd, b).await?,
        None => current_branch.ok_or_else(|| {
            RpcError::invalid("当前处于 Detached HEAD 状态，请先提交到命名分支后再推送")
                .with_reason("detached_head")
        })?,
    };

    if is_protected_branch_name(&branch) {
        return Err(RpcError::forbidden(format!(
            "禁止直接推送受保护分支 '{}'，请创建特性分支并通过 Draft PR/MR 交付",
            branch
        ))
        .with_reason("protected_branch"));
    }

    let (code, out, err) = runner
        .run_git_with_profile(
            cwd,
            &["push", "-u", &remote, &branch],
            &[],
            GitCommandProfile::push(trust.allow_hooks, trust.allow_custom_ssh_command),
            60_000,
        )
        .await;
    if code != 0 {
        let combined = format!("{}\n{}", err.trim(), out.trim());
        let lower = combined.to_lowercase();
        if lower.contains("non-fast-forward")
            || lower.contains("fetch first")
            || lower.contains("[rejected]")
        {
            return Err(RpcError::conflict(
                "PUSH_REJECTED",
                format!(
                    "远端拒绝非快进推送（已安全中止，绝不强制推送）。请先 git pull --rebase 后重试：{}",
                    err.trim()
                ),
            )
            .with_reason("non_fast_forward"));
        }
        return Err(RpcError::new(
            "GIT_PUSH_ERROR",
            format!("git push 失败: {}", err.trim()),
        ));
    }

    let output = if !err.trim().is_empty() {
        err.trim().to_string()
    } else {
        out.trim().to_string()
    };

    Ok(RepoPushResponse {
        ok: true,
        upstream: format!("{}/{}", remote, branch),
        remote,
        branch,
        output,
    })
}
