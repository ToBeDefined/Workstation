use super::*;

pub fn validate_branch_name_syntax(raw: &str) -> RpcResult<String> {
    let name = raw.trim();
    if name.is_empty() || name.len() > 200 {
        return Err(RpcError::invalid("分支名称不能为空且长度不能超过 200 字符")
            .with_reason("invalid_branch_name"));
    }
    if name.starts_with('-') {
        return Err(RpcError::invalid("分支名称不能以 '-' 开头（禁止参数注入）")
            .with_reason("invalid_branch_name"));
    }
    if name == "HEAD"
        || name == "@"
        || name.starts_with('/')
        || name.ends_with('/')
        || name.starts_with('.')
        || name.ends_with('.')
        || name.ends_with(".lock")
        || name.contains("..")
        || name.contains("@{")
        || name.contains("//")
    {
        return Err(RpcError::invalid(format!("非法的 Git 分支名称: {}", name))
            .with_reason("invalid_branch_name"));
    }
    if name.chars().any(|c| {
        c.is_ascii_control()
            || c.is_whitespace()
            || matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\')
    }) {
        return Err(RpcError::invalid(format!("分支名称包含非法字符: {}", name))
            .with_reason("invalid_branch_name"));
    }
    for seg in name.split('/') {
        if seg.is_empty() || seg.starts_with('.') || seg.ends_with(".lock") {
            return Err(
                RpcError::invalid(format!("非法的 Git 分支路径段: {}", name))
                    .with_reason("invalid_branch_name"),
            );
        }
    }
    Ok(name.to_string())
}

pub(super) async fn validate_branch_name_with_runner(
    runner: &impl CommandRunner,
    cwd: &Path,
    raw: &str,
) -> RpcResult<String> {
    let name = validate_branch_name_syntax(raw)?;
    let (code, _, _) = runner
        .run_git(cwd, &["check-ref-format", "--branch", &name], 5_000)
        .await;
    if code != 0 {
        return Err(RpcError::invalid(format!("Git 拒绝该分支名称: {}", name))
            .with_reason("invalid_branch_name"));
    }
    Ok(name)
}

pub fn validate_remote_name(raw: &str) -> RpcResult<String> {
    let name = raw.trim();
    if name.is_empty() || name.len() > 128 || name.starts_with('-') {
        return Err(RpcError::invalid(format!("非法的 Git 远端名称: {}", raw))
            .with_reason("invalid_remote_name"));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/'))
    {
        return Err(RpcError::invalid(format!("远端名称包含非法字符: {}", name))
            .with_reason("invalid_remote_name"));
    }
    Ok(name.to_string())
}

pub fn is_protected_branch_name(branch: &str) -> bool {
    matches!(branch.trim(), "main" | "master" | "HEAD")
}

/// Parses a Git remote URL into `(provider, repo_slug, sanitized_url)`.
/// `provider` is `"github"`, `"gitlab"`, or `"unknown"`.
pub fn parse_remote_provider(raw_url: &str) -> (String, Option<String>, String) {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return ("unknown".into(), None, String::new());
    }

    let (host, path_part, sanitized) = if let Ok(mut parsed) = reqwest::Url::parse(trimmed) {
        let host = parsed.host_str().unwrap_or("").to_lowercase();
        let path = parsed.path().trim_start_matches('/').to_string();
        if !parsed.username().is_empty() || parsed.password().is_some() {
            let _ = parsed.set_username("");
            let _ = parsed.set_password(None);
        }
        (host, path, parsed.to_string())
    } else if let Some((left, right)) = trimmed.split_once(':') {
        // SCP-like syntax: git@github.com:owner/repo.git
        if !left.contains('/') && !left.is_empty() && !right.is_empty() {
            let host = left
                .rsplit_once('@')
                .map(|(_, h)| h)
                .unwrap_or(left)
                .to_lowercase();
            (
                host,
                right.trim_start_matches('/').to_string(),
                trimmed.to_string(),
            )
        } else {
            return ("unknown".into(), None, trimmed.to_string());
        }
    } else {
        return ("unknown".into(), None, trimmed.to_string());
    };

    if host.is_empty() {
        return ("unknown".into(), None, sanitized);
    }

    let slug = path_part
        .trim_matches('/')
        .strip_suffix(".git")
        .unwrap_or_else(|| path_part.trim_matches('/'))
        .to_string();
    let repo_slug = if slug.contains('/') && !slug.is_empty() {
        Some(slug)
    } else {
        None
    };

    let provider =
        if host == "github.com" || host.ends_with(".github.com") || host.contains("github") {
            "github"
        } else if host == "gitlab.com" || host.ends_with(".gitlab.com") || host.contains("gitlab") {
            "gitlab"
        } else {
            "unknown"
        };

    (provider.to_string(), repo_slug, sanitized)
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct PorcelainV2Status {
    pub(super) oid: Option<String>,
    pub(super) branch: Option<String>,
    pub(super) detached: bool,
    pub(super) ahead_behind: Option<(i64, i64)>,
    pub(super) dirty_count: i64,
    pub(super) untracked_count: i64,
    pub(super) staged_count: i64,
    pub(super) unstaged_count: i64,
}

pub(super) fn parse_porcelain_v2_status(status_out: &str) -> PorcelainV2Status {
    let parts: Vec<&str> = status_out.split('\0').collect();
    let mut i = 0usize;
    let mut oid: Option<String> = None;
    let mut raw_head: Option<String> = None;
    let mut ahead_behind: Option<(i64, i64)> = None;
    let mut dirty = 0i64;
    let mut untracked = 0i64;
    let mut staged = 0i64;
    let mut unstaged = 0i64;

    while i < parts.len() {
        let entry = parts[i];
        i += 1;
        if entry.is_empty() {
            continue;
        }
        if let Some(rest) = entry.strip_prefix("# ") {
            if let Some(val) = rest.strip_prefix("branch.oid ") {
                let v = val.trim();
                if !v.is_empty() {
                    oid = Some(v.to_string());
                }
            } else if let Some(val) = rest.strip_prefix("branch.head ") {
                let v = val.trim();
                if !v.is_empty() {
                    raw_head = Some(v.to_string());
                }
            } else if let Some(val) = rest.strip_prefix("branch.ab ") {
                let mut toks = val.split_whitespace();
                let parsed_ab = toks.next().zip(toks.next()).and_then(|(a_tok, b_tok)| {
                    let ahead = a_tok.strip_prefix('+')?.parse::<i64>().ok()?;
                    let behind = b_tok.strip_prefix('-')?.parse::<i64>().ok()?;
                    Some((ahead, behind))
                });
                if parsed_ab.is_some() {
                    ahead_behind = parsed_ab;
                }
            }
            continue;
        }

        if entry.starts_with("? ") {
            dirty += 1;
            untracked += 1;
            unstaged += 1;
            continue;
        }

        if entry.starts_with("! ") {
            continue;
        }

        let is_rename_or_copy = entry.starts_with("2 ");
        if is_rename_or_copy && i < parts.len() {
            // Skip trailing NUL-separated origPath so renames/copies are not double-counted.
            i += 1;
        }

        if (entry.starts_with("1 ") || is_rename_or_copy || entry.starts_with("u "))
            && entry.len() >= 4
        {
            dirty += 1;
            let bytes = entry.as_bytes();
            let x = bytes[2];
            let y = bytes[3];
            if x != b'.' && x != b' ' {
                staged += 1;
            }
            if y != b'.' && y != b' ' {
                unstaged += 1;
            }
        }
    }

    let (branch, detached) = match raw_head.as_deref() {
        Some("(detached)") => (None, oid.as_deref().is_some_and(|o| o != "(initial)")),
        Some(name) if !name.is_empty() => (Some(name.to_string()), false),
        _ => (None, false),
    };

    PorcelainV2Status {
        oid,
        branch,
        detached,
        ahead_behind,
        dirty_count: dirty,
        untracked_count: untracked,
        staged_count: staged,
        unstaged_count: unstaged,
    }
}

pub(super) fn parse_remote_v(out: &str) -> (Option<String>, Option<String>) {
    let mut first: Option<(String, Option<String>)> = None;
    let mut origin: Option<(String, Option<String>)> = None;

    for raw_line in out.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((name, rest)) = line.split_once('\t') else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        let rest = rest.trim();
        let fetch_url = if let Some(url) = rest.strip_suffix(" (fetch)") {
            let url = url.trim();
            if url.is_empty() {
                None
            } else {
                Some(url.to_string())
            }
        } else if rest.ends_with(" (push)") {
            continue;
        } else if !rest.is_empty() {
            Some(rest.to_string())
        } else {
            None
        };

        if name == "origin" {
            if origin.is_none() {
                origin = Some((name.to_string(), fetch_url));
            }
        } else if first.is_none() {
            first = Some((name.to_string(), fetch_url));
        }
    }

    match origin.or(first) {
        Some((name, url)) => (Some(name), url),
        None => (None, None),
    }
}

pub(super) fn resolve_default_target_branch(for_each_ref_out: &str, remote: &str) -> String {
    let mut refs: Vec<(&str, &str)> = Vec::new();
    for raw_line in for_each_ref_out.lines() {
        let line = raw_line.trim_end_matches(['\r', '\n']);
        if line.trim().is_empty() {
            continue;
        }
        let (refname, symref) = match line.split_once('\t') {
            Some((r, s)) => (r.trim(), s.trim()),
            None => (line.trim(), ""),
        };
        if !refname.is_empty() {
            refs.push((refname, symref));
        }
    }

    let remote_head = format!("refs/remotes/{}/HEAD", remote);
    if let Some((_, symref)) = refs.iter().find(|(r, _)| *r == remote_head) {
        let prefix = format!("{}/", remote);
        let stripped = symref.strip_prefix(&prefix).unwrap_or(symref);
        if !stripped.is_empty() {
            return stripped.to_string();
        }
    }

    let remote_main = format!("refs/remotes/{}/main", remote);
    let remote_master = format!("refs/remotes/{}/master", remote);
    let candidates = [
        ("refs/heads/main", "main"),
        (remote_main.as_str(), "main"),
        ("refs/heads/master", "master"),
        (remote_master.as_str(), "master"),
    ];
    for (ref_name, branch_name) in candidates {
        if refs.iter().any(|(r, _)| *r == ref_name) {
            return branch_name.to_string();
        }
    }

    "main".to_string()
}
