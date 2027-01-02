pub const MAX_ATTACHMENTS_PER_PROMPT: usize = 8;
pub const MAX_IMAGE_BYTES: usize = 4 * 1024 * 1024; // 4 MiB decoded per image
pub const MAX_TOTAL_PAYLOAD_BYTES: usize = 12 * 1024 * 1024; // 12 MiB total across attachments
pub const MAX_FILE_CONTEXT_BYTES: usize = 64 * 1024; // 64 KiB per file/diff context block
pub const ALLOWED_IMAGE_MIME_TYPES: &[&str] =
    &["image/png", "image/jpeg", "image/webp", "image/gif"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedAttachment {
    File {
        path: String,
        name: String,
        uri: String,
        mime_type: String,
        content: String,
        truncated: bool,
    },
    Diff {
        path: Option<String>,
        label: String,
        uri: String,
        patch: String,
        truncated: bool,
    },
    Image {
        name: String,
        mime_type: String,
        data: String,
        byte_size: usize,
    },
}

pub fn is_allowed_image_mime(mime: &str) -> bool {
    let normalized = mime.trim().to_ascii_lowercase();
    ALLOWED_IMAGE_MIME_TYPES.contains(&normalized.as_str())
}

mod format;
mod resolve;
mod validate;

pub use format::{format_context_attachments_for_text, summarize_attachments_for_event};
pub use resolve::resolve_attachments;
pub use validate::{rebase_attachments_for_worktree, validate_attachments};

#[cfg(all(test, unix))]
use crate::types::PromptAttachment;

#[cfg(all(test, unix))]
mod tests;
