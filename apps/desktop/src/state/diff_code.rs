mod browser;
mod changes;
mod review;

use super::*;
use workstation_desktop_core::{
    add_review_comment, clear_review_comments, format_diff_summary, prepare_review_submission,
    remove_review_comment, sort_diff_items_and_select,
};

impl Store {
    pub fn is_diff_surface_visible(&self) -> bool {
        self.windows.diff_window_open.get()
            || (self.nav.active_tab.get() == "task" && self.mission.detail_tab.get() == "changes")
    }

    pub fn open_diff_window(&self) {
        self.windows.diff_window_open.set(true);
        let tid = self.nav.selected_id.get();
        let needs_load = self.infra.diff.loaded_task_id.lock().unwrap().as_str() != tid.as_str()
            || self.diff.diff_files.get().is_empty();
        if needs_load {
            self.load_diff();
        }
    }

    pub fn load_diff(&self) {
        self.load_diff_for(&self.nav.selected_id.get());
    }

    pub fn load_diff_for(&self, task_id: &str) {
        self.load_diff_for_with_options(task_id, false);
    }

    fn load_diff_for_with_options(&self, task_id: &str, preserve_cached_contents: bool) {
        let mut p = json!({});
        if !task_id.is_empty() {
            p["taskId"] = json!(task_id);
        } else {
            let cwd = self.launch.launch_cwd.get();
            if cwd.trim().is_empty() {
                return;
            }
            p["cwd"] = json!(cwd);
        }
        let all_files = self.diff.diff_all_files.get();
        let mode = if all_files { "patch" } else { "summary" };
        p["mode"] = json!(mode);

        let same_task = self.infra.diff.loaded_task_id.lock().unwrap().as_str() == task_id;
        let requested_selected_path = if !all_files && same_task {
            let prev_files = self.diff.diff_files.get();
            prev_files
                .get(self.diff.diff_sel.get())
                .map(|f| f.path.clone())
        } else {
            None
        };
        if let Some(ref sp) = requested_selected_path {
            p["selectedPath"] = json!(sp);
        }

        let requested_tid = task_id.to_string();
        let req_ticket = self.infra.reqs.diff.begin(requested_tid.clone());
        self.diff.diff_loading.set(true);
        self.diff.diff_error.set(String::new());
        self.rpc_silent::<DiffResponse, _>("repo.diff", p, 30, move |st, res| {
            if !st.infra.reqs.diff.is_current(&req_ticket) {
                return;
            }
            st.diff.diff_loading.set(false);
            if !requested_tid.is_empty() && st.nav.selected_id.get() != requested_tid {
                return;
            }
            match res {
                Ok(d) => {
                    let prev_tid = st.infra.diff.loaded_task_id.lock().unwrap().clone();
                    let keep_cache = preserve_cached_contents && prev_tid == requested_tid;
                    let prev_files = st.diff.diff_files.get();
                    let prev_path = prev_files
                        .get(st.diff.diff_sel.get())
                        .map(|f| f.path.clone());
                    let prev_by_path: std::collections::HashMap<String, Arc<DiffFileEntry>> =
                        if keep_cache {
                            prev_files
                                .iter()
                                .map(|f| (f.path.clone(), f.clone()))
                                .collect()
                        } else {
                            std::collections::HashMap::new()
                        };

                    let mut loaded_paths = if keep_cache {
                        st.infra.diff.loaded_paths.lock().unwrap().clone()
                    } else {
                        std::collections::HashSet::new()
                    };

                    let mut files = d.files;
                    for f in &mut files {
                        let has_inline_content =
                            !f.old_content.is_empty() || !f.new_content.is_empty();
                        let was_requested = requested_selected_path.as_deref() == Some(&f.path);
                        if has_inline_content || was_requested {
                            loaded_paths.insert(f.path.clone());
                        } else if keep_cache
                            && loaded_paths.contains(&f.path)
                            && let Some(prev) = prev_by_path.get(&f.path)
                        {
                            f.old_content = prev.old_content.clone();
                            f.new_content = prev.new_content.clone();
                        }
                    }

                    let next_sel =
                        sort_diff_items_and_select(&mut files, prev_path.as_deref(), |f| {
                            f.path.as_str()
                        });
                    let is_empty = files.is_empty();
                    let selected_to_fetch = if !st.diff.diff_all_files.get() {
                        files
                            .get(next_sel)
                            .filter(|f| !loaded_paths.contains(&f.path))
                            .map(|f| f.path.clone())
                    } else {
                        None
                    };

                    let arc_files: Arc<Vec<Arc<DiffFileEntry>>> =
                        Arc::new(files.into_iter().map(Arc::new).collect());
                    st.diff.diff_sel.set(next_sel);
                    st.diff.diff_files.set(arc_files);
                    if all_files || !d.patch.is_empty() {
                        st.diff.diff_patch.set(Arc::new(d.patch));
                        st.infra.diff.patch_loaded.store(true, Ordering::SeqCst);
                    } else if !keep_cache {
                        st.diff.diff_patch.set(Arc::new(String::new()));
                        st.infra.diff.patch_loaded.store(false, Ordering::SeqCst);
                    }
                    st.diff.diff_summary.set(format_diff_summary(
                        is_empty,
                        d.summary.additions,
                        d.summary.deletions,
                    ));
                    st.diff.diff_error.set(String::new());
                    *st.infra.diff.loaded_task_id.lock().unwrap() = requested_tid;
                    *st.infra.diff.loaded_paths.lock().unwrap() = loaded_paths;

                    if let Some(path) = selected_to_fetch {
                        st.load_diff_file(&path);
                    }
                }
                Err(e) => {
                    st.diff.diff_error.set(e.to_string());
                    st.set_notice(format!("加载 Diff 失败: {e}"), "bad");
                }
            }
        });
    }

    pub fn select_diff_file(&self, idx: usize) {
        self.diff.diff_all_files.set(false);
        self.diff.diff_sel.set(idx);
        let path_opt = self.diff.diff_files.get().get(idx).map(|f| f.path.clone());
        if let Some(path) = path_opt {
            let already_loaded = self.infra.diff.loaded_paths.lock().unwrap().contains(&path);
            if !already_loaded {
                self.load_diff_file(&path);
            }
        }
    }

    pub fn load_diff_file(&self, path: &str) {
        if path.trim().is_empty() {
            return;
        }
        let Some(params) = self.diff_target_params(path) else {
            return;
        };
        let requested_tid = self.nav.selected_id.get();
        let requested_path = path.to_string();
        let req_ticket = self.infra.reqs.diff_file.begin(requested_path.clone());
        self.rpc_silent::<DiffFileEntry, _>("repo.diffFile", params, 20, move |st, res| {
            if !requested_tid.is_empty() && st.nav.selected_id.get() != requested_tid {
                return;
            }
            let current_active_path = st
                .diff
                .diff_files
                .get()
                .get(st.diff.diff_sel.get())
                .map(|f| f.path.clone());
            if !st.infra.reqs.diff_file.is_current(&req_ticket)
                && current_active_path.as_deref() != Some(requested_path.as_str())
            {
                return;
            }
            match res {
                Ok(entry) => {
                    let prev_files = st.diff.diff_files.get();
                    let mut updated = Vec::with_capacity(prev_files.len());
                    let mut found = false;
                    for f in prev_files.iter() {
                        if f.path == entry.path || f.path == requested_path {
                            updated.push(Arc::new(entry.clone()));
                            found = true;
                        } else {
                            updated.push(f.clone());
                        }
                    }
                    if found {
                        st.diff.diff_files.set(Arc::new(updated));
                        st.infra
                            .diff
                            .loaded_paths
                            .lock()
                            .unwrap()
                            .insert(requested_path);
                    }
                }
                Err(e) => {
                    st.set_notice(format!("加载文件 Diff 失败: {e}"), "bad");
                }
            }
        });
    }

    pub fn set_diff_all_files(&self, all: bool) {
        self.diff.diff_all_files.set(all);
        if all {
            let patch_loaded = self.infra.diff.patch_loaded.load(Ordering::SeqCst);
            if !patch_loaded && self.diff.diff_patch.get().is_empty() {
                self.load_diff_patch();
            }
        } else {
            let sel = self.diff.diff_sel.get();
            if let Some(path) = self.diff.diff_files.get().get(sel).map(|f| f.path.clone()) {
                let already_loaded = self.infra.diff.loaded_paths.lock().unwrap().contains(&path);
                if !already_loaded {
                    self.load_diff_file(&path);
                }
            }
        }
    }

    pub fn load_diff_patch(&self) {
        let task_id = self.nav.selected_id.get();
        let mut p = json!({ "mode": "patch" });
        if !task_id.is_empty() {
            p["taskId"] = json!(task_id);
        } else {
            let cwd = self.launch.launch_cwd.get();
            if cwd.trim().is_empty() {
                return;
            }
            p["cwd"] = json!(cwd);
        }
        let requested_tid = task_id;
        let req_ticket = self.infra.reqs.diff.begin(format!("patch:{requested_tid}"));
        self.diff.diff_loading.set(true);
        self.rpc_silent::<DiffResponse, _>("repo.diff", p, 30, move |st, res| {
            if !st.infra.reqs.diff.is_current(&req_ticket) {
                return;
            }
            st.diff.diff_loading.set(false);
            if !requested_tid.is_empty() && st.nav.selected_id.get() != requested_tid {
                return;
            }
            match res {
                Ok(d) => {
                    st.diff.diff_patch.set(Arc::new(d.patch));
                    st.infra.diff.patch_loaded.store(true, Ordering::SeqCst);
                }
                Err(e) => {
                    st.set_notice(format!("加载全量 Patch 失败: {e}"), "bad");
                }
            }
        });
    }

    fn diff_target_params(&self, path: &str) -> Option<Value> {
        let mut p = json!({ "path": path });
        let tid = self.nav.selected_id.get();
        if !tid.is_empty() {
            p["taskId"] = json!(tid);
            Some(p)
        } else {
            let cwd = self.launch.launch_cwd.get();
            if cwd.trim().is_empty() {
                None
            } else {
                p["cwd"] = json!(cwd);
                Some(p)
            }
        }
    }
}
