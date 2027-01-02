use super::validate::{
    decode_and_validate_image, guess_text_mime, validate_relative_workspace_path,
};
use super::{
    MAX_FILE_CONTEXT_BYTES, MAX_TOTAL_PAYLOAD_BYTES, ResolvedAttachment, validate_attachments,
};
use crate::types::{PromptAttachment, RpcError, RpcResult, truncate_chars};
use std::path::Path;

/// Validates and resolves all attachments (reading workspace files and fetching active git diffs).
pub async fn resolve_attachments(
    cwd: &Path,
    server_home: &Path,
    attachments: &[PromptAttachment],
) -> RpcResult<Vec<ResolvedAttachment>> {
    validate_attachments(cwd, server_home, attachments)?;
    if attachments.is_empty() {
        return Ok(Vec::new());
    }

    let mut cached_diff: Option<(Vec<crate::types::DiffFileEntry>, String)> = None;
    let mut resolved = Vec::with_capacity(attachments.len());
    let mut total_bytes: usize = 0;

    for att in attachments {
        match att {
            PromptAttachment::File {
                path,
                name,
                uri,
                mime_type,
                content,
            } => {
                let (raw_content, resolved_uri, display_path) = if let Some(inline) = content {
                    let disp = if path.trim().is_empty() {
                        name.clone()
                            .or_else(|| uri.clone())
                            .unwrap_or_else(|| "embedded-resource".to_string())
                    } else {
                        path.trim().to_string()
                    };
                    let u = uri
                        .clone()
                        .unwrap_or_else(|| format!("file://{}", cwd.join(&disp).to_string_lossy()));
                    (inline.clone(), u, disp)
                } else {
                    let (root, canon) =
                        validate_relative_workspace_path(cwd, server_home, path, true)?;
                    let root_s = root.to_string_lossy().into_owned();
                    let canon_s = canon.to_string_lossy().into_owned();
                    let text = tokio::task::spawn_blocking(move || {
                        crate::drivers::read_workspace_file(&root_s, &canon_s)
                    })
                    .await
                    .map_err(RpcError::internal)?
                    .map_err(RpcError::forbidden)?;
                    let u = uri
                        .clone()
                        .unwrap_or_else(|| format!("file://{}", canon.to_string_lossy()));
                    (text, u, path.trim().to_string())
                };

                let truncated = raw_content.len() > MAX_FILE_CONTEXT_BYTES;
                let bounded = if truncated {
                    truncate_chars(&raw_content, MAX_FILE_CONTEXT_BYTES)
                } else {
                    raw_content
                };
                total_bytes = total_bytes.saturating_add(bounded.len());
                if total_bytes > MAX_TOTAL_PAYLOAD_BYTES {
                    return Err(RpcError::invalid(format!(
                        "total attachment payload exceeds {} byte limit",
                        MAX_TOTAL_PAYLOAD_BYTES
                    )));
                }
                let disp_name = name
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| {
                        Path::new(&display_path)
                            .file_name()
                            .map(|f| f.to_string_lossy().into_owned())
                            .unwrap_or_else(|| display_path.clone())
                    });
                let mime = mime_type
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| guess_text_mime(&display_path).to_string());
                resolved.push(ResolvedAttachment::File {
                    path: display_path,
                    name: disp_name,
                    uri: resolved_uri,
                    mime_type: mime,
                    content: bounded,
                    truncated,
                });
            }
            PromptAttachment::Diff { path, label, patch } => {
                let target_path = path
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let raw_patch = if let Some(inline_patch) = patch {
                    inline_patch.clone()
                } else {
                    if cached_diff.is_none() {
                        let (files, full_patch, _) = crate::gitops::repo_diff(cwd).await?;
                        cached_diff = Some((files, full_patch));
                    }
                    let (files, full_patch) = cached_diff.as_ref().unwrap();
                    if let Some(ref filter_path) = target_path {
                        extract_file_diff(files, full_patch, filter_path)
                    } else {
                        full_patch.clone()
                    }
                };
                let truncated = raw_patch.len() > MAX_FILE_CONTEXT_BYTES;
                let bounded = if truncated {
                    truncate_chars(&raw_patch, MAX_FILE_CONTEXT_BYTES)
                } else {
                    raw_patch
                };
                total_bytes = total_bytes.saturating_add(bounded.len());
                if total_bytes > MAX_TOTAL_PAYLOAD_BYTES {
                    return Err(RpcError::invalid(format!(
                        "total attachment payload exceeds {} byte limit",
                        MAX_TOTAL_PAYLOAD_BYTES
                    )));
                }
                let disp_label = label
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| match &target_path {
                        Some(p) => format!("diff: {}", p),
                        None => "git diff (working tree)".to_string(),
                    });
                let diff_uri = match &target_path {
                    Some(p) => format!("diff://{}", p),
                    None => "diff://working-tree".to_string(),
                };
                resolved.push(ResolvedAttachment::Diff {
                    path: target_path,
                    label: disp_label,
                    uri: diff_uri,
                    patch: bounded,
                    truncated,
                });
            }
            PromptAttachment::Image {
                data,
                mime_type,
                name,
                ..
            } => {
                let (cleaned, mime, byte_size) = decode_and_validate_image(data, mime_type)?;
                total_bytes = total_bytes.saturating_add(byte_size);
                if total_bytes > MAX_TOTAL_PAYLOAD_BYTES {
                    return Err(RpcError::invalid(format!(
                        "total attachment payload exceeds {} byte limit",
                        MAX_TOTAL_PAYLOAD_BYTES
                    )));
                }
                let disp_name = name
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "image".to_string());
                resolved.push(ResolvedAttachment::Image {
                    name: disp_name,
                    mime_type: mime,
                    data: cleaned,
                    byte_size,
                });
            }
        }
    }

    Ok(resolved)
}

fn extract_file_diff(
    files: &[crate::types::DiffFileEntry],
    full_patch: &str,
    target_path: &str,
) -> String {
    let mut out = String::new();
    let mut in_target = false;
    for line in full_patch.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            let matches = rest.contains(&format!(" b/{}", target_path))
                || rest.contains(&format!(" a/{}", target_path));
            in_target = matches;
        }
        if in_target {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !out.is_empty() {
        return out;
    }
    if let Some(entry) = files.iter().find(|f| f.path == target_path) {
        return format!(
            "--- a/{path}\n+++ b/{path}\n@@ file summary: +{add} -{del} @@\n{new_content}",
            path = entry.path,
            add = entry.additions,
            del = entry.deletions,
            new_content = entry.new_content
        );
    }
    String::new()
}
