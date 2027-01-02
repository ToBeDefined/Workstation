use super::*;

pub(super) fn parse_pr_url_and_number(stdout: &str) -> (String, Option<i64>) {
    let url = stdout
        .split_whitespace()
        .find(|tok| {
            (tok.starts_with("https://") || tok.starts_with("http://")) && tok.contains("/pull/")
        })
        .or_else(|| stdout.lines().rev().map(str::trim).find(|l| !l.is_empty()))
        .unwrap_or("")
        .to_string();

    let number = url
        .rsplit("/pull/")
        .next()
        .and_then(|rest| rest.split(['/', '?', '#']).next())
        .and_then(|n| n.parse::<i64>().ok());

    (url, number)
}

pub(super) const GH_LIST_CHECK_TIMEOUT_MS: u64 = 30_000;
pub(super) const GH_DIFF_TIMEOUT_MS: u64 = 60_000;
pub(super) const GH_PR_JSON_FIELDS: &str = "number,title,state,isDraft,headRefName,baseRefName,url,author,body,headRefOid,updatedAt,statusCheckRollup";

pub(super) fn is_gh_auth_error(stderr: &str, stdout: &str) -> bool {
    let lower = format!("{}\n{}", stderr, stdout).to_lowercase();
    lower.contains("gh auth login")
        || lower.contains("not logged into any github")
        || lower.contains("authentication")
        || lower.contains("token")
        || lower.contains("401")
}

pub(super) async fn run_gh_checked(
    runner: &impl CommandRunner,
    cwd: &Path,
    args: &[&str],
    timeout_ms: u64,
    op_label: &str,
    allow_nonzero_json_array: bool,
) -> RpcResult<(String, String)> {
    let (success, stdout, stderr) = match runner.run_gh(cwd, args, timeout_ms).await {
        GhCommandOutcome::Output {
            success,
            stdout,
            stderr,
        } => (success, stdout, stderr),
        GhCommandOutcome::NotFound => {
            return Err(RpcError::new(
                "GH_CLI_UNAVAILABLE",
                "未找到 `gh` CLI，请安装 GitHub CLI 并运行 `gh auth login` 后重试",
            )
            .with_reason("gh_not_found"));
        }
        GhCommandOutcome::SpawnError(e) => {
            return Err(RpcError::new(
                "GITHUB_PR_ERROR",
                format!("启动 gh CLI 失败: {}", e),
            ));
        }
        GhCommandOutcome::TimedOut => {
            return Err(RpcError::new(
                "GH_TIMEOUT",
                format!("{} 执行超时，请检查网络或运行 `gh auth login`", op_label),
            )
            .with_reason("gh_timeout"));
        }
    };

    if !success {
        if allow_nonzero_json_array {
            let trimmed = stdout.trim();
            if trimmed.starts_with('[') && serde_json::from_str::<Value>(trimmed).is_ok() {
                return Ok((stdout, stderr));
            }
        }
        if is_gh_auth_error(&stderr, &stdout) {
            return Err(RpcError::new(
                "GH_AUTH_REQUIRED",
                format!(
                    "gh CLI 未登录或凭据失效，请先在终端运行 `gh auth login` 后重试：{}",
                    stderr.trim()
                ),
            )
            .with_reason("gh_auth_required"));
        }
        return Err(RpcError::new(
            "GITHUB_PR_ERROR",
            format!("{} 失败: {}", op_label, stderr.trim()),
        ));
    }

    Ok((stdout, stderr))
}

pub(super) fn normalize_github_pr_state(state: &str) -> String {
    match state.trim().to_ascii_lowercase().as_str() {
        "open" | "opened" => "open".to_string(),
        "merged" => "merged".to_string(),
        "closed" => "closed".to_string(),
        other if !other.is_empty() => other.to_string(),
        _ => "open".to_string(),
    }
}

pub(super) fn normalize_github_check_status(bucket: &str, state: &str, conclusion: &str) -> String {
    let b = bucket.trim().to_ascii_lowercase();
    match b.as_str() {
        "pass" | "skipping" => return "pass".to_string(),
        "fail" | "cancel" => return "fail".to_string(),
        "pending" => return "pending".to_string(),
        _ => {}
    }
    let c = conclusion.trim().to_ascii_lowercase();
    match c.as_str() {
        "success" | "neutral" | "skipped" => return "pass".to_string(),
        "failure" | "timed_out" | "cancelled" | "action_required" | "startup_failure" | "stale" => {
            return "fail".to_string();
        }
        _ => {}
    }
    let s = state.trim().to_ascii_lowercase();
    match s.as_str() {
        "success" | "pass" | "completed" => "pass".to_string(),
        "failure" | "error" | "fail" | "cancelled" | "timed_out" => "fail".to_string(),
        _ => "pending".to_string(),
    }
}

pub(super) fn summarize_rollup_checks(rollup: Option<&Value>) -> (i64, i64, i64, i64, String) {
    let Some(arr) = rollup.and_then(Value::as_array) else {
        return (0, 0, 0, 0, "none".to_string());
    };
    let mut passed = 0i64;
    let mut failed = 0i64;
    let mut pending = 0i64;
    for item in arr {
        let bucket = item.get("bucket").and_then(Value::as_str).unwrap_or("");
        let state = item
            .get("state")
            .or_else(|| item.get("status"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let conclusion = item.get("conclusion").and_then(Value::as_str).unwrap_or("");
        match normalize_github_check_status(bucket, state, conclusion).as_str() {
            "pass" => passed += 1,
            "fail" => failed += 1,
            _ => pending += 1,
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
    (passed, failed, pending, total, ci_status.to_string())
}

pub(super) fn parse_github_pr_item(v: &Value) -> GithubPrItem {
    let number = v.get("number").and_then(Value::as_i64).unwrap_or(0);
    let author = v
        .get("author")
        .and_then(|a| {
            a.get("login")
                .or_else(|| a.get("name"))
                .and_then(Value::as_str)
                .or_else(|| a.as_str())
        })
        .unwrap_or("")
        .to_string();
    let (checks_passed, checks_failed, checks_pending, checks_total, ci_status) =
        summarize_rollup_checks(v.get("statusCheckRollup"));
    GithubPrItem {
        iid: number,
        number,
        title: v
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        state: normalize_github_pr_state(v.get("state").and_then(Value::as_str).unwrap_or("open")),
        source_branch: v
            .get("headRefName")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        target_branch: v
            .get("baseRefName")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        web_url: v
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        author,
        draft: v.get("isDraft").and_then(Value::as_bool).unwrap_or(false),
        description: truncate_chars(v.get("body").and_then(Value::as_str).unwrap_or(""), 4000)
            .to_string(),
        head_sha: v
            .get("headRefOid")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        updated_at: v
            .get("updatedAt")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        ci_status,
        checks_passed,
        checks_failed,
        checks_pending,
        checks_total,
    }
}

pub(super) fn parse_unified_diff_to_files(raw_patch: &str) -> (Vec<DiffFileEntry>, String, Value) {
    let mut files = Vec::new();
    let mut sections: Vec<String> = Vec::new();
    let mut current = String::new();
    for line in raw_patch.lines() {
        if line.starts_with("diff --git ") && !current.is_empty() {
            sections.push(std::mem::take(&mut current));
        }
        current.push_str(line);
        current.push('\n');
    }
    if !current.is_empty() {
        sections.push(current);
    }

    for section in sections.iter().take(200) {
        let mut header_old = String::new();
        let mut header_new = String::new();
        let mut is_new = false;
        let mut is_del = false;
        for line in section.lines() {
            if let Some(rest) = line.strip_prefix("diff --git ") {
                let mut parts = rest.split_whitespace();
                if let Some(a) = parts.next() {
                    header_old = a.strip_prefix("a/").unwrap_or(a).to_string();
                }
                if let Some(b) = parts.next() {
                    header_new = b.strip_prefix("b/").unwrap_or(b).to_string();
                }
            } else if line.starts_with("new file mode ") || line == "--- /dev/null" {
                is_new = true;
            } else if line.starts_with("deleted file mode ") || line == "+++ /dev/null" {
                is_del = true;
            } else if let Some(p) = line.strip_prefix("+++ b/") {
                header_new = p.to_string();
            } else if let Some(p) = line.strip_prefix("--- a/") {
                header_old = p.to_string();
            } else if line.starts_with("@@") {
                break;
            }
        }
        let path = if !header_new.is_empty() {
            header_new.clone()
        } else {
            header_old.clone()
        };
        if path.is_empty() {
            continue;
        }
        let (old_c, new_c, adds, dels) = crate::gitlab::expand_patch(section);
        let status = if is_new {
            "added"
        } else if is_del {
            "deleted"
        } else {
            "modified"
        };
        files.push(DiffFileEntry {
            path,
            old_path: if header_old.is_empty() {
                None
            } else {
                Some(header_old)
            },
            status: status.into(),
            old_content: if is_new { String::new() } else { old_c },
            new_content: if is_del { String::new() } else { new_c },
            additions: adds,
            deletions: dels,
            staged: false,
            unstaged: false,
        });
    }

    let total_adds: i64 = files.iter().map(|f| f.additions).sum();
    let total_dels: i64 = files.iter().map(|f| f.deletions).sum();
    let max_patch_bytes = 4 * 1024 * 1024;
    let mut patch = raw_patch.to_string();
    let truncated = patch.len() > max_patch_bytes;
    if truncated {
        let mut end = max_patch_bytes;
        while !patch.is_char_boundary(end) && end > 0 {
            end -= 1;
        }
        patch.truncate(end);
    }
    let summary = json!({
        "files": files.len(),
        "additions": total_adds,
        "deletions": total_dels,
        "truncated": truncated,
    });
    (files, patch, summary)
}
