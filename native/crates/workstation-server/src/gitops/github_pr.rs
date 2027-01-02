use super::*;

pub async fn github_list_prs(
    cwd: &Path,
    state: Option<&str>,
    limit: Option<i64>,
) -> RpcResult<GithubListPrsResponse> {
    github_list_prs_with_runner(&TokioCommandRunner, cwd, state, limit).await
}

pub(super) async fn github_list_prs_with_runner(
    runner: &impl CommandRunner,
    cwd: &Path,
    state: Option<&str>,
    limit: Option<i64>,
) -> RpcResult<GithubListPrsResponse> {
    if !is_git_repo_with_runner(runner, cwd).await {
        return Err(
            RpcError::invalid("workspace is not a git repository").with_reason("not_git_repo")
        );
    }
    let gh_state = match state
        .map(str::trim)
        .unwrap_or("open")
        .to_ascii_lowercase()
        .as_str()
    {
        "opened" | "open" | "" => "open",
        "merged" => "merged",
        "closed" => "closed",
        "all" => "all",
        other => {
            return Err(RpcError::invalid(format!(
                "unsupported PR state '{}'; expected open, merged, closed, or all",
                other
            )));
        }
    };
    let lim = limit.unwrap_or(30).clamp(1, 100).to_string();
    let (stdout, _) = run_gh_checked(
        runner,
        cwd,
        &[
            "pr",
            "list",
            "--state",
            gh_state,
            "--limit",
            &lim,
            "--json",
            GH_PR_JSON_FIELDS,
        ],
        GH_LIST_CHECK_TIMEOUT_MS,
        "gh pr list",
        false,
    )
    .await?;

    let arr: Value = serde_json::from_str(&stdout).map_err(|e| {
        RpcError::new(
            "GITHUB_PR_ERROR",
            format!("解析 gh pr list JSON 失败: {}", e),
        )
    })?;
    let prs: Vec<GithubPrItem> = arr
        .as_array()
        .map(|items| items.iter().map(parse_github_pr_item).collect())
        .unwrap_or_default();
    let repo = prs.first().and_then(|p| {
        p.web_url
            .strip_prefix("https://github.com/")
            .or_else(|| p.web_url.strip_prefix("http://github.com/"))
            .and_then(|rest| {
                let mut segs = rest.split('/');
                let owner = segs.next()?;
                let name = segs.next()?;
                if !owner.is_empty() && !name.is_empty() {
                    Some(format!("{}/{}", owner, name))
                } else {
                    None
                }
            })
    });
    Ok(GithubListPrsResponse { prs, repo })
}

pub async fn github_get_pr(cwd: &Path, number: i64) -> RpcResult<GithubPrItem> {
    github_get_pr_with_runner(&TokioCommandRunner, cwd, number).await
}

pub(super) async fn github_get_pr_with_runner(
    runner: &impl CommandRunner,
    cwd: &Path,
    number: i64,
) -> RpcResult<GithubPrItem> {
    if number <= 0 {
        return Err(RpcError::invalid("PR number must be a positive integer"));
    }
    if !is_git_repo_with_runner(runner, cwd).await {
        return Err(
            RpcError::invalid("workspace is not a git repository").with_reason("not_git_repo")
        );
    }
    let num_s = number.to_string();
    let (stdout, _) = run_gh_checked(
        runner,
        cwd,
        &["pr", "view", &num_s, "--json", GH_PR_JSON_FIELDS],
        GH_LIST_CHECK_TIMEOUT_MS,
        "gh pr view",
        false,
    )
    .await?;
    let v: Value = serde_json::from_str(&stdout).map_err(|e| {
        RpcError::new(
            "GITHUB_PR_ERROR",
            format!("解析 gh pr view JSON 失败: {}", e),
        )
    })?;
    Ok(parse_github_pr_item(&v))
}

pub async fn github_get_pr_diff(
    cwd: &Path,
    number: i64,
) -> RpcResult<(Vec<DiffFileEntry>, String, Value)> {
    github_get_pr_diff_with_runner(&TokioCommandRunner, cwd, number).await
}

pub(super) async fn github_get_pr_diff_with_runner(
    runner: &impl CommandRunner,
    cwd: &Path,
    number: i64,
) -> RpcResult<(Vec<DiffFileEntry>, String, Value)> {
    if number <= 0 {
        return Err(RpcError::invalid("PR number must be a positive integer"));
    }
    if !is_git_repo_with_runner(runner, cwd).await {
        return Err(
            RpcError::invalid("workspace is not a git repository").with_reason("not_git_repo")
        );
    }
    let num_s = number.to_string();
    let (stdout, _) = run_gh_checked(
        runner,
        cwd,
        &["pr", "diff", &num_s],
        GH_DIFF_TIMEOUT_MS,
        "gh pr diff",
        false,
    )
    .await?;
    Ok(parse_unified_diff_to_files(&stdout))
}

pub async fn github_get_pr_checks(cwd: &Path, number: i64) -> RpcResult<GithubPrChecksResponse> {
    github_get_pr_checks_with_runner(&TokioCommandRunner, cwd, number).await
}

pub(super) async fn github_get_pr_checks_with_runner(
    runner: &impl CommandRunner,
    cwd: &Path,
    number: i64,
) -> RpcResult<GithubPrChecksResponse> {
    if number <= 0 {
        return Err(RpcError::invalid("PR number must be a positive integer"));
    }
    if !is_git_repo_with_runner(runner, cwd).await {
        return Err(
            RpcError::invalid("workspace is not a git repository").with_reason("not_git_repo")
        );
    }
    let num_s = number.to_string();
    let stdout = match run_gh_checked(
        runner,
        cwd,
        &[
            "pr",
            "checks",
            &num_s,
            "--json",
            "name,state,bucket,link,workflow,description,startedAt,completedAt",
        ],
        GH_LIST_CHECK_TIMEOUT_MS,
        "gh pr checks",
        true,
    )
    .await
    {
        Ok((out, _)) => out,
        Err(e) if e.code == "GITHUB_PR_ERROR" && e.message.to_lowercase().contains("no checks") => {
            return Ok(GithubPrChecksResponse {
                number,
                checks: Vec::new(),
                summary: GithubPrChecksSummary {
                    total: 0,
                    passed: 0,
                    failed: 0,
                    pending: 0,
                    ci_status: "none".to_string(),
                },
            });
        }
        Err(e) => return Err(e),
    };

    let arr: Value = serde_json::from_str(&stdout).map_err(|e| {
        RpcError::new(
            "GITHUB_PR_ERROR",
            format!("解析 gh pr checks JSON 失败: {}", e),
        )
    })?;
    let mut checks = Vec::new();
    let mut passed = 0i64;
    let mut failed = 0i64;
    let mut pending = 0i64;
    if let Some(items) = arr.as_array() {
        for item in items {
            let bucket = item.get("bucket").and_then(Value::as_str).unwrap_or("");
            let raw_state = item.get("state").and_then(Value::as_str).unwrap_or("");
            let status = normalize_github_check_status(bucket, raw_state, "");
            match status.as_str() {
                "pass" => passed += 1,
                "fail" => failed += 1,
                _ => pending += 1,
            }
            checks.push(GithubPrCheckItem {
                name: item
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                status,
                raw_state: raw_state.to_string(),
                workflow: item
                    .get("workflow")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                description: item
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                link: item
                    .get("link")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                started_at: item
                    .get("startedAt")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                completed_at: item
                    .get("completedAt")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            });
        }
    }
    let total = passed + failed + pending;
    let ci_status = if total == 0 {
        "none"
    } else if failed > 0 {
        "fail"
    } else if pending > 0 {
        "pending"
    } else {
        "pass"
    };
    Ok(GithubPrChecksResponse {
        number,
        checks,
        summary: GithubPrChecksSummary {
            total,
            passed,
            failed,
            pending,
            ci_status: ci_status.to_string(),
        },
    })
}

pub async fn github_create_draft_pr(
    cwd: &Path,
    req: &GithubCreateDraftPrRequest,
) -> RpcResult<GithubCreateDraftPrResponse> {
    github_create_draft_pr_with_runner(&TokioCommandRunner, cwd, req).await
}

pub(super) async fn github_create_draft_pr_with_runner(
    runner: &impl CommandRunner,
    cwd: &Path,
    req: &GithubCreateDraftPrRequest,
) -> RpcResult<GithubCreateDraftPrResponse> {
    if !is_git_repo_with_runner(runner, cwd).await {
        return Err(
            RpcError::invalid("workspace is not a git repository").with_reason("not_git_repo")
        );
    }
    if req.draft == Some(false) {
        return Err(
            RpcError::forbidden("安全策略仅允许创建 Draft PR，禁止直接创建非草稿 PR")
                .with_reason("draft_only_policy"),
        );
    }
    if req.auto_merge == Some(true) {
        return Err(
            RpcError::forbidden("安全策略禁止自动合并 PR，合并必须由人工在 GitHub 完成")
                .with_reason("auto_merge_forbidden"),
        );
    }

    let source = validate_branch_name_with_runner(runner, cwd, &req.source_branch).await?;
    let target_raw = req
        .target_branch
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("main");
    let target = validate_branch_name_with_runner(runner, cwd, target_raw).await?;

    let title = req.title.trim();
    if title.is_empty() {
        return Err(RpcError::invalid("PR 标题 title 不能为空").with_reason("empty_pr_title"));
    }
    let body = req.body.as_deref().unwrap_or("");

    let (stdout, _) = run_gh_checked(
        runner,
        cwd,
        &[
            "pr", "create", "--draft", "--base", &target, "--head", &source, "--title", title,
            "--body", body,
        ],
        GH_DIFF_TIMEOUT_MS,
        "gh pr create",
        false,
    )
    .await?;

    let (url, number) = parse_pr_url_and_number(&stdout);
    Ok(GithubCreateDraftPrResponse {
        number,
        url,
        draft: true,
        source_branch: source,
        target_branch: target,
        title: title.to_string(),
        policy_note: "已创建 Draft PR（不自动合并，合并必须由人工在 GitHub 完成）".to_string(),
    })
}
