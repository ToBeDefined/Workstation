use super::*;

pub(super) fn parse_hunk_header_counts(line: &str) -> Option<(usize, usize)> {
    let rest = line.strip_prefix("@@ ")?;
    let end_idx = rest.find(" @@")?;
    let range_spec = &rest[..end_idx];
    let mut parts = range_spec.split_whitespace();
    let old_part = parts.next()?.strip_prefix('-')?;
    let new_part = parts.next()?.strip_prefix('+')?;
    let parse_count = |spec: &str| -> Option<usize> {
        if let Some((start_s, count_s)) = spec.split_once(',') {
            let _ = start_s.parse::<usize>().ok()?;
            count_s.parse::<usize>().ok()
        } else {
            let _ = spec.parse::<usize>().ok()?;
            Some(1)
        }
    };
    Some((parse_count(old_part)?, parse_count(new_part)?))
}

pub(super) fn normalize_patch_header_path(
    raw: &str,
    expected_prefix: Option<&str>,
) -> RpcResult<Option<String>> {
    let trimmed = raw.split('\t').next().unwrap_or(raw).trim();
    if trimmed == "/dev/null" {
        return Ok(None);
    }
    let unquoted = trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(trimmed);
    if unquoted.is_empty() || unquoted.contains('\0') {
        return Err(RpcError::invalid("invalid patch file path header"));
    }
    let without_prefix = match expected_prefix {
        Some(prefix) => unquoted.strip_prefix(prefix).unwrap_or(unquoted),
        None => unquoted,
    };
    let norm_slashes = without_prefix.replace('\\', "/");
    if norm_slashes.starts_with('/') || Path::new(without_prefix).is_absolute() {
        return Err(RpcError::forbidden("patch header contains absolute path")
            .with_reason("path_traversal"));
    }
    let mut clean_parts: Vec<&str> = Vec::new();
    for seg in norm_slashes.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." || seg == ".git" {
            return Err(
                RpcError::forbidden("patch header contains path traversal or .git")
                    .with_reason("path_traversal"),
            );
        }
        clean_parts.push(seg);
    }
    if clean_parts.is_empty() {
        return Err(RpcError::invalid("invalid patch file path header"));
    }
    Ok(Some(clean_parts.join("/")))
}

pub(super) fn parse_diff_git_paths(rest: &str) -> RpcResult<(String, String)> {
    let trimmed = rest.trim();
    if let Some((a_part, b_part)) = trimmed.split_once(" b/") {
        let a_norm = normalize_patch_header_path(a_part, Some("a/"))?
            .ok_or_else(|| RpcError::invalid("invalid diff --git header"))?;
        let b_norm = normalize_patch_header_path(&format!("b/{b_part}"), Some("b/"))?
            .ok_or_else(|| RpcError::invalid("invalid diff --git header"))?;
        return Ok((a_norm, b_norm));
    }
    let mut tokens = trimmed.split_whitespace();
    let a_raw = tokens
        .next()
        .ok_or_else(|| RpcError::invalid("invalid diff --git header"))?;
    let b_raw = tokens
        .next()
        .ok_or_else(|| RpcError::invalid("invalid diff --git header"))?;
    if tokens.next().is_some() {
        return Err(RpcError::invalid("invalid diff --git header"));
    }
    let a_norm = normalize_patch_header_path(a_raw, Some("a/"))?
        .ok_or_else(|| RpcError::invalid("invalid diff --git header"))?;
    let b_norm = normalize_patch_header_path(b_raw, Some("b/"))?
        .ok_or_else(|| RpcError::invalid("invalid diff --git header"))?;
    Ok((a_norm, b_norm))
}

pub fn validate_single_file_hunk_patch(norm_rel: &str, patch: &str) -> RpcResult<String> {
    if patch.trim().is_empty() {
        return Err(RpcError::invalid("patch required"));
    }
    if patch.contains('\0') {
        return Err(RpcError::invalid("binary patches are not supported"));
    }
    if patch.len() > MAX_DIFF_PATCH_BYTES {
        return Err(RpcError::invalid("patch exceeds maximum allowed size"));
    }

    let mut diff_git_headers = 0usize;
    let mut minus_headers = 0usize;
    let mut plus_headers = 0usize;
    let mut hunk_count = 0usize;
    let mut matched_target = false;
    let mut old_rem = 0usize;
    let mut new_rem = 0usize;

    let mut raw_lines: Vec<&str> = patch.split('\n').collect();
    if patch.ends_with('\n') {
        raw_lines.pop();
    }

    for raw in raw_lines {
        if old_rem > 0 || new_rem > 0 {
            if let Some(first) = raw.as_bytes().first().copied() {
                match first {
                    b' ' => {
                        old_rem = old_rem.saturating_sub(1);
                        new_rem = new_rem.saturating_sub(1);
                    }
                    b'-' => {
                        old_rem = old_rem.saturating_sub(1);
                    }
                    b'+' => {
                        new_rem = new_rem.saturating_sub(1);
                    }
                    b'\\' => {}
                    _ => {
                        return Err(RpcError::invalid("malformed unified diff hunk line"));
                    }
                }
            } else {
                // Empty line in unified diff body represents an empty context line.
                old_rem = old_rem.saturating_sub(1);
                new_rem = new_rem.saturating_sub(1);
            }
            continue;
        }

        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.starts_with("GIT binary patch") || line.starts_with("Binary files ") {
            return Err(RpcError::invalid(
                "binary patches are not supported for hunk operations",
            ));
        }
        if let Some(rest) = line.strip_prefix("diff --git ") {
            diff_git_headers += 1;
            if diff_git_headers > 1 {
                return Err(RpcError::invalid(
                    "multi-file patches are not allowed for hunk operations",
                ));
            }
            let (a_norm, b_norm) = parse_diff_git_paths(rest)?;
            if a_norm != norm_rel || b_norm != norm_rel {
                return Err(RpcError::invalid(format!(
                    "patch target '{}' / '{}' does not match path '{}'",
                    a_norm, b_norm, norm_rel
                )));
            }
            matched_target = true;
            continue;
        }
        if let Some(rest) = line.strip_prefix("--- ") {
            minus_headers += 1;
            if minus_headers > 1 {
                return Err(RpcError::invalid(
                    "multi-file patches are not allowed for hunk operations",
                ));
            }
            if let Some(p) = normalize_patch_header_path(rest, Some("a/"))? {
                if p != norm_rel {
                    return Err(RpcError::invalid(format!(
                        "patch header '{}' does not match path '{}'",
                        p, norm_rel
                    )));
                }
                matched_target = true;
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("+++ ") {
            plus_headers += 1;
            if plus_headers > 1 {
                return Err(RpcError::invalid(
                    "multi-file patches are not allowed for hunk operations",
                ));
            }
            if let Some(p) = normalize_patch_header_path(rest, Some("b/"))? {
                if p != norm_rel {
                    return Err(RpcError::invalid(format!(
                        "patch header '{}' does not match path '{}'",
                        p, norm_rel
                    )));
                }
                matched_target = true;
            }
            continue;
        }
        if let Some(rest) = line
            .strip_prefix("rename from ")
            .or_else(|| line.strip_prefix("rename to "))
            .or_else(|| line.strip_prefix("copy from "))
            .or_else(|| line.strip_prefix("copy to "))
        {
            if let Some(p) = normalize_patch_header_path(rest, None)?
                && p != norm_rel
            {
                return Err(RpcError::invalid(format!(
                    "patch rename/copy target '{}' does not match path '{}'",
                    p, norm_rel
                )));
            }
            continue;
        }
        if line.starts_with("@@ ") {
            let (old_c, new_c) = parse_hunk_header_counts(line)
                .ok_or_else(|| RpcError::invalid("invalid unified diff hunk header"))?;
            hunk_count += 1;
            old_rem = old_c;
            new_rem = new_c;
            continue;
        }
    }

    if minus_headers != 1 || plus_headers != 1 || !matched_target {
        return Err(RpcError::invalid(
            "patch must target exactly one file matching path",
        ));
    }
    if hunk_count == 0 {
        return Err(RpcError::invalid("patch must contain at least one hunk"));
    }
    if old_rem != 0 || new_rem != 0 {
        return Err(RpcError::invalid("truncated unified diff hunk"));
    }

    let mut normalized = patch.to_string();
    if !normalized.ends_with('\n') {
        normalized.push('\n');
    }
    Ok(normalized)
}
