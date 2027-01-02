use super::ShellInvocation;
use std::collections::HashSet;

pub(super) struct WalkBudget {
    pub(super) subscripts_used: usize,
    pub(super) total_sub_bytes: usize,
}

pub(crate) struct WalkerCtx {
    pub(super) invocations: Vec<ShellInvocation>,
    pub(super) redirect_targets: Vec<String>,
    pub(super) network_urls: Vec<String>,
    pub(super) flags: Vec<String>,
    pub(super) risk_signals: Vec<String>,
    pub(super) risk_set: HashSet<String>,
    pub(super) operators: Vec<String>,
    pub(super) parse_fail_reasons: Vec<String>,
    pub(super) budget_exceeded: bool,
    pub(super) visited_nodes: usize,
}

impl WalkerCtx {
    pub(super) fn new() -> Self {
        Self {
            invocations: Vec::new(),
            redirect_targets: Vec::new(),
            network_urls: Vec::new(),
            flags: Vec::new(),
            risk_signals: Vec::new(),
            risk_set: HashSet::new(),
            operators: Vec::new(),
            parse_fail_reasons: Vec::new(),
            budget_exceeded: false,
            visited_nodes: 0,
        }
    }

    pub(crate) fn add_signal(&mut self, s: impl Into<String>) {
        let s = s.into();
        if self.risk_set.insert(s.clone()) {
            self.risk_signals.push(s);
        }
    }

    pub(super) fn fail_reason(&mut self, r: &str) {
        if !self.parse_fail_reasons.iter().any(|x| x == r) && self.parse_fail_reasons.len() < 64 {
            self.parse_fail_reasons.push(r.to_string());
        }
    }

    pub(super) fn add_invocation(&mut self, inv: ShellInvocation) {
        if self.invocations.len() < 4_096 {
            self.invocations.push(inv);
        }
    }

    pub(super) fn scan_urls_in_text(&mut self, text: &str) {
        if self.network_urls.len() >= 4_096 {
            return;
        }
        let bytes = text.as_bytes();
        for scheme in ["https://", "http://"] {
            let sb = scheme.as_bytes();
            let mut i = 0;
            while i + sb.len() <= bytes.len() {
                if &bytes[i..i + sb.len()] == sb {
                    let mut end = i + sb.len();
                    while end < bytes.len() {
                        let b = bytes[end];
                        if b.is_ascii_whitespace()
                            || matches!(
                                b,
                                b'\''
                                    | b'"'
                                    | b'`'
                                    | b'\\'
                                    | b')'
                                    | b'<'
                                    | b'>'
                                    | b';'
                                    | b'|'
                                    | b'&'
                            )
                        {
                            break;
                        }
                        end += 1;
                    }
                    if let Ok(u) = std::str::from_utf8(&bytes[i..end])
                        && u.len() > scheme.len()
                        && self.network_urls.len() < 4_096
                        && !self.network_urls.iter().any(|x| x == u)
                    {
                        self.network_urls.push(u.to_string());
                    }
                    i = end;
                } else {
                    i += 1;
                }
            }
        }
    }
}
