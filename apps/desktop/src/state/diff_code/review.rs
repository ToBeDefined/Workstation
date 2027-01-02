use super::*;

impl Store {
    pub fn toggle_diff_review(&self) {
        let next = !self.diff.diff_review_open.get();
        self.diff.diff_review_open.set(next);
        self.diff.diff_review_confirm_clear.set(false);
    }

    pub fn set_diff_review_confirm_clear(&self, confirm: bool) {
        self.diff.diff_review_confirm_clear.set(confirm);
    }

    pub fn request_clear_diff_review_comments(&self) {
        if !self.diff.diff_review_queue.get().is_empty() {
            self.diff.diff_review_confirm_clear.set(true);
        }
    }

    pub fn cancel_clear_diff_review_comments(&self) {
        self.diff.diff_review_confirm_clear.set(false);
    }

    pub fn close_diff_review(&self) {
        self.diff.diff_review_open.set(false);
        self.diff.diff_review_confirm_clear.set(false);
    }

    pub fn add_diff_review_comment(&self, path: &str) {
        self.diff.diff_review_confirm_clear.set(false);
        let mut q = self.diff.diff_review_queue.get();
        let body = self.diff.diff_review_input.get();
        let line_range = self.diff.diff_review_line_range.get();
        if let Err(msg) = add_review_comment(&mut q, path, &body, &line_range, now_ms()) {
            self.set_notice(msg, "warn");
            return;
        }
        self.diff.diff_review_queue.set(q);
        self.diff.diff_review_input.set(String::new());
        self.diff.diff_review_line_range.set(String::new());
    }

    pub fn remove_diff_review_comment(&self, id: &str) {
        let mut q = self.diff.diff_review_queue.get();
        remove_review_comment(&mut q, id);
        self.diff.diff_review_queue.set(q);
    }

    pub fn clear_diff_review_comments(&self) {
        let mut q = self.diff.diff_review_queue.get();
        clear_review_comments(&mut q);
        self.diff.diff_review_queue.set(q);
        self.diff.diff_review_confirm_clear.set(false);
    }

    pub fn submit_diff_review_comments(&self, active_path: &str) {
        self.diff.diff_review_confirm_clear.set(false);
        if self.diff.diff_review_sending.get() {
            return;
        }
        let tid = self.nav.selected_id.get();
        let queue = self.diff.diff_review_queue.get();
        let draft_body = self.diff.diff_review_input.get();
        let draft_lines = self.diff.diff_review_line_range.get();
        let prepared = match prepare_review_submission(
            &tid,
            &queue,
            &draft_body,
            &draft_lines,
            active_path,
            now_ms(),
        ) {
            Ok(p) => p,
            Err(msg) => {
                self.set_notice(msg, "warn");
                return;
            }
        };
        let prompt_text = prepared.prompt_text;
        let note_count = prepared.note_count;
        let used_draft = prepared.used_draft;
        self.diff.diff_review_sending.set(true);
        self.rpc_silent::<Value, _>(
            "prompt.submit",
            json!({ "taskId": tid, "text": prompt_text, "mode": "auto" }),
            20,
            move |st, res| {
                st.diff.diff_review_sending.set(false);
                match res {
                    Ok(v) => {
                        let status = v.get("status").and_then(Value::as_str).unwrap_or("ok");
                        st.diff.diff_review_queue.set(Vec::new());
                        if used_draft {
                            st.diff.diff_review_input.set(String::new());
                            st.diff.diff_review_line_range.set(String::new());
                        }
                        st.set_notice(
                            format!("已发送 {note_count} 条 Diff 评审意见到任务（{status}）"),
                            "ok",
                        );
                        st.refresh_ledger();
                        st.load_timeline();
                    }
                    Err(e) => st.set_notice(format!("发送评审失败: {e}"), "bad"),
                }
            },
        );
    }
}
