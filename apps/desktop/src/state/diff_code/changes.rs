use super::*;

impl Store {
    pub fn stage_diff_file(&self, path: &str) {
        if self.diff.diff_mutating.get() || path.trim().is_empty() {
            return;
        }
        let Some(params) = self.diff_target_params(path) else {
            self.set_notice("请先选择任务或设置工程目录", "warn");
            return;
        };
        let p_owned = path.to_string();
        self.diff.diff_mutating.set(true);
        self.rpc_silent::<Value, _>("repo.stage", params, 20, move |st, res| {
            st.diff.diff_mutating.set(false);
            match res {
                Ok(_) => st.set_notice(format!("已暂存: {p_owned}"), "ok"),
                Err(e) => st.set_notice(format!("暂存失败: {e}"), "bad"),
            }
            st.load_diff_for_with_options(&st.nav.selected_id.get(), true);
        });
    }

    pub fn unstage_diff_file(&self, path: &str) {
        if self.diff.diff_mutating.get() || path.trim().is_empty() {
            return;
        }
        let Some(params) = self.diff_target_params(path) else {
            self.set_notice("请先选择任务或设置工程目录", "warn");
            return;
        };
        let p_owned = path.to_string();
        self.diff.diff_mutating.set(true);
        self.rpc_silent::<Value, _>("repo.unstage", params, 20, move |st, res| {
            st.diff.diff_mutating.set(false);
            match res {
                Ok(_) => st.set_notice(format!("已取消暂存: {p_owned}"), "info"),
                Err(e) => st.set_notice(format!("取消暂存失败: {e}"), "bad"),
            }
            st.load_diff_for_with_options(&st.nav.selected_id.get(), true);
        });
    }

    pub fn request_discard_diff_file(&self, path: &str, untracked: bool) {
        if self.diff.diff_mutating.get() || path.trim().is_empty() {
            return;
        }
        self.diff.diff_discard_target.set(path.to_string());
        self.diff.diff_discard_untracked.set(untracked);
        self.diff.diff_discard_hunk_header.set(String::new());
        self.diff.diff_discard_hunk_patch.set(String::new());
    }

    pub fn stage_diff_hunk(&self, path: &str, patch: &str) {
        if self.diff.diff_mutating.get() || path.trim().is_empty() || patch.trim().is_empty() {
            return;
        }
        let Some(mut params) = self.diff_target_params(path) else {
            self.set_notice("请先选择任务或设置工程目录", "warn");
            return;
        };
        params["patch"] = json!(patch);
        let p_owned = path.to_string();
        self.diff.diff_mutating.set(true);
        self.rpc_silent::<Value, _>("repo.stageHunk", params, 20, move |st, res| {
            st.diff.diff_mutating.set(false);
            match res {
                Ok(_) => st.set_notice(format!("已暂存代码块: {p_owned}"), "ok"),
                Err(e) => st.set_notice(format!("暂存代码块失败: {e}"), "bad"),
            }
            st.load_diff();
        });
    }

    pub fn unstage_diff_hunk(&self, path: &str, patch: &str) {
        if self.diff.diff_mutating.get() || path.trim().is_empty() || patch.trim().is_empty() {
            return;
        }
        let Some(mut params) = self.diff_target_params(path) else {
            self.set_notice("请先选择任务或设置工程目录", "warn");
            return;
        };
        params["patch"] = json!(patch);
        let p_owned = path.to_string();
        self.diff.diff_mutating.set(true);
        self.rpc_silent::<Value, _>("repo.unstageHunk", params, 20, move |st, res| {
            st.diff.diff_mutating.set(false);
            match res {
                Ok(_) => st.set_notice(format!("已取消暂存代码块: {p_owned}"), "info"),
                Err(e) => st.set_notice(format!("取消暂存代码块失败: {e}"), "bad"),
            }
            st.load_diff();
        });
    }

    pub fn request_discard_diff_hunk(&self, path: &str, hunk_header: &str, patch: &str) {
        if self.diff.diff_mutating.get() || path.trim().is_empty() || patch.trim().is_empty() {
            return;
        }
        self.diff.diff_discard_target.set(path.to_string());
        self.diff.diff_discard_untracked.set(false);
        self.diff
            .diff_discard_hunk_header
            .set(hunk_header.to_string());
        self.diff.diff_discard_hunk_patch.set(patch.to_string());
    }

    pub fn cancel_discard_diff_file(&self) {
        self.diff.diff_discard_target.set(String::new());
        self.diff.diff_discard_untracked.set(false);
        self.diff.diff_discard_hunk_header.set(String::new());
        self.diff.diff_discard_hunk_patch.set(String::new());
    }

    pub fn confirm_discard_diff_file(&self) {
        if self.diff.diff_mutating.get() {
            return;
        }
        let path = self.diff.diff_discard_target.get();
        if path.trim().is_empty() {
            return;
        }
        let hunk_patch = self.diff.diff_discard_hunk_patch.get();
        self.diff.diff_discard_target.set(String::new());
        self.diff.diff_discard_untracked.set(false);
        self.diff.diff_discard_hunk_header.set(String::new());
        self.diff.diff_discard_hunk_patch.set(String::new());
        let Some(mut params) = self.diff_target_params(&path) else {
            self.set_notice("请先选择任务或设置工程目录", "warn");
            return;
        };
        let p_owned = path.clone();
        self.diff.diff_mutating.set(true);
        if !hunk_patch.trim().is_empty() {
            params["patch"] = json!(hunk_patch);
            self.rpc_silent::<Value, _>("repo.discardHunk", params, 20, move |st, res| {
                st.diff.diff_mutating.set(false);
                match res {
                    Ok(_) => st.set_notice(format!("已丢弃代码块改动: {p_owned}"), "ok"),
                    Err(e) => {
                        let tone = if e.reason_code == "protected_path" || e.code == "POLICY_DENIED"
                        {
                            "warn"
                        } else {
                            "bad"
                        };
                        st.set_notice(format!("丢弃代码块失败: {e}"), tone);
                    }
                }
                st.infra.diff.loaded_paths.lock().unwrap().clear();
                st.infra.diff.patch_loaded.store(false, Ordering::SeqCst);
                st.load_diff();
            });
        } else {
            self.rpc_silent::<Value, _>("repo.discard", params, 20, move |st, res| {
                st.diff.diff_mutating.set(false);
                match res {
                    Ok(_) => st.set_notice(format!("已丢弃改动: {p_owned}"), "ok"),
                    Err(e) => st.set_notice(format!("丢弃失败: {e}"), "bad"),
                }
                st.infra.diff.loaded_paths.lock().unwrap().clear();
                st.infra.diff.patch_loaded.store(false, Ordering::SeqCst);
                st.load_diff();
            });
        }
    }
}
