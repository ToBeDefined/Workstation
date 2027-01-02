use super::ResolvedAttachment;
use crate::types::{PromptAttachment, truncate_chars};
use serde_json::{Value, json};

/// Returns compact, base64-free attachment metadata for timeline event logs.
pub fn summarize_attachments_for_event(attachments: &[PromptAttachment]) -> Vec<Value> {
    attachments
        .iter()
        .map(|att| match att {
            PromptAttachment::File {
                path,
                name,
                mime_type,
                content,
                ..
            } => json!({
                "type": "file",
                "path": path,
                "name": name.clone().unwrap_or_else(|| path.clone()),
                "mimeType": mime_type,
                "preview": content.as_deref().map(|c| truncate_chars(c, 160)),
            }),
            PromptAttachment::Diff { path, label, patch } => json!({
                "type": "diff",
                "path": path,
                "label": label.clone().unwrap_or_else(|| {
                    path.as_deref().map(|p| format!("diff: {}", p)).unwrap_or_else(|| "git diff".to_string())
                }),
                "preview": patch.as_deref().map(|p| truncate_chars(p, 160)),
            }),
            PromptAttachment::Image {
                data,
                mime_type,
                name,
                byte_size,
            } => {
                let approx_bytes = byte_size.unwrap_or_else(|| (data.len() * 3) / 4);
                json!({
                    "type": "image",
                    "name": name.clone().unwrap_or_else(|| "image".to_string()),
                    "mimeType": mime_type,
                    "byteSize": approx_bytes,
                })
            }
        })
        .collect()
}

/// Formats validated file and diff attachments into bounded text context blocks for `omp-rpc`.
pub fn format_context_attachments_for_text(
    base_text: &str,
    attachments: &[ResolvedAttachment],
) -> String {
    let mut blocks = Vec::new();
    for att in attachments {
        match att {
            ResolvedAttachment::File {
                path,
                content,
                truncated,
                ..
            } => {
                let trunc_note = if *truncated { " (truncated)" } else { "" };
                blocks.push(format!(
                    "<attached_file path=\"{path}\"{trunc_note}>\n{content}\n</attached_file>"
                ));
            }
            ResolvedAttachment::Diff {
                label,
                patch,
                truncated,
                ..
            } => {
                let trunc_note = if *truncated { " (truncated)" } else { "" };
                let body = if patch.trim().is_empty() {
                    "(no active diff)".to_string()
                } else {
                    patch.clone()
                };
                blocks.push(format!(
                    "<attached_diff label=\"{label}\"{trunc_note}>\n{body}\n</attached_diff>"
                ));
            }
            ResolvedAttachment::Image { .. } => {}
        }
    }
    if blocks.is_empty() {
        base_text.to_string()
    } else if base_text.trim().is_empty() {
        blocks.join("\n\n")
    } else {
        format!("{}\n\n{}", base_text, blocks.join("\n\n"))
    }
}
