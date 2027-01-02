use serde_json::{Value, json};
use tokio::sync::mpsc;

pub(super) fn parse_acp_prompt_blocks(
    blocks: Option<&Vec<Value>>,
) -> (String, Vec<crate::types::PromptAttachment>) {
    let Some(arr) = blocks else {
        return (String::new(), Vec::new());
    };
    let mut text_parts: Vec<String> = Vec::new();
    let mut attachments: Vec<crate::types::PromptAttachment> = Vec::new();
    for b in arr {
        let btype = b.get("type").and_then(Value::as_str).unwrap_or("");
        match btype {
            "image" => {
                let data = b
                    .get("data")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let mime_type = b
                    .get("mimeType")
                    .or_else(|| b.get("mime_type"))
                    .and_then(Value::as_str)
                    .unwrap_or("image/png")
                    .to_string();
                let name = b.get("name").and_then(Value::as_str).map(str::to_string);
                if !data.is_empty() {
                    attachments.push(crate::types::PromptAttachment::Image {
                        data,
                        mime_type,
                        name,
                        byte_size: None,
                    });
                }
            }
            "resource" => {
                let res = b.get("resource").unwrap_or(b);
                let uri = res.get("uri").and_then(Value::as_str).map(str::to_string);
                let mime_type = res
                    .get("mimeType")
                    .or_else(|| res.get("mime_type"))
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let content = res.get("text").and_then(Value::as_str).map(str::to_string);
                let name = res
                    .get("name")
                    .or_else(|| b.get("name"))
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let path = uri
                    .as_deref()
                    .and_then(|u| u.strip_prefix("file://"))
                    .or(uri.as_deref())
                    .or(name.as_deref())
                    .unwrap_or("embedded-resource")
                    .to_string();
                attachments.push(crate::types::PromptAttachment::File {
                    path,
                    name,
                    uri,
                    mime_type,
                    content,
                });
            }
            "resource_link" => {
                let uri = b.get("uri").and_then(Value::as_str).map(str::to_string);
                let name = b.get("name").and_then(Value::as_str).map(str::to_string);
                let mime_type = b
                    .get("mimeType")
                    .or_else(|| b.get("mime_type"))
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let path = uri
                    .as_deref()
                    .and_then(|u| u.strip_prefix("file://"))
                    .or(name.as_deref())
                    .unwrap_or("")
                    .to_string();
                if !path.is_empty() || uri.is_some() {
                    attachments.push(crate::types::PromptAttachment::File {
                        path,
                        name,
                        uri,
                        mime_type,
                        content: None,
                    });
                }
            }
            _ => {
                if let Some(txt) = b.get("text").and_then(Value::as_str) {
                    text_parts.push(txt.to_string());
                }
            }
        }
    }
    (text_parts.join("\n"), attachments)
}

pub(super) fn send_json(out: &mpsc::UnboundedSender<String>, v: Value) {
    let _ = out.send(serde_json::to_string(&v).unwrap_or_default());
}

pub(super) fn send_rpc_err(out: &mpsc::UnboundedSender<String>, id: Value, code: i64, msg: &str) {
    send_json(
        out,
        json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": msg } }),
    );
}

pub(super) fn send_update(out: &mpsc::UnboundedSender<String>, sid: &str, kind: &str, text: &str) {
    send_json(
        out,
        json!({ "jsonrpc": "2.0", "method": "session/update", "params": {
        "sessionId": sid, "update": { "sessionUpdate": kind, "content": { "type": "text", "text": text } }
    } }),
    );
}
