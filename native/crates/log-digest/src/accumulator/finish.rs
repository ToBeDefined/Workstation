use super::reader::push_ring_reuse;
use super::{
    ALGORITHM_VERSION, ErrorContextWindow, LogDigestAccumulator, LogDigestResult,
    MAX_ROOT_CAUSE_GROUPS, compute_signature_hash,
};
use crate::patterns::relative_tail;

impl LogDigestAccumulator {
    pub fn merge(&mut self, other: Self) {
        if other.bytes_read > 0 {
            self.bytes_read += other.bytes_read;
            self.total_lines += other.total_lines;
            self.last_line_newline = other.last_line_newline;
        }
        self.error_count += other.error_count;
        self.warning_count += other.warning_count;

        let diag_room = self
            .limits
            .max_diagnostics
            .saturating_sub(self.diagnostics.len());
        if diag_room > 0 {
            self.diagnostics
                .extend(other.diagnostics.into_iter().take(diag_room));
        }

        let fail_room = self.limits.max_failures.saturating_sub(self.failures.len());
        if fail_room > 0 {
            self.failures
                .extend(other.failures.into_iter().take(fail_room));
        }

        let marker_room = 64usize.saturating_sub(self.extra_markers.len());
        if marker_room > 0 {
            self.extra_markers
                .extend(other.extra_markers.into_iter().take(marker_room));
        }

        for group in other.root_causes {
            if let Some(&idx) = self.root_map.get(&group.signature) {
                self.root_causes[idx].count += group.count;
            } else if self.root_causes.len() < MAX_ROOT_CAUSE_GROUPS {
                self.root_map
                    .insert(group.signature.clone(), self.root_causes.len());
                self.root_causes.push(group);
            }
        }

        for line in other.tail_ring {
            push_ring_reuse(&mut self.tail_ring, self.limits.tail_lines, &line);
        }

        if self.head_lines.len() < self.limits.context_lines {
            let head_room = self.limits.context_lines - self.head_lines.len();
            self.head_lines
                .extend(other.head_lines.iter().take(head_room).cloned());
        }

        if !self.first_error_captured {
            if other.first_error_captured {
                self.first_error_captured = true;
                let mut before = other.first_error_context.before;
                if before.len() < self.limits.context_lines && !self.pre_error_ring.is_empty() {
                    let needed = self.limits.context_lines - before.len();
                    let skip = self.pre_error_ring.len().saturating_sub(needed);
                    let mut combined_before: Vec<String> =
                        self.pre_error_ring.iter().skip(skip).cloned().collect();
                    combined_before.extend(before);
                    before = combined_before;
                }
                self.first_error_context = ErrorContextWindow {
                    before,
                    line: other.first_error_context.line,
                    after: other.first_error_context.after,
                };
                self.context_after_needed = other.context_after_needed;
            } else {
                for line in other.pre_error_ring {
                    push_ring_reuse(&mut self.pre_error_ring, self.limits.context_lines, &line);
                }
            }
        } else if self.context_after_needed > 0 {
            for line in other.head_lines {
                if self.context_after_needed == 0 {
                    break;
                }
                if self.first_error_context.after.len() < self.limits.context_lines {
                    self.first_error_context.after.push(line);
                }
                self.context_after_needed -= 1;
            }
        }

        if self.exception_class.is_none() {
            self.exception_class = other.exception_class;
        }
        if self.top_stack_symbol.is_none() {
            self.top_stack_symbol = other.top_stack_symbol;
        }
        if self.io_error.is_none() {
            self.io_error = other.io_error;
        }
    }

    fn effective_total_lines(&self) -> u64 {
        if self.bytes_read == 0 {
            1
        } else if self.last_line_newline {
            self.total_lines + 1
        } else {
            self.total_lines
        }
    }

    pub fn summary(&self) -> String {
        let total_lines = self.effective_total_lines();
        let first_error = self.diagnostics.iter().find(|d| d.severity == "error");
        format!(
            "{} errors, {} warnings, {} failures across {total_lines} lines{}{}",
            self.error_count,
            self.warning_count,
            self.failures.len(),
            first_error
                .map(|d| format!(
                    "; first: {}",
                    d.message.chars().take(200).collect::<String>()
                ))
                .unwrap_or_default(),
            self.failures
                .first()
                .map(|f| format!(
                    "; failure: {}{}",
                    f.name
                        .as_ref()
                        .map(|n| format!("{n} - "))
                        .unwrap_or_default(),
                    f.message.chars().take(160).collect::<String>()
                ))
                .unwrap_or_default(),
        )
    }

    pub fn finalize(self) -> LogDigestResult {
        let total_lines = self.effective_total_lines();
        let summary = self.summary();
        let tail: Vec<String> = self.tail_ring.into_iter().collect();
        let sig_hash = compute_signature_hash(&self.diagnostics, &self.failures, &tail);

        let first_error = self.diagnostics.iter().find(|d| d.severity == "error");
        let first_error_code = first_error
            .and_then(|d| d.code.clone())
            .or_else(|| self.root_causes.first().and_then(|r| r.code.clone()));
        let first_error_file_relative = first_error
            .and_then(|d| d.file.as_ref())
            .map(|f| relative_tail(f, 3));

        LogDigestResult {
            diagnostics: self.diagnostics,
            failures: self.failures,
            tail,
            total_lines,
            summary,
            signature_hash: sig_hash,
            algorithm_version: ALGORITHM_VERSION.to_string(),
            error_count: self.error_count,
            warning_count: self.warning_count,
            root_causes: self.root_causes,
            first_error_context: self.first_error_context,
            exception_class: self.exception_class,
            first_error_code,
            first_error_file_relative,
            top_stack_symbol: self.top_stack_symbol,
            bytes_read: self.bytes_read,
            io_error: self.io_error,
            extra_markers: self.extra_markers,
        }
    }
}
