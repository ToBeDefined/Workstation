use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

const FTS_MAX_BODY_CHARS: usize = 2048;
const FTS_MAX_QUERY_TOKENS: usize = 8;

pub(super) fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    s.chars().take(max_chars).collect()
}

fn looks_like_base64_blob(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    if lower.contains("data:image/")
        || lower.contains("data:application/")
        || lower.contains(";base64,")
    {
        return true;
    }
    let mut run = 0usize;
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '+' | '/' | '=' | '_' | '-') {
            run += 1;
            if run >= 128 {
                return true;
            }
        } else {
            run = 0;
        }
    }
    false
}

fn looks_like_secret_token(word: &str) -> bool {
    let trimmed = word.trim_matches(|c: char| {
        matches!(
            c,
            '"' | '\'' | ',' | ';' | ')' | '(' | '[' | ']' | '{' | '}'
        )
    });
    if trimmed.len() < 8 {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("sk-")
        || lower.starts_with("ghp_")
        || lower.starts_with("gho_")
        || lower.starts_with("ghu_")
        || lower.starts_with("glpat-")
        || lower.starts_with("xoxb-")
        || lower.starts_with("xoxp-")
        || lower.starts_with("akia")
        || lower.starts_with("eyj") && trimmed.matches('.').count() == 2 && trimmed.len() >= 32
    {
        return true;
    }
    if let Some((k, v)) = trimmed.split_once('=') {
        let kl = k.to_ascii_lowercase();
        if !v.is_empty()
            && (kl.contains("token")
                || kl.contains("secret")
                || kl.contains("password")
                || kl.contains("passwd")
                || kl.contains("api_key")
                || kl.contains("apikey")
                || kl.contains("authorization"))
        {
            return true;
        }
    }
    false
}

fn sanitize_excerpt_text(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || looks_like_base64_blob(trimmed) {
        return None;
    }
    if trimmed.contains("-----BEGIN ") && trimmed.contains("PRIVATE KEY-----") {
        return None;
    }
    let mut out = Vec::new();
    let mut redact_next = false;
    for token in trimmed.split_whitespace() {
        if redact_next {
            redact_next = false;
            out.push("[redacted]");
            continue;
        }
        let lower = token.to_ascii_lowercase();
        if lower == "bearer" || lower == "authorization:" {
            out.push(token);
            redact_next = true;
            continue;
        }
        if looks_like_secret_token(token) {
            out.push("[redacted]");
        } else {
            out.push(token);
        }
    }
    let joined = out.join(" ");
    let clean = joined.trim();
    if clean.is_empty() {
        None
    } else {
        Some(truncate_chars(clean, FTS_MAX_BODY_CHARS))
    }
}

fn is_secret_payload(payload: &Value) -> bool {
    if payload
        .get("isSecret")
        .or_else(|| payload.get("secret"))
        .and_then(Value::as_bool)
        == Some(true)
    {
        return true;
    }
    if let Some(gate) = payload.get("gate")
        && gate
            .get("isSecret")
            .or_else(|| gate.get("secret"))
            .and_then(Value::as_bool)
            == Some(true)
    {
        return true;
    }
    false
}

/// Extracts a sanitized, whitelisted, bounded plain-text summary from an event payload
/// suitable for indexing in `events_fts`. Never indexes secret payloads, raw tokens,
/// binary blobs, or base64 screenshots.
pub fn extract_searchable_event_text(kind: &str, payload: &Value) -> Option<String> {
    if matches!(kind, "text_delta" | "thought_delta") || is_secret_payload(payload) {
        return None;
    }
    let obj = payload.as_object()?;
    const WHITELIST: &[&str] = &[
        "title",
        "objective",
        "goal",
        "text",
        "message",
        "prompt",
        "summary",
        "error",
        "reason",
        "tool",
        "toolName",
        "name",
        "command",
        "statement",
        "rationale",
    ];
    let mut parts: Vec<String> = Vec::new();
    for key in WHITELIST {
        if let Some(val) = obj.get(*key).and_then(Value::as_str)
            && let Some(clean) = sanitize_excerpt_text(val)
            && !parts.iter().any(|p| p == &clean)
        {
            parts.push(clean);
        }
    }
    if let Some(gate_obj) = obj.get("gate").and_then(Value::as_object) {
        for key in ["title", "summary", "reason"] {
            if let Some(val) = gate_obj.get(key).and_then(Value::as_str)
                && let Some(clean) = sanitize_excerpt_text(val)
                && !parts.iter().any(|p| p == &clean)
            {
                parts.push(clean);
            }
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(truncate_chars(&parts.join(" · "), FTS_MAX_BODY_CHARS))
}

/// Indexes a single event row into `events_fts` using `rowid = seq`.
pub fn index_event_fts_tx(
    conn: &Connection,
    seq: i64,
    task_id: Option<&str>,
    kind: &str,
    payload: &Value,
) -> rusqlite::Result<()> {
    let Some(body) = extract_searchable_event_text(kind, payload) else {
        return Ok(());
    };
    conn.execute(
        "INSERT OR REPLACE INTO events_fts(rowid, task_id, kind, body) VALUES (?1, ?2, ?3, ?4)",
        params![seq, task_id.unwrap_or(""), kind, body],
    )?;
    Ok(())
}

/// Idempotently backfills `events_fts` for any existing `events` rows not yet indexed.
pub fn backfill_events_fts_conn(conn: &Connection) -> rusqlite::Result<usize> {
    let already_done: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'events_fts_backfilled_v1'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    if already_done.as_deref() == Some("1") {
        return Ok(0);
    }

    let rows: Vec<(i64, Option<String>, String, String)> = {
        let mut stmt = conn.prepare(
            "SELECT seq, task_id, kind, payload_json FROM events \
             WHERE seq NOT IN (SELECT rowid FROM events_fts) \
             ORDER BY seq ASC",
        )?;
        let mapped = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        mapped.collect::<Result<Vec<_>, _>>()?
    };

    let mut indexed = 0usize;
    for (seq, task_id, kind, payload_json) in rows {
        let payload: Value = serde_json::from_str(&payload_json).unwrap_or(Value::Null);
        if let Some(body) = extract_searchable_event_text(&kind, &payload) {
            conn.execute(
                "INSERT OR IGNORE INTO events_fts(rowid, task_id, kind, body) VALUES (?1, ?2, ?3, ?4)",
                params![seq, task_id.as_deref().unwrap_or(""), kind, body],
            )?;
            indexed += 1;
        }
    }

    conn.execute(
        "INSERT OR REPLACE INTO meta(key, value) VALUES ('events_fts_backfilled_v1', '1')",
        [],
    )?;
    Ok(indexed)
}

/// Sanitizes arbitrary user input into a safe SQLite FTS5 MATCH expression.
/// Punctuation, unbalanced quotes, and bare FTS5 operators never produce SQL syntax errors.
pub fn sanitize_fts5_query(raw: &str) -> Option<String> {
    let mut terms = Vec::new();
    for raw_tok in raw.split_whitespace() {
        let cleaned: String = raw_tok
            .chars()
            .filter(|c| *c != '\0' && *c != '"')
            .collect();
        let trimmed = cleaned.trim_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '/');
        if trimmed.is_empty() || !trimmed.chars().any(char::is_alphanumeric) {
            continue;
        }
        let escaped = trimmed.replace('"', "\"\"");
        terms.push(format!("\"{escaped}\"*"));
        if terms.len() >= FTS_MAX_QUERY_TOKENS {
            break;
        }
    }
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" "))
    }
}
