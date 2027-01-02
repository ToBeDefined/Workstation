use super::reader::{push_ring_reuse, read_bounded_line};
use super::{
    DigestLimits, ErrorContextWindow, LogDiagnostic, LogDigestAccumulator, LogFailure,
    register_root_cause,
};
use crate::patterns::{
    extract_code, extract_top_stack_symbol, is_interesting, re_exception_class, re_f1, re_f2,
    re_m1, re_mkotlin, re_mplain,
};
use std::collections::{HashMap, VecDeque};
use std::io::{self, BufRead};

impl LogDigestAccumulator {
    pub fn new(limits: DigestLimits) -> Self {
        let context_after_needed = limits.context_lines;
        let tail_cap = limits.tail_lines.max(1);
        let pre_cap = limits.context_lines.max(1);
        Self {
            limits,
            diagnostics: Vec::new(),
            failures: Vec::new(),
            extra_markers: Vec::new(),
            tail_ring: VecDeque::with_capacity(tail_cap),
            pre_error_ring: VecDeque::with_capacity(pre_cap),
            head_lines: Vec::with_capacity(context_after_needed),
            root_map: HashMap::new(),
            root_causes: Vec::new(),
            total_lines: 0,
            bytes_read: 0,
            last_line_newline: false,
            error_count: 0,
            warning_count: 0,
            first_error_context: ErrorContextWindow::default(),
            first_error_captured: false,
            context_after_needed,
            exception_class: None,
            top_stack_symbol: None,
            io_error: None,
            line_buf: Vec::with_capacity(4096),
        }
    }

    pub fn feed_str(&mut self, text: &str) {
        let cursor = io::Cursor::new(text.as_bytes());
        self.feed_reader(cursor);
    }

    pub fn feed_reader<R: BufRead>(&mut self, mut reader: R) {
        loop {
            let (has_data, nl, consumed) = match read_bounded_line(
                &mut reader,
                &mut self.line_buf,
                self.limits.max_line_bytes,
            ) {
                Ok(r) => r,
                Err(e) => {
                    self.io_error = Some(e.to_string());
                    break;
                }
            };
            if !has_data {
                break;
            }
            self.bytes_read += consumed;
            self.total_lines += 1;
            self.last_line_newline = nl;

            let raw_line = String::from_utf8_lossy(&self.line_buf);
            let line = raw_line.trim_end_matches('\r');
            let trimmed = line.trim();

            if self.head_lines.len() < self.limits.context_lines {
                self.head_lines.push(line.to_string());
            }

            if self.context_after_needed > 0 && self.first_error_captured {
                if self.first_error_context.after.len() < self.limits.context_lines {
                    self.first_error_context.after.push(line.to_string());
                }
                self.context_after_needed -= 1;
            }

            if !trimmed.is_empty() {
                push_ring_reuse(&mut self.tail_ring, self.limits.tail_lines, line);
            }

            let mut was_first_error_line = false;

            if !trimmed.is_empty() && is_interesting(line) {
                let mut skip_failure_block = false;

                // 1) Swift/Clang file:line:col diagnostic (TS m1).
                if let Some(c) = re_m1().captures(line) {
                    skip_failure_block = true;
                    let file = c.get(1).map(|m| m.as_str()).unwrap_or("");
                    let ln = c
                        .get(2)
                        .and_then(|m| m.as_str().parse::<u64>().ok())
                        .unwrap_or(1);
                    let sev_raw = c
                        .get(4)
                        .map(|m| m.as_str().to_lowercase())
                        .unwrap_or_default();
                    let msg = c
                        .get(5)
                        .map(|m| m.as_str().trim())
                        .unwrap_or("")
                        .to_string();
                    let sev = if sev_raw == "error" {
                        "error"
                    } else if sev_raw == "warning" {
                        "warning"
                    } else {
                        "info"
                    };
                    let code = extract_code(&msg);
                    if sev == "error" {
                        self.error_count += 1;
                        register_root_cause(
                            &code,
                            &msg,
                            file,
                            &mut self.root_map,
                            &mut self.root_causes,
                        );
                        if !self.first_error_captured {
                            was_first_error_line = true;
                            self.first_error_captured = true;
                            self.first_error_context.before =
                                self.pre_error_ring.iter().cloned().collect();
                            self.first_error_context.line = line.to_string();
                        }
                    } else if sev == "warning" {
                        self.warning_count += 1;
                    }
                    if self.diagnostics.len() < self.limits.max_diagnostics {
                        self.diagnostics.push(LogDiagnostic {
                            severity: sev.to_string(),
                            file: Some(file.to_string()),
                            line: Some(ln),
                            message: msg,
                            code,
                        });
                    }
                }

                // 2) Kotlin `e: file://...` (TS mKotlin, continues to next line on match).
                if !skip_failure_block && let Some(c) = re_mkotlin().captures(line) {
                    skip_failure_block = true;
                    let sev = if c
                        .get(1)
                        .map(|m| m.as_str().eq_ignore_ascii_case("e"))
                        .unwrap_or(false)
                    {
                        "error"
                    } else {
                        "warning"
                    };
                    let file = c.get(2).map(|m| m.as_str()).unwrap_or("");
                    let ln = c
                        .get(3)
                        .and_then(|m| m.as_str().parse::<u64>().ok())
                        .unwrap_or(1);
                    let msg = c
                        .get(5)
                        .map(|m| m.as_str().trim())
                        .unwrap_or("")
                        .to_string();
                    let code = extract_code(&msg);
                    if sev == "error" {
                        self.error_count += 1;
                        register_root_cause(
                            &code,
                            &msg,
                            file,
                            &mut self.root_map,
                            &mut self.root_causes,
                        );
                        if !self.first_error_captured {
                            was_first_error_line = true;
                            self.first_error_captured = true;
                            self.first_error_context.before =
                                self.pre_error_ring.iter().cloned().collect();
                            self.first_error_context.line = line.to_string();
                        }
                    } else {
                        self.warning_count += 1;
                    }
                    if self.diagnostics.len() < self.limits.max_diagnostics {
                        self.diagnostics.push(LogDiagnostic {
                            severity: sev.to_string(),
                            file: Some(file.to_string()),
                            line: Some(ln),
                            message: msg,
                            code,
                        });
                    }
                }

                // 3) Plain error (no continue in TS) + failure extraction (skipped only when TS continued).
                if !skip_failure_block {
                    if let Some(c) = re_mplain().captures(line) {
                        let msg = c
                            .get(2)
                            .map(|m| m.as_str().trim())
                            .unwrap_or("")
                            .to_string();
                        let code = extract_code(&msg);
                        self.error_count += 1;
                        register_root_cause(
                            &code,
                            &msg,
                            "",
                            &mut self.root_map,
                            &mut self.root_causes,
                        );
                        if !self.first_error_captured {
                            was_first_error_line = true;
                            self.first_error_captured = true;
                            self.first_error_context.before =
                                self.pre_error_ring.iter().cloned().collect();
                            self.first_error_context.line = line.to_string();
                        }
                        if self.diagnostics.len() < self.limits.max_diagnostics {
                            self.diagnostics.push(LogDiagnostic {
                                severity: "error".to_string(),
                                file: None,
                                line: None,
                                message: msg,
                                code,
                            });
                        }
                    }

                    if self.failures.len() < self.limits.max_failures {
                        if let Some(c) = re_f1().captures(line) {
                            let name = c
                                .get(1)
                                .map(|m| m.as_str().trim())
                                .unwrap_or("")
                                .to_string();
                            let msg = c
                                .get(2)
                                .map(|m| m.as_str().trim())
                                .unwrap_or("")
                                .to_string();
                            self.failures.push(LogFailure {
                                name: Some(name),
                                message: msg,
                                file: None,
                            });
                        } else if let Some(c) = re_f2().captures(line) {
                            let msg = c
                                .get(1)
                                .map(|m| m.as_str().trim())
                                .unwrap_or("")
                                .to_string();
                            self.failures.push(LogFailure {
                                name: None,
                                message: msg,
                                file: None,
                            });
                        }
                    }
                }

                if self.extra_markers.len() < 64
                    && (line.contains("FAILURE:")
                        || line.contains("What went wrong")
                        || line.contains("FATAL EXCEPTION")
                        || line.contains("Fatal exception"))
                {
                    self.extra_markers.push(line.chars().take(300).collect());
                }

                if self.exception_class.is_none()
                    && (line.contains("Exception")
                        || line.contains("Fatal exception")
                        || line.contains("FATAL EXCEPTION"))
                    && let Some(m) = re_exception_class().find(line)
                {
                    self.exception_class = Some(m.as_str().to_string());
                }
                if self.top_stack_symbol.is_none() {
                    self.top_stack_symbol = extract_top_stack_symbol(line);
                }
            }

            if !was_first_error_line && !self.first_error_captured {
                push_ring_reuse(&mut self.pre_error_ring, self.limits.context_lines, line);
            }
        }
    }
}
