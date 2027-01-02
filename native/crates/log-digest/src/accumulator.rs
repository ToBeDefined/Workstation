mod finish;
mod ingest;
mod reader;
mod types;

pub(crate) use reader::read_bounded_line;
pub use types::{
    ALGORITHM_VERSION, DigestLimits, ErrorContextWindow, LogDiagnostic, LogDigestResult,
    LogFailure, RootCauseGroup,
};

use crate::patterns::{normalize_log_line_cow, normalize_log_line_for_signature};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::BufRead;

pub(super) const MAX_ROOT_CAUSE_GROUPS: usize = 512;

pub struct LogDigestAccumulator {
    limits: DigestLimits,
    diagnostics: Vec<LogDiagnostic>,
    failures: Vec<LogFailure>,
    extra_markers: Vec<String>,
    tail_ring: VecDeque<String>,
    pre_error_ring: VecDeque<String>,
    head_lines: Vec<String>,
    root_map: HashMap<String, usize>,
    root_causes: Vec<RootCauseGroup>,
    total_lines: u64,
    bytes_read: u64,
    last_line_newline: bool,
    error_count: u64,
    warning_count: u64,
    first_error_context: ErrorContextWindow,
    first_error_captured: bool,
    context_after_needed: usize,
    exception_class: Option<String>,
    top_stack_symbol: Option<String>,
    io_error: Option<String>,
    line_buf: Vec<u8>,
}

pub fn digest_reader<R: BufRead>(reader: R, limits: DigestLimits) -> LogDigestResult {
    let mut acc = LogDigestAccumulator::new(limits);
    acc.feed_reader(reader);
    acc.finalize()
}

fn register_root_cause(
    code: &Option<String>,
    msg: &str,
    file: &str,
    map: &mut HashMap<String, usize>,
    groups: &mut Vec<RootCauseGroup>,
) {
    if groups.len() >= MAX_ROOT_CAUSE_GROUPS {
        return;
    }
    let norm = normalize_log_line_cow(msg);
    let signature = format!("E|{}|{}", code.as_deref().unwrap_or(""), norm);
    if let Some(&idx) = map.get(&signature) {
        groups[idx].count += 1;
    } else {
        map.insert(signature.clone(), groups.len());
        groups.push(RootCauseGroup {
            signature,
            sample_message: msg.chars().take(240).collect(),
            file: if file.is_empty() {
                None
            } else {
                Some(file.to_string())
            },
            code: code.clone(),
            count: 1,
        });
    }
}

pub fn compute_signature_hash(
    diagnostics: &[LogDiagnostic],
    failures: &[LogFailure],
    tail: &[String],
) -> String {
    let mut sig_parts: Vec<String> = Vec::new();
    for d in diagnostics.iter().filter(|d| d.severity == "error").take(8) {
        sig_parts.push(format!(
            "E|{}|{}",
            d.code.as_deref().unwrap_or(""),
            normalize_log_line_for_signature(&d.message)
        ));
    }
    for f in failures.iter().take(8) {
        sig_parts.push(format!(
            "F|{}|{}",
            normalize_log_line_for_signature(f.name.as_deref().unwrap_or("")),
            normalize_log_line_for_signature(&f.message)
        ));
    }
    if sig_parts.is_empty() {
        let start = tail.len().saturating_sub(5);
        for t in &tail[start..] {
            let n = normalize_log_line_for_signature(t);
            if !n.is_empty() {
                sig_parts.push(format!("T|{n}"));
            }
        }
    }
    let mut seen = HashSet::new();
    let mut dedup: Vec<String> = Vec::new();
    for p in sig_parts {
        if seen.insert(p.clone()) {
            dedup.push(p);
        }
    }
    let canonical = dedup.join("\n");
    hex::encode(Sha256::digest(canonical.as_bytes()))
}

pub fn digest_text(text: &str, limits: DigestLimits) -> LogDigestResult {
    let mut acc = LogDigestAccumulator::new(limits);
    acc.feed_str(text);
    acc.finalize()
}
