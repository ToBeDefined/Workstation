use super::*;

impl Store {
    pub fn ensure_code_loaded(&self) {
        if self.code.code_root.get().is_empty() {
            self.open_code_root("");
        } else {
            self.load_code_tree(&self.code.code_subdir.get());
        }
    }

    pub fn open_code_root(&self, path: &str) {
        let mut p = path.trim().to_string();
        if p.is_empty() {
            let l = self.mission.ledger.get();
            p = if !l.task.effective_cwd.is_empty() {
                l.task.effective_cwd.clone()
            } else {
                l.task.cwd.clone()
            };
            if p.is_empty() {
                p = self.launch.launch_cwd.get();
            }
        }
        if p.is_empty() {
            self.set_notice("请输入要浏览的工程目录路径（或先选择一个任务）", "warn");
            return;
        }
        self.code.code_root.set(p.clone());
        self.code.code_root_input.set(p);
        self.code.code_subdir.set(String::new());
        self.code.code_sel_path.set(String::new());
        self.code.code_file_content.set(String::new());
        self.load_code_tree("");
    }

    pub fn load_code_tree(&self, subdir: &str) {
        let root = self.code.code_root.get();
        if root.is_empty() {
            return;
        }
        self.code.code_loading.set(true);
        let sub = subdir.to_string();
        self.rpc_silent::<RepoTree, _>(
            "repo.tree",
            json!({"cwd": root, "subdir": sub, "limit": 500}),
            20,
            |st, res| {
                st.code.code_loading.set(false);
                match res {
                    Ok(t) => {
                        st.code.code_err.set(String::new());
                        st.code.code_subdir.set(t.subdir.clone());
                        st.code.code_entries.set(t.entries);
                    }
                    Err(e) => {
                        st.code.code_err.set(e.to_string());
                    }
                }
            },
        );
    }

    pub fn enter_code_entry(&self, e: &RepoEntry) {
        if e.is_dir {
            self.load_code_tree(&e.path);
        } else {
            self.select_code_file(&e.path);
        }
    }

    pub fn select_code_file(&self, rel_path: &str) {
        let root = self.code.code_root.get();
        self.code.code_sel_path.set(rel_path.to_string());
        self.code.code_loading.set(true);
        let rel_check = rel_path.to_string();
        self.rpc_silent::<RepoFile, _>(
            "repo.file",
            json!({"cwd": root, "path": rel_path}),
            25,
            move |st, res| {
                st.code.code_loading.set(false);
                if st.code.code_sel_path.get() != rel_check {
                    return;
                }
                match res {
                    Ok(f) => {
                        let trunc = if f.truncated { "（已截断）" } else { "" };
                        st.code.code_file_info.set(format!(
                            "{} 行 · {} bytes {}",
                            f.lines, f.total_bytes, trunc
                        ));
                        st.code.code_file_content.set(f.content);
                        st.code.code_err.set(String::new());
                    }
                    Err(e) => st.set_notice(format!("读取文件失败: {e}"), "bad"),
                }
            },
        );
    }

    fn detect_editors(&self) -> Vec<crate::editor::DetectedEditor> {
        self.infra
            .detected_editors_override
            .clone()
            .unwrap_or_else(crate::editor::detect_installed_editors)
    }

    pub fn refresh_detected_editors(&self) {
        self.diff.detected_editors.set(self.detect_editors());
    }

    pub fn toggle_workspace_path_menu(&self) {
        let next = !self.diff.workspace_path_menu_open.get();
        if next {
            self.refresh_detected_editors();
            self.diff.code_path_menu_open.set(false);
        }
        self.diff.workspace_path_menu_open.set(next);
    }

    pub fn close_workspace_path_menu(&self) {
        self.diff.workspace_path_menu_open.set(false);
    }

    pub fn toggle_code_path_menu(&self) {
        let next = !self.diff.code_path_menu_open.get();
        if next {
            self.refresh_detected_editors();
            self.diff.workspace_path_menu_open.set(false);
        }
        self.diff.code_path_menu_open.set(next);
    }

    pub fn close_code_path_menu(&self) {
        self.diff.code_path_menu_open.set(false);
    }

    pub fn active_workspace_path(&self) -> String {
        let l = self.mission.ledger.get();
        if !l.task.effective_cwd.trim().is_empty() {
            return l.task.effective_cwd.clone();
        }
        if !l.task.cwd.trim().is_empty() {
            return l.task.cwd.clone();
        }
        self.launch.launch_cwd.get()
    }

    pub fn active_code_target_path(&self) -> String {
        let root = self.code.code_root.get();
        let sel = self.code.code_sel_path.get();
        if !root.trim().is_empty() {
            if !sel.trim().is_empty() {
                return std::path::Path::new(root.trim())
                    .join(sel.trim())
                    .to_string_lossy()
                    .into_owned();
            }
            return root;
        }
        self.active_workspace_path()
    }

    pub fn preferred_editor_label(&self) -> String {
        let editors = self.diff.detected_editors.get();
        editors
            .first()
            .map(|e| e.name.to_string())
            .unwrap_or_else(|| "Finder".to_string())
    }

    pub fn open_path_in_editor(&self, editor_id: &str, path: &str) {
        self.diff.workspace_path_menu_open.set(false);
        self.diff.code_path_menu_open.set(false);
        match crate::editor::open_in_editor(editor_id, path) {
            Ok(ed) => self.set_notice(format!("已在 {} 中打开: {}", ed.name, path), "ok"),
            Err(e) => self.set_notice(format!("打开编辑器失败: {e}"), "bad"),
        }
    }

    pub fn open_path_in_preferred_editor(&self, path: &str) {
        let editors = {
            let cur = self.diff.detected_editors.get();
            if cur.is_empty() {
                let fresh = self.detect_editors();
                self.diff.detected_editors.set(fresh.clone());
                fresh
            } else {
                cur
            }
        };
        if let Some(first) = editors.first() {
            self.open_path_in_editor(first.id, path);
        } else {
            self.reveal_path_in_finder(path);
        }
    }

    pub fn reveal_path_in_finder(&self, path: &str) {
        self.diff.workspace_path_menu_open.set(false);
        self.diff.code_path_menu_open.set(false);
        match crate::editor::reveal_in_finder(path) {
            Ok(_) => self.set_notice(format!("已在 Finder 中显示: {path}"), "ok"),
            Err(e) => self.set_notice(format!("在 Finder 中显示失败: {e}"), "bad"),
        }
    }

    pub fn copy_path_to_clipboard(&self, path: &str) {
        self.diff.workspace_path_menu_open.set(false);
        self.diff.code_path_menu_open.set(false);
        let p = path.trim().to_string();
        if p.is_empty() {
            self.set_notice("当前没有可复制的路径", "warn");
            return;
        }
        let notice_path = p.clone();
        spawn(async move {
            let _ = set_clipboard_text(p).await;
        });
        self.set_notice(format!("已复制路径: {notice_path}"), "ok");
    }

    pub fn is_active_task_worktree(&self) -> bool {
        let l = self.mission.ledger.get();
        let t = &l.task;
        if t.workspace_mode == "worktree" {
            return true;
        }
        t.workspace_mode.is_empty()
            && t.isolation_mode == "worktree"
            && !t.effective_cwd.trim().is_empty()
            && !t.cwd.trim().is_empty()
            && t.effective_cwd != t.cwd
    }

    pub fn clear_apply_feedback(&self) {
        self.diff.diff_apply_feedback.set(None);
    }

    pub fn apply_worktree_to_base(&self) {
        if self.diff.diff_apply_busy.get() {
            return;
        }
        let tid = self.nav.selected_id.get();
        if tid.trim().is_empty() {
            self.set_notice("请先选择一个 worktree 任务", "warn");
            return;
        }
        let wt_path = self.active_workspace_path();
        self.refresh_detected_editors();
        self.diff.diff_apply_busy.set(true);
        self.diff.diff_apply_feedback.set(None);
        let requested_tid = tid.clone();
        self.rpc_silent::<RepoApplyToBaseResp, _>(
            "repo.applyToBase",
            json!({ "taskId": tid }),
            60,
            move |st, res| {
                st.diff.diff_apply_busy.set(false);
                if st.nav.selected_id.get() != requested_tid {
                    return;
                }
                match res {
                    Ok(resp) => {
                        let count = resp.applied_files.len();
                        st.diff
                            .diff_apply_feedback
                            .set(Some(ApplyToBaseFeedback::Success {
                                file_count: count,
                                additions: resp.additions,
                                deletions: resp.deletions,
                                base_path: resp.base_path.clone(),
                                worktree_kept: resp.worktree_kept,
                            }));
                        st.set_notice(
                            format!("已应用 {count} 个文件到本地目录: {}", resp.base_path),
                            "ok",
                        );
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        st.diff
                            .diff_apply_feedback
                            .set(Some(ApplyToBaseFeedback::Error {
                                message: msg.clone(),
                                worktree_path: wt_path,
                            }));
                        st.set_notice(format!("应用到本地失败: {msg}"), "bad");
                    }
                }
            },
        );
    }
}
