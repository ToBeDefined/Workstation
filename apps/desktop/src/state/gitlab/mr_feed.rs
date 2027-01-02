use super::{
    MR_CHECKS_POLL_INTERVAL_MS, format_ci_check_steer_prompt, format_gh_auth_recovery_message,
    format_pr_comment_steer_prompt,
};
use crate::state::*;

impl Store {
    pub fn load_gitlab_config_and_mrs(&self) {
        self.load_gitlab_settings();
        if self.mr.mr_project_id.get().is_empty() {
            self.rpc_silent::<Value, _>(
                "settings.get",
                json!({"key": "gitlab.projectId"}),
                10,
                |st, res| {
                    if let Ok(v) = res
                        && let Some(s) = v.get("value").and_then(Value::as_str)
                        && !s.is_empty()
                        && st.mr.mr_project_id.get().is_empty()
                    {
                        st.mr.mr_project_id.set(s.to_string());
                    }
                },
            );
        }
        if self.mr.mr_provider.get() == "github" {
            self.load_github_prs();
        }
    }

    pub fn switch_mr_provider(&self, provider: &str) {
        let next = if provider == "gitlab" {
            "gitlab"
        } else {
            "github"
        };
        if self.mr.mr_provider.get() == next {
            return;
        }
        self.mr.mr_provider.set(next.to_string());
        self.mr.mr_gh_auth_error.set(String::new());
        self.mr.mr_list.set(Vec::new());
        self.mr.mr_sel.set(0);
        self.mr.mr_detail.set(MRItem::default());
        self.mr.mr_files.set(Arc::new(Vec::new()));
        self.mr.mr_patch.set(Arc::new(String::new()));
        self.mr.mr_summary.set(String::new());
        self.mr.mr_checks.set(Vec::new());
        self.mr.mr_comments.set(Vec::new());
        if next == "github" {
            self.load_github_prs();
        } else if !self.mr.mr_project_id.get().trim().is_empty() {
            self.load_gitlab_mrs();
        }
    }

    pub fn refresh_mr_view(&self) {
        if self.mr.mr_provider.get() == "github" {
            self.load_github_prs();
        } else {
            self.load_gitlab_mrs();
        }
    }

    pub fn load_github_prs(&self) {
        if self.mr.mr_loading.get() {
            return;
        }
        let Some(mut params) = self.draft_repo_target_params() else {
            self.mr.mr_gh_auth_error.set(String::new());
            return;
        };
        let raw_state = self.mr.mr_state_filter.get();
        let gh_state = match raw_state.as_str() {
            "opened" | "open" => "open",
            "merged" => "merged",
            "closed" => "closed",
            _ => "all",
        };
        params["state"] = json!(gh_state);
        params["limit"] = json!(30);
        self.mr.mr_loading.set(true);
        self.mr.mr_gh_auth_error.set(String::new());
        self.rpc_silent::<MRListResponse, _>("github.listPrs", params, 35, move |st, res| {
            st.mr.mr_loading.set(false);
            if st.mr.mr_provider.get() != "github" {
                return;
            }
            match res {
                Ok(r) => {
                    st.mr.mr_gh_auth_error.set(String::new());
                    if let Some(repo) = r.repo.filter(|s| !s.trim().is_empty()) {
                        st.mr.mr_gh_repo.set(repo);
                    }
                    let linked_pr = st.mission.ledger.get().task.pr_number;
                    let cur_sel = st.mr.mr_sel.get();
                    let next_num = if cur_sel != 0 && r.mrs.iter().any(|m| m.iid == cur_sel) {
                        Some(cur_sel)
                    } else if let Some(lpr) = linked_pr
                        && r.mrs.iter().any(|m| m.iid == lpr)
                    {
                        Some(lpr)
                    } else {
                        r.mrs.first().map(|m| m.iid)
                    };
                    st.mr.mr_list.set(r.mrs);
                    if let Some(num) = next_num {
                        st.select_github_pr(num);
                    } else {
                        st.mr.mr_sel.set(0);
                        st.mr.mr_detail.set(MRItem::default());
                        st.mr.mr_files.set(Arc::new(Vec::new()));
                        st.mr.mr_patch.set(Arc::new(String::new()));
                        st.mr.mr_summary.set(String::new());
                        st.mr.mr_checks.set(Vec::new());
                        st.mr.mr_comments.set(Vec::new());
                    }
                }
                Err(e) => {
                    if let Some(recovery) = format_gh_auth_recovery_message(&e) {
                        st.mr.mr_gh_auth_error.set(recovery);
                    } else {
                        st.mr.mr_gh_auth_error.set(String::new());
                        st.set_notice(format!("Failed to load GitHub PRs: {e}"), "bad");
                    }
                }
            }
        });
    }

    pub fn select_github_pr(&self, number: i64) {
        let Some(base_params) = self.draft_repo_target_params() else {
            return;
        };
        self.mr.mr_sel.set(number);
        self.mr.mr_diff_sel.set(0);
        self.mr.mr_patch.set(Arc::new(String::new()));
        self.mr.mr_summary.set(String::new());
        self.mr.mr_checks.set(Vec::new());
        self.mr.mr_comments.set(Vec::new());
        if let Some(existing) = self.mr.mr_list.get().into_iter().find(|m| m.iid == number) {
            self.mr.mr_detail.set(existing);
        }

        let mut p_view = base_params.clone();
        p_view["number"] = json!(number);
        self.rpc_silent::<MRItem, _>("github.getPr", p_view, 35, move |st, res| {
            if st.mr.mr_provider.get() == "github"
                && st.mr.mr_sel.get() == number
                && let Ok(pr) = res
            {
                st.mr.mr_detail.set(pr);
            }
        });

        let mut p_diff = base_params.clone();
        p_diff["number"] = json!(number);
        self.rpc_silent::<Value, _>("github.getPrDiff", p_diff, 65, move |st, res| {
            if st.mr.mr_provider.get() != "github" || st.mr.mr_sel.get() != number {
                return;
            }
            if let Ok(v) = res {
                let files: Vec<DiffFileEntry> =
                    serde_json::from_value(v.get("files").cloned().unwrap_or(json!([])))
                        .unwrap_or_default();
                let patch = v
                    .get("patch")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let adds = v
                    .get("summary")
                    .and_then(|s| s.get("additions"))
                    .and_then(Value::as_i64)
                    .unwrap_or_else(|| files.iter().map(|f| f.additions).sum());
                let dels = v
                    .get("summary")
                    .and_then(|s| s.get("deletions"))
                    .and_then(Value::as_i64)
                    .unwrap_or_else(|| files.iter().map(|f| f.deletions).sum());
                let summary_txt = if files.is_empty() {
                    "No file changes".to_string()
                } else {
                    format!("+{adds}   -{dels}")
                };
                let arc_files: Arc<Vec<Arc<DiffFileEntry>>> =
                    Arc::new(files.into_iter().map(Arc::new).collect());
                st.mr.mr_files.set(arc_files);
                st.mr.mr_patch.set(Arc::new(patch));
                st.mr.mr_summary.set(summary_txt);
                st.mr.mr_diff_sel.set(0);
            }
        });

        self.refresh_github_pr_checks(false);

        let mut p_comments = base_params;
        p_comments["number"] = json!(number);
        self.mr.mr_comments_loading.set(true);
        self.rpc_silent::<PrCommentsResponse, _>(
            "github.getPrComments",
            p_comments,
            35,
            move |st, res| {
                st.mr.mr_comments_loading.set(false);
                if st.mr.mr_provider.get() == "github"
                    && st.mr.mr_sel.get() == number
                    && let Ok(resp) = res
                {
                    st.mr.mr_comments.set(resp.comments);
                }
            },
        );
    }

    pub fn refresh_github_pr_checks(&self, silent: bool) {
        let number = self.mr.mr_sel.get();
        if number <= 0 || self.mr.mr_provider.get() != "github" {
            return;
        }
        let Some(mut params) = self.draft_repo_target_params() else {
            return;
        };
        params["number"] = json!(number);
        self.infra.mr_last_poll_ms.store(now_ms(), Ordering::SeqCst);
        if !silent {
            self.mr.mr_checks_loading.set(true);
        }
        self.rpc_silent::<PrChecksResponse, _>("github.getPrChecks", params, 35, move |st, res| {
            st.mr.mr_checks_loading.set(false);
            if st.mr.mr_provider.get() != "github" || st.mr.mr_sel.get() != number {
                return;
            }
            match res {
                Ok(resp) => {
                    let sum = resp.summary.clone();
                    st.mr.mr_checks.set(resp.checks);
                    st.mr.mr_list.update(|list| {
                        if let Some(item) = list.iter_mut().find(|m| m.iid == number) {
                            item.checks_total = sum.total;
                            item.checks_passed = sum.passed;
                            item.checks_failed = sum.failed;
                            item.checks_pending = sum.pending;
                            item.ci_status = sum.ci_status.clone();
                        }
                    });
                }
                Err(e) if !silent => {
                    if let Some(recovery) = format_gh_auth_recovery_message(&e) {
                        st.mr.mr_gh_auth_error.set(recovery);
                    }
                }
                Err(_) => {}
            }
        });
    }

    pub fn tick_mr_poll(&self) {
        if !self.conn.connected.get_untracked()
            || self.effective_tab() != "mr"
            || self.mr.mr_provider.get_untracked() != "github"
        {
            return;
        }
        let sel = self.mr.mr_sel.get_untracked();
        if sel <= 0 || self.mr.mr_checks_loading.get_untracked() {
            return;
        }
        let detail = self.mr.mr_detail.get_untracked();
        let is_open = matches!(
            detail.state.trim().to_ascii_lowercase().as_str(),
            "open" | "opened"
        );
        if !is_open {
            return;
        }
        let now = now_ms();
        let last = self.infra.mr_last_poll_ms.load(Ordering::SeqCst);
        if now.saturating_sub(last) >= MR_CHECKS_POLL_INTERVAL_MS {
            self.refresh_github_pr_checks(true);
        }
    }

    pub fn send_ci_check_to_agent(&self, check: &PrCheckItem) {
        let pr = self.mr.mr_detail.get();
        let prompt = format_ci_check_steer_prompt(&pr, check);
        let label = format!("Sent failing check '{}' to agent", check.name);
        self.submit_pr_steer_prompt(prompt, label);
    }

    pub fn send_pr_comment_to_agent(&self, comment: &PrCommentItem) {
        let pr = self.mr.mr_detail.get();
        let prompt = format_pr_comment_steer_prompt(&pr, comment);
        let label = format!("Sent @{}'s comment to agent", comment.author);
        self.submit_pr_steer_prompt(prompt, label);
    }

    fn submit_pr_steer_prompt(&self, prompt_text: String, success_label: String) {
        if self.mr.mr_steer_sending.get() {
            return;
        }
        let tid = self.nav.selected_id.get();
        if tid.trim().is_empty() {
            self.set_notice(
                "Please select an active task before sending to agent",
                "warn",
            );
            return;
        }
        self.mr.mr_steer_sending.set(true);
        self.rpc_silent::<Value, _>(
            "prompt.submit",
            json!({ "taskId": tid, "text": prompt_text, "mode": "auto" }),
            20,
            move |st, res| {
                st.mr.mr_steer_sending.set(false);
                match res {
                    Ok(v) => {
                        let status = v.get("status").and_then(Value::as_str).unwrap_or("ok");
                        st.set_notice(format!("{success_label} ({status})"), "ok");
                        st.refresh_ledger();
                        st.load_timeline();
                    }
                    Err(e) => st.set_notice(format!("Failed to send to agent: {e}"), "bad"),
                }
            },
        );
    }

    pub fn load_gitlab_mrs(&self) {
        if self.mr.mr_loading.get() {
            return;
        }
        let pid = self.mr.mr_project_id.get().trim().to_string();
        if pid.is_empty() {
            self.set_notice("请先输入 GitLab 项目 ID（可用「搜索项目」查找）", "warn");
            return;
        }
        let st_clone = self.clone();
        self.rpc_do::<Value, _>(
            "settings.set",
            json!({"key": "gitlab.projectId", "value": pid}),
            10,
            move |_s, _| {
                let _ = &st_clone;
            },
        );
        let state_f = self.mr.mr_state_filter.get();
        self.mr.mr_loading.set(true);
        let pid_check = pid.clone();
        self.rpc_silent::<MRListResponse, _>(
            "gitlab.listMrs",
            json!({"projectId": pid, "state": state_f}),
            40,
            move |st, res| {
                st.mr.mr_loading.set(false);
                if st.mr.mr_project_id.get().trim() != pid_check {
                    return;
                }
                match res {
                    Ok(r) => {
                        let cur_sel = st.mr.mr_sel.get();
                        let next_iid = if cur_sel != 0 && r.mrs.iter().any(|m| m.iid == cur_sel) {
                            Some(cur_sel)
                        } else {
                            r.mrs.first().map(|m| m.iid)
                        };
                        st.mr.mr_list.set(r.mrs);
                        if let Some(iid) = next_iid {
                            st.select_mr(iid);
                        } else {
                            st.mr.mr_sel.set(0);
                            st.mr.mr_files.set(Arc::new(Vec::new()));
                            st.mr.mr_patch.set(Arc::new(String::new()));
                            st.mr.mr_summary.set(String::new());
                            st.mr.mr_detail.set(MRItem::default());
                            st.mr.mr_diff_loading.set(false);
                            st.mr.mr_diff_error.set(String::new());
                        }
                    }
                    Err(e) => {
                        st.set_notice(format!("获取 MR 列表失败: {e}"), "bad");
                    }
                }
            },
        );
    }

    pub fn search_gitlab_projects(&self) {
        if self.mr.mr_loading.get() {
            return;
        }
        let q = self.mr.mr_search.get();
        self.mr.mr_loading.set(true);
        self.rpc_silent::<GitLabProjectsResponse, _>(
            "gitlab.listProjects",
            json!({"search": q}),
            40,
            |st, res| {
                st.mr.mr_loading.set(false);
                match res {
                    Ok(r) => {
                        if r.projects.is_empty() {
                            st.set_notice(
                                "未找到相关项目（检查 GitLab 地址与 Token 配置）",
                                "info",
                            );
                        }
                        st.mr.mr_projects.set(r.projects);
                    }
                    Err(e) => st.set_notice(format!("搜索 GitLab 项目失败: {e}"), "bad"),
                }
            },
        );
    }

    pub fn select_mr(&self, iid: i64) {
        if self.mr.mr_provider.get() == "github" {
            self.select_github_pr(iid);
            return;
        }
        let pid = self.mr.mr_project_id.get().trim().to_string();
        self.mr.mr_sel.set(iid);
        self.mr.mr_diff_sel.set(0);
        self.mr.mr_files.set(Arc::new(Vec::new()));
        self.mr.mr_patch.set(Arc::new(String::new()));
        self.mr.mr_summary.set(String::new());
        self.mr.mr_detail.set(MRItem::default());
        self.mr.mr_diff_loading.set(true);
        self.mr.mr_diff_error.set(String::new());
        let pid_for_detail = pid.clone();
        self.rpc_silent::<MRItem, _>(
            "gitlab.getMr",
            json!({"projectId": pid, "iid": iid}),
            35,
            move |st, res| {
                if st.mr.mr_sel.get() != iid || st.mr.mr_project_id.get().trim() != pid_for_detail {
                    return;
                }
                match res {
                    Ok(m) => st.mr.mr_detail.set(m),
                    Err(e) => {
                        let msg = format!("获取 MR 详情失败: {e}");
                        st.mr.mr_diff_error.set(msg.clone());
                        st.set_notice(msg, "bad");
                    }
                }
            },
        );
        self.rpc_silent::<Value, _>(
            "gitlab.getMrDiff",
            json!({"projectId": pid, "iid": iid}),
            60,
            move |st, res| {
                if st.mr.mr_sel.get() != iid || st.mr.mr_project_id.get().trim() != pid {
                    return;
                }
                st.mr.mr_diff_loading.set(false);
                match res {
                    Ok(v) => {
                        let files: Vec<DiffFileEntry> =
                            serde_json::from_value(v.get("files").cloned().unwrap_or(json!([])))
                                .unwrap_or_default();
                        let patch = v
                            .get("patch")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let adds = v
                            .get("summary")
                            .and_then(|s| s.get("additions"))
                            .and_then(Value::as_i64)
                            .unwrap_or_else(|| files.iter().map(|f| f.additions).sum());
                        let dels = v
                            .get("summary")
                            .and_then(|s| s.get("deletions"))
                            .and_then(Value::as_i64)
                            .unwrap_or_else(|| files.iter().map(|f| f.deletions).sum());
                        let summary_txt = if files.is_empty() {
                            "无文件差异".to_string()
                        } else {
                            format!("+{adds}   -{dels}")
                        };
                        let arc_files: Arc<Vec<Arc<DiffFileEntry>>> =
                            Arc::new(files.into_iter().map(Arc::new).collect());
                        st.mr.mr_files.set(arc_files);
                        st.mr.mr_patch.set(Arc::new(patch));
                        st.mr.mr_summary.set(summary_txt);
                        st.mr.mr_diff_sel.set(0);
                    }
                    Err(e) => {
                        let msg = format!("获取 MR Diff 失败: {e}");
                        st.mr.mr_diff_error.set(msg.clone());
                        st.set_notice(msg, "bad");
                    }
                }
            },
        );
    }
}
