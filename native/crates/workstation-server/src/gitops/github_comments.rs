use super::*;

pub async fn github_get_pr_comments(
    cwd: &Path,
    number: i64,
) -> RpcResult<GithubPrCommentsResponse> {
    github_get_pr_comments_with_runner(&TokioCommandRunner, cwd, number).await
}

pub(super) async fn github_get_pr_comments_with_runner(
    runner: &impl CommandRunner,
    cwd: &Path,
    number: i64,
) -> RpcResult<GithubPrCommentsResponse> {
    if number <= 0 {
        return Err(RpcError::invalid("PR number must be a positive integer"));
    }
    if !is_git_repo_with_runner(runner, cwd).await {
        return Err(
            RpcError::invalid("workspace is not a git repository").with_reason("not_git_repo")
        );
    }

    let review_endpoint = format!(
        "repos/{{owner}}/{{repo}}/pulls/{}/comments?per_page=100",
        number
    );
    let issue_endpoint = format!(
        "repos/{{owner}}/{{repo}}/issues/{}/comments?per_page=100",
        number
    );

    let (review_out, _) = run_gh_checked(
        runner,
        cwd,
        &["api", "-X", "GET", &review_endpoint],
        GH_LIST_CHECK_TIMEOUT_MS,
        "gh api pulls/comments",
        false,
    )
    .await?;
    let (issue_out, _) = run_gh_checked(
        runner,
        cwd,
        &["api", "-X", "GET", &issue_endpoint],
        GH_LIST_CHECK_TIMEOUT_MS,
        "gh api issues/comments",
        false,
    )
    .await?;

    let mut comments = Vec::new();

    if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&review_out) {
        for item in items {
            let id = item
                .get("id")
                .map(|v| v.to_string())
                .unwrap_or_else(|| format!("review-{}", comments.len()));
            let author = item
                .get("user")
                .and_then(|u| u.get("login"))
                .and_then(Value::as_str)
                .unwrap_or("reviewer")
                .to_string();
            let body = item
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if body.is_empty() {
                continue;
            }
            let path = item
                .get("path")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let line = item
                .get("line")
                .or_else(|| item.get("original_line"))
                .and_then(Value::as_i64);
            comments.push(GithubPrCommentItem {
                id: format!("review:{id}"),
                kind: "review".to_string(),
                author,
                body: truncate_chars(&body, 2000).to_string(),
                path,
                line,
                created_at: item
                    .get("created_at")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                url: item
                    .get("html_url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            });
        }
    }

    if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&issue_out) {
        for item in items {
            let id = item
                .get("id")
                .map(|v| v.to_string())
                .unwrap_or_else(|| format!("issue-{}", comments.len()));
            let author = item
                .get("user")
                .and_then(|u| u.get("login"))
                .and_then(Value::as_str)
                .unwrap_or("commenter")
                .to_string();
            let body = item
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if body.is_empty() {
                continue;
            }
            comments.push(GithubPrCommentItem {
                id: format!("issue:{id}"),
                kind: "issue".to_string(),
                author,
                body: truncate_chars(&body, 2000).to_string(),
                path: None,
                line: None,
                created_at: item
                    .get("created_at")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                url: item
                    .get("html_url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            });
        }
    }

    comments.sort_by(|a, b| a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)));
    Ok(GithubPrCommentsResponse { number, comments })
}
