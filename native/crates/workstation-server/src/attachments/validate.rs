use super::{
    ALLOWED_IMAGE_MIME_TYPES, MAX_ATTACHMENTS_PER_PROMPT, MAX_FILE_CONTEXT_BYTES, MAX_IMAGE_BYTES,
    MAX_TOTAL_PAYLOAD_BYTES, is_allowed_image_mime,
};
use crate::types::{PromptAttachment, RpcError, RpcResult};
use base64::Engine;
use std::path::{Component, Path, PathBuf};

pub(super) fn guess_text_mime(path: &str) -> &'static str {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".rs") {
        "text/x-rust"
    } else if lower.ends_with(".ts") || lower.ends_with(".tsx") {
        "text/typescript"
    } else if lower.ends_with(".js") || lower.ends_with(".jsx") {
        "text/javascript"
    } else if lower.ends_with(".json") {
        "application/json"
    } else if lower.ends_with(".md") {
        "text/markdown"
    } else if lower.ends_with(".toml") {
        "application/toml"
    } else if lower.ends_with(".yaml") || lower.ends_with(".yml") {
        "application/yaml"
    } else if lower.ends_with(".py") {
        "text/x-python"
    } else if lower.ends_with(".sh") {
        "text/x-shellscript"
    } else {
        "text/plain"
    }
}

pub(super) fn is_forbidden_server_home_path(canon_path: &Path, server_home: &Path) -> bool {
    if !crate::workspace::is_inside_server_home(canon_path, server_home) {
        return false;
    }
    let canon_home =
        std::fs::canonicalize(server_home).unwrap_or_else(|_| server_home.to_path_buf());
    let in_worktrees = canon_path.starts_with(canon_home.join("worktrees"));
    let in_pool = canon_path.starts_with(canon_home.join("pool"));
    !(in_worktrees || in_pool)
}

/// Canonicalizes `path` if it exists; otherwise canonicalizes its deepest existing
/// ancestor and appends the remaining non-existent tail. Returns `None` if `path`
/// contains parent-directory (`..`) components or has no existing ancestor.
pub(super) fn canonicalize_existing_or_ancestor(path: &Path) -> Option<PathBuf> {
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return None;
    }
    if let Ok(canon) = std::fs::canonicalize(path) {
        return Some(canon);
    }
    for ancestor in path.ancestors().skip(1) {
        if let Ok(canon_ancestor) = std::fs::canonicalize(ancestor) {
            let tail = path.strip_prefix(ancestor).ok()?;
            return Some(canon_ancestor.join(tail));
        }
    }
    None
}

pub(super) fn validate_relative_workspace_path(
    cwd: &Path,
    server_home: &Path,
    raw_path: &str,
    must_exist: bool,
) -> RpcResult<(PathBuf, PathBuf)> {
    let root = std::fs::canonicalize(cwd)
        .map_err(|e| RpcError::not_found(format!("workspace root does not exist: {}", e)))?;
    if is_forbidden_server_home_path(&root, server_home) {
        return Err(RpcError::forbidden(
            "reading server home directory is forbidden",
        ));
    }
    if crate::drivers::has_sensitive_dir_component(&root) {
        return Err(RpcError::forbidden(
            "reading sensitive or .git directories is forbidden",
        ));
    }

    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err(RpcError::invalid("attachment file path must not be empty"));
    }
    let rel_path = Path::new(trimmed);
    if rel_path
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(RpcError::forbidden(format!(
            "attachment path '{}' escapes workspace root",
            trimmed
        )));
    }
    let joined = if rel_path.is_absolute() {
        rel_path.to_path_buf()
    } else {
        root.join(rel_path)
    };
    if crate::drivers::has_sensitive_dir_component(&joined) {
        return Err(RpcError::forbidden(
            "reading sensitive or .git directories is forbidden",
        ));
    }
    if must_exist || joined.exists() {
        let canon = std::fs::canonicalize(&joined).map_err(|e| {
            RpcError::forbidden(format!(
                "cannot resolve attachment path '{}': {}",
                trimmed, e
            ))
        })?;
        if !canon.starts_with(&root) {
            return Err(RpcError::forbidden(format!(
                "attachment path '{}' resolves outside workspace root",
                trimmed
            )));
        }
        if is_forbidden_server_home_path(&canon, server_home) {
            return Err(RpcError::forbidden(
                "reading server home directory is forbidden",
            ));
        }
        if crate::drivers::has_sensitive_dir_component(&canon) {
            return Err(RpcError::forbidden(
                "reading sensitive or .git directories is forbidden",
            ));
        }
        Ok((root, canon))
    } else {
        let resolved = canonicalize_existing_or_ancestor(&joined).ok_or_else(|| {
            RpcError::forbidden(format!(
                "attachment path '{}' escapes workspace root",
                trimmed
            ))
        })?;
        if !resolved.starts_with(&root) {
            return Err(RpcError::forbidden(format!(
                "attachment path '{}' escapes workspace root",
                trimmed
            )));
        }
        if is_forbidden_server_home_path(&resolved, server_home) {
            return Err(RpcError::forbidden(
                "reading server home directory is forbidden",
            ));
        }
        if crate::drivers::has_sensitive_dir_component(&resolved) {
            return Err(RpcError::forbidden(
                "reading sensitive or .git directories is forbidden",
            ));
        }
        Ok((root, resolved))
    }
}

pub(super) fn decode_and_validate_image(
    data: &str,
    mime_type: &str,
) -> RpcResult<(String, String, usize)> {
    let mime = mime_type.trim().to_ascii_lowercase();
    if !is_allowed_image_mime(&mime) {
        return Err(RpcError::invalid(format!(
            "unsupported image MIME type '{}'; allowed: {}",
            mime_type,
            ALLOWED_IMAGE_MIME_TYPES.join(", ")
        )));
    }
    let cleaned: String = data.chars().filter(|c| !c.is_whitespace()).collect();
    if cleaned.is_empty() {
        return Err(RpcError::invalid("image attachment data must not be empty"));
    }
    // Reject obviously oversized base64 before allocating full decode buffer.
    let max_b64_len = MAX_IMAGE_BYTES.div_ceil(3) * 4 + 8;
    if cleaned.len() > max_b64_len {
        return Err(RpcError::invalid(format!(
            "image attachment exceeds {} byte limit",
            MAX_IMAGE_BYTES
        )));
    }
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(&cleaned)
        .map_err(|e| RpcError::invalid(format!("invalid base64 image data: {}", e)))?;
    if decoded.is_empty() {
        return Err(RpcError::invalid("image attachment decoded to 0 bytes"));
    }
    if decoded.len() > MAX_IMAGE_BYTES {
        return Err(RpcError::invalid(format!(
            "image attachment ({} bytes) exceeds {} byte limit",
            decoded.len(),
            MAX_IMAGE_BYTES
        )));
    }
    Ok((cleaned, mime, decoded.len()))
}

/// Validates attachment count, MIME types, sizes, and workspace path safety synchronously
/// (without reading file contents or running git diff).
pub fn validate_attachments(
    cwd: &Path,
    server_home: &Path,
    attachments: &[PromptAttachment],
) -> RpcResult<()> {
    if attachments.is_empty() {
        return Ok(());
    }
    if attachments.len() > MAX_ATTACHMENTS_PER_PROMPT {
        return Err(RpcError::invalid(format!(
            "too many attachments ({}); maximum is {}",
            attachments.len(),
            MAX_ATTACHMENTS_PER_PROMPT
        )));
    }

    let mut total_bytes: usize = 0;
    for att in attachments {
        match att {
            PromptAttachment::File {
                path, uri, content, ..
            } => {
                // If an embedded text block was supplied (e.g. via ACP embeddedContext),
                // validate path safety if it refers to a workspace path; otherwise validate
                // that the referenced file exists inside the workspace root.
                if let Some(inline) = content {
                    if let Some(u) = uri.as_deref()
                        && let Some(stripped) = u.strip_prefix("file://")
                    {
                        let candidate = Path::new(stripped);
                        if candidate.is_absolute() {
                            let root = std::fs::canonicalize(cwd).map_err(|e| {
                                RpcError::not_found(format!("workspace root does not exist: {}", e))
                            })?;
                            let Some(resolved) = canonicalize_existing_or_ancestor(candidate)
                            else {
                                return Err(RpcError::forbidden(format!(
                                    "embedded resource URI '{}' is outside workspace or sensitive",
                                    u
                                )));
                            };
                            if !resolved.starts_with(&root)
                                || is_forbidden_server_home_path(&resolved, server_home)
                                || crate::drivers::has_sensitive_dir_component(&resolved)
                            {
                                return Err(RpcError::forbidden(format!(
                                    "embedded resource URI '{}' is outside workspace or sensitive",
                                    u
                                )));
                            }
                        }
                    } else if !path.trim().is_empty() {
                        validate_relative_workspace_path(cwd, server_home, path, false)?;
                    }
                    total_bytes =
                        total_bytes.saturating_add(inline.len().min(MAX_FILE_CONTEXT_BYTES));
                } else {
                    validate_relative_workspace_path(cwd, server_home, path, true)?;
                }
            }
            PromptAttachment::Diff { path, patch, .. } => {
                if let Some(p) = path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    validate_relative_workspace_path(cwd, server_home, p, false)?;
                }
                if let Some(inline_patch) = patch {
                    total_bytes =
                        total_bytes.saturating_add(inline_patch.len().min(MAX_FILE_CONTEXT_BYTES));
                }
            }
            PromptAttachment::Image {
                data, mime_type, ..
            } => {
                let (_, _, decoded_len) = decode_and_validate_image(data, mime_type)?;
                total_bytes = total_bytes.saturating_add(decoded_len);
            }
        }
        if total_bytes > MAX_TOTAL_PAYLOAD_BYTES {
            return Err(RpcError::invalid(format!(
                "total attachment payload exceeds {} byte limit",
                MAX_TOTAL_PAYLOAD_BYTES
            )));
        }
    }
    Ok(())
}

/// Rewrites absolute workspace paths and `file://` URIs that point inside `task_cwd`
/// so they resolve inside `eff_cwd` when a task runs in an isolated worktree or pool slot.
pub fn rebase_attachments_for_worktree(
    task_cwd: &Path,
    eff_cwd: &Path,
    attachments: &mut [PromptAttachment],
) {
    if attachments.is_empty() || task_cwd == eff_cwd {
        return;
    }
    let canon_task = std::fs::canonicalize(task_cwd).unwrap_or_else(|_| task_cwd.to_path_buf());
    let canon_eff = std::fs::canonicalize(eff_cwd).unwrap_or_else(|_| eff_cwd.to_path_buf());
    if canon_task == canon_eff {
        return;
    }

    let strip_task_prefix = |p: &Path| -> Option<PathBuf> {
        if let Ok(rel) = p.strip_prefix(&canon_task) {
            return Some(rel.to_path_buf());
        }
        if let Ok(rel) = p.strip_prefix(task_cwd) {
            return Some(rel.to_path_buf());
        }
        if let Some(cp) = canonicalize_existing_or_ancestor(p)
            && let Ok(rel) = cp.strip_prefix(&canon_task)
        {
            return Some(rel.to_path_buf());
        }
        None
    };

    for att in attachments.iter_mut() {
        if let PromptAttachment::File { path, uri, .. } = att {
            let p = Path::new(path.trim());
            if p.is_absolute()
                && let Some(rel) = strip_task_prefix(p)
            {
                *path = rel.to_string_lossy().into_owned();
            }
            if let Some(u) = uri.as_deref()
                && let Some(stripped) = u.strip_prefix("file://")
            {
                let up = Path::new(stripped);
                if up.is_absolute()
                    && let Some(rel) = strip_task_prefix(up)
                {
                    *uri = Some(format!("file://{}", canon_eff.join(rel).to_string_lossy()));
                }
            }
        }
    }
}
