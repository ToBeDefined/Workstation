use super::{DraftDeliverySteps, DraftMrResult, DraftStepStatus, draft_delivery_steps};
use crate::state::*;

impl Store {
    pub fn reset_draft_pr_state(&self) {
        self.mr.mr_draft_open.set(false);
        self.mr.mr_draft_provider.set("gitlab".to_string());
        self.mr.mr_draft_branch_loading.set(false);
        self.mr.mr_draft_detached.set(false);
        self.mr.mr_draft_dirty_count.set(0);
        self.mr.mr_draft_ahead.set(0);
        self.mr.mr_draft_behind.set(0);
        self.mr.mr_draft_remote_url.set(String::new());
        self.mr.mr_draft_source.set(String::new());
        self.mr.mr_draft_target.set("main".to_string());
        self.mr.mr_draft_commit_msg.set(String::new());
        self.mr.mr_draft_do_commit.set(true);
        self.mr.mr_draft_do_push.set(true);
        self.mr.mr_draft_title.set(String::new());
        self.mr.mr_draft_desc.set(String::new());
        self.mr.mr_draft_busy.set(false);
        self.mr.mr_draft_step_status.set(DraftStepStatus::Idle);
        self.mr.mr_draft_url.set(String::new());
        self.mr.mr_draft_result.set(DraftMrResult::Idle);
    }

    pub fn close_draft_pr_modal(&self) {
        if self.mr.mr_draft_busy.get() {
            return;
        }
        self.mr.mr_draft_open.set(false);
    }

    pub(super) fn draft_repo_target_params(&self) -> Option<Value> {
        let tid = self.nav.selected_id.get();
        if !tid.trim().is_empty() {
            return Some(json!({ "taskId": tid }));
        }
        let ledger_cwd = self.mission.ledger.get().task.effective_cwd.clone();
        if !ledger_cwd.trim().is_empty() {
            return Some(json!({ "cwd": ledger_cwd }));
        }
        let cwd = self.launch.launch_cwd.get();
        if !cwd.trim().is_empty() {
            return Some(json!({ "cwd": cwd }));
        }
        None
    }

    pub fn open_draft_pr_modal_from_local(&self) {
        if self.mr.mr_draft_busy.get() {
            self.mr.mr_draft_open.set(true);
            return;
        }
        self.reset_draft_pr_state();
        let task_title = self.mission.ledger.get().task.title.trim().to_string();
        if !task_title.is_empty() {
            self.mr.mr_draft_title.set(format!("Draft: {task_title}"));
            self.mr.mr_draft_commit_msg.set(task_title);
        }
        self.mr.mr_draft_open.set(true);
        self.refresh_draft_branch_info(None);
    }

    pub fn open_draft_mr(&self) {
        if self.mr.mr_draft_busy.get() {
            self.mr.mr_draft_open.set(true);
            return;
        }
        self.reset_draft_pr_state();
        let active_provider = self.mr.mr_provider.get();
        let prov = if active_provider == "github" {
            "github"
        } else {
            "gitlab"
        };
        self.mr.mr_draft_provider.set(prov.to_string());
        if let Some(sel) = self
            .mr
            .mr_list
            .get()
            .into_iter()
            .find(|m| m.iid == self.mr.mr_sel.get())
        {
            if !sel.source_branch.trim().is_empty() {
                self.mr.mr_draft_source.set(sel.source_branch);
            }
            if !sel.target_branch.trim().is_empty() {
                self.mr.mr_draft_target.set(sel.target_branch);
            }
        }
        self.mr.mr_draft_do_commit.set(false);
        self.mr.mr_draft_do_push.set(false);
        self.mr.mr_draft_open.set(true);
        if self.draft_repo_target_params().is_some() {
            self.refresh_draft_branch_info(Some(prov));
        }
    }

    pub fn refresh_draft_branch_info(&self, fallback_provider: Option<&str>) {
        let Some(params) = self.draft_repo_target_params() else {
            self.mr.mr_draft_branch_loading.set(false);
            return;
        };
        let fallback = fallback_provider.map(str::to_string);
        self.mr.mr_draft_branch_loading.set(true);
        self.rpc_silent::<RepoBranchInfo, _>("repo.branchInfo", params, 15, move |st, res| {
            st.mr.mr_draft_branch_loading.set(false);
            match res {
                Ok(info) => {
                    st.mr.mr_draft_detached.set(info.detached);
                    st.mr.mr_draft_dirty_count.set(info.dirty_count);
                    st.mr.mr_draft_ahead.set(info.ahead);
                    st.mr.mr_draft_behind.set(info.behind);
                    st.mr
                        .mr_draft_remote_url
                        .set(info.remote_url.unwrap_or_default());

                    let provider = if info.provider == "github" || info.provider == "gitlab" {
                        info.provider
                    } else {
                        fallback.unwrap_or_else(|| "github".to_string())
                    };
                    st.mr.mr_draft_provider.set(provider.clone());

                    if !info.default_target_branch.trim().is_empty() {
                        st.mr.mr_draft_target.set(info.default_target_branch);
                    }
                    if let Some(src) = info
                        .branch
                        .filter(|b| !b.trim().is_empty())
                        .or_else(|| info.suggested_branch.filter(|b| !b.trim().is_empty()))
                    {
                        st.mr.mr_draft_source.set(src);
                    }
                    if provider == "gitlab"
                        && st.mr.mr_project_id.get().trim().is_empty()
                        && let Some(slug) = info.repo_slug.filter(|s| !s.trim().is_empty())
                    {
                        st.mr.mr_project_id.set(slug);
                    }
                    st.mr.mr_draft_do_commit.set(info.dirty_count > 0);
                    st.mr
                        .mr_draft_do_push
                        .set(info.dirty_count > 0 || info.ahead > 0 || info.detached);
                }
                Err(e) => {
                    st.mr
                        .mr_draft_step_status
                        .set(DraftStepStatus::Failed(format!(
                            "分支检测失败（可手动填写）: {e}"
                        )));
                }
            }
        });
    }

    pub fn create_draft_mr(&self) {
        if self.mr.mr_draft_busy.get() {
            return;
        }
        let provider = self.mr.mr_draft_provider.get();
        let sb = self.mr.mr_draft_source.get().trim().to_string();
        let tb = self.mr.mr_draft_target.get().trim().to_string();
        let title_raw = self.mr.mr_draft_title.get().trim().to_string();
        let desc = self.mr.mr_draft_desc.get();
        let commit_msg = self.mr.mr_draft_commit_msg.get().trim().to_string();
        let detached = self.mr.mr_draft_detached.get();
        let dirty_count = self.mr.mr_draft_dirty_count.get();
        let need_commit = self.mr.mr_draft_do_commit.get() && (dirty_count > 0 || detached);
        let need_push = self.mr.mr_draft_do_push.get();

        if sb.is_empty() {
            self.mr.mr_draft_result.set(DraftMrResult::Failed(
                "创建失败: 源分支不能为空".to_string(),
            ));
            return;
        }
        let target = if tb.is_empty() {
            "main".to_string()
        } else {
            tb
        };
        let title = if title_raw.is_empty() {
            if !commit_msg.is_empty() {
                format!("Draft: {commit_msg}")
            } else {
                format!("Draft: {sb}")
            }
        } else {
            title_raw
        };
        if need_commit && commit_msg.is_empty() {
            self.mr.mr_draft_result.set(DraftMrResult::Failed(
                "创建失败: 请填写提交信息 Commit Message".to_string(),
            ));
            return;
        }
        let pid = self.mr.mr_project_id.get().trim().to_string();
        if provider == "gitlab" && pid.is_empty() {
            self.mr.mr_draft_result.set(DraftMrResult::Failed(
                "创建失败: GitLab 项目 ID 不能为空".to_string(),
            ));
            return;
        }
        let repo_target = self.draft_repo_target_params();
        if (need_commit || need_push || provider == "github") && repo_target.is_none() {
            self.mr.mr_draft_result.set(DraftMrResult::Failed(
                "创建失败: 请先选择任务或设置本地工程目录".to_string(),
            ));
            return;
        }

        let steps = draft_delivery_steps(need_commit, need_push);
        self.mr.mr_draft_busy.set(true);
        self.mr.mr_draft_result.set(DraftMrResult::Idle);
        self.mr.mr_draft_url.set(String::new());

        if let Some(commit_step) = steps.commit_step {
            let mut p = repo_target.clone().unwrap_or_else(|| json!({}));
            p["message"] = json!(commit_msg);
            p["stageAll"] = json!(true);
            if detached {
                p["branch"] = json!(sb);
            }
            self.mr
                .mr_draft_step_status
                .set(DraftStepStatus::InProgress(format!(
                    "步骤 {commit_step}/{}：正在提交本地改动…",
                    steps.total_steps
                )));
            let sb_next = sb.clone();
            let target_next = target.clone();
            let title_next = title.clone();
            let desc_next = desc.clone();
            let provider_next = provider.clone();
            let pid_next = pid.clone();
            let repo_next = repo_target.clone();
            self.rpc_silent::<Value, _>("repo.commit", p, 35, move |st, res| match res {
                Ok(v) => {
                    let committed_branch = v
                        .get("branch")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&sb_next)
                        .to_string();
                    st.mr.mr_draft_detached.set(false);
                    st.mr.mr_draft_dirty_count.set(0);
                    st.mr.mr_draft_source.set(committed_branch.clone());
                    st.load_diff();
                    st.deliver_push_and_create_pr(
                        repo_next,
                        provider_next,
                        pid_next,
                        committed_branch,
                        target_next,
                        title_next,
                        desc_next,
                        steps,
                    );
                }
                Err(e) => {
                    st.mr.mr_draft_busy.set(false);
                    st.mr
                        .mr_draft_step_status
                        .set(DraftStepStatus::Failed(format!(
                            "步骤 {commit_step}/{} 失败（提交改动）",
                            steps.total_steps
                        )));
                    st.mr
                        .mr_draft_result
                        .set(DraftMrResult::Failed(format!("创建失败: 提交失败: {e}")));
                }
            });
        } else {
            self.deliver_push_and_create_pr(
                repo_target,
                provider,
                pid,
                sb,
                target,
                title,
                desc,
                steps,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn deliver_push_and_create_pr(
        &self,
        repo_target: Option<Value>,
        provider: String,
        pid: String,
        sb: String,
        target: String,
        title: String,
        desc: String,
        steps: DraftDeliverySteps,
    ) {
        if let Some(push_step) = steps.push_step {
            let mut p = repo_target.clone().unwrap_or_else(|| json!({}));
            p["remote"] = json!("origin");
            p["branch"] = json!(sb);
            self.mr
                .mr_draft_step_status
                .set(DraftStepStatus::InProgress(format!(
                    "步骤 {push_step}/{}：正在推送分支 {sb} 到 origin…",
                    steps.total_steps
                )));
            let repo_next = repo_target.clone();
            let sb_next = sb.clone();
            self.rpc_silent::<Value, _>("repo.push", p, 65, move |st, res| match res {
                Ok(_) => {
                    st.deliver_create_remote_draft(
                        repo_next, provider, pid, sb_next, target, title, desc, steps,
                    );
                }
                Err(e) => {
                    st.mr.mr_draft_busy.set(false);
                    st.mr
                        .mr_draft_step_status
                        .set(DraftStepStatus::Failed(format!(
                            "步骤 {push_step}/{} 失败（推送分支）",
                            steps.total_steps
                        )));
                    st.mr
                        .mr_draft_result
                        .set(DraftMrResult::Failed(format!("创建失败: 推送失败: {e}")));
                }
            });
        } else {
            self.deliver_create_remote_draft(
                repo_target,
                provider,
                pid,
                sb,
                target,
                title,
                desc,
                steps,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn deliver_create_remote_draft(
        &self,
        repo_target: Option<Value>,
        provider: String,
        pid: String,
        sb: String,
        target: String,
        title: String,
        desc: String,
        steps: DraftDeliverySteps,
    ) {
        let create_step = steps.create_step;
        let total_steps = steps.total_steps;
        if provider == "github" {
            let mut p = repo_target.unwrap_or_else(|| json!({}));
            p["sourceBranch"] = json!(sb);
            p["targetBranch"] = json!(target);
            p["title"] = json!(title);
            p["body"] = json!(desc);
            self.mr
                .mr_draft_step_status
                .set(DraftStepStatus::InProgress(format!(
                    "步骤 {create_step}/{total_steps}：正在通过 gh CLI 创建 GitHub Draft PR…"
                )));
            self.rpc_silent::<Value, _>("github.createDraftPr", p, 65, move |st, res| {
                st.mr.mr_draft_busy.set(false);
                match res {
                    Ok(v) => {
                        let num = v.get("number").and_then(Value::as_i64);
                        let url = v.get("url").and_then(Value::as_str).unwrap_or("");
                        st.mr.mr_draft_url.set(url.to_string());
                        let done_status = match num {
                            Some(n) => format!(
                                "✓ 步骤 {create_step}/{total_steps} 已完成 · GitHub Draft PR #{n}"
                            ),
                            None => format!(
                                "✓ 步骤 {create_step}/{total_steps} 已完成 · GitHub Draft PR"
                            ),
                        };
                        st.mr
                            .mr_draft_step_status
                            .set(DraftStepStatus::Succeeded(done_status));
                        let label = match num {
                            Some(n) => format!("已创建 GitHub Draft PR #{n}  {url}"),
                            None => format!("已创建 GitHub Draft PR  {url}"),
                        };
                        st.mr
                            .mr_draft_result
                            .set(DraftMrResult::Succeeded(label.clone()));
                        st.set_notice(label, "ok");
                        st.refresh_overview();
                        st.refresh_ledger();
                        if st.mr.mr_provider.get() == "github" {
                            st.load_github_prs();
                        }
                    }
                    Err(e) => {
                        st.mr
                            .mr_draft_step_status
                            .set(DraftStepStatus::Failed(format!(
                                "步骤 {create_step}/{total_steps} 失败（创建 GitHub Draft PR）"
                            )));
                        st.mr
                            .mr_draft_result
                            .set(DraftMrResult::Failed(format!("创建失败: {e}")));
                    }
                }
            });
        } else {
            let mut p = json!({
                "projectId": pid,
                "sourceBranch": sb,
                "targetBranch": target,
                "title": title,
                "description": desc,
            });
            let tid = self.nav.selected_id.get();
            if !tid.trim().is_empty() {
                p["taskId"] = json!(tid);
            }
            self.mr
                .mr_draft_step_status
                .set(DraftStepStatus::InProgress(format!(
                    "步骤 {create_step}/{total_steps}：正在创建 GitLab Draft MR…"
                )));
            self.rpc_silent::<Value, _>("gitlab.createDraftMr", p, 45, move |st, res| {
                st.mr.mr_draft_busy.set(false);
                match res {
                    Ok(v) => {
                        let iid = v.get("iid").and_then(Value::as_i64).unwrap_or(0);
                        let url = v.get("webUrl").and_then(Value::as_str).unwrap_or("");
                        st.mr.mr_draft_url.set(url.to_string());
                        st.mr
                            .mr_draft_step_status
                            .set(DraftStepStatus::Succeeded(format!(
                                "✓ 步骤 {create_step}/{total_steps} 已完成 · GitLab Draft MR !{iid}"
                            )));
                        let label = format!("已创建 Draft MR !{iid}  {url}");
                        st.mr
                            .mr_draft_result
                            .set(DraftMrResult::Succeeded(label.clone()));
                        st.set_notice(label, "ok");
                        st.refresh_overview();
                        st.refresh_ledger();
                        st.load_gitlab_mrs();
                    }
                    Err(e) => {
                        st.mr
                            .mr_draft_step_status
                            .set(DraftStepStatus::Failed(format!(
                                "步骤 {create_step}/{total_steps} 失败（创建 GitLab Draft MR）"
                            )));
                        st.mr
                            .mr_draft_result
                            .set(DraftMrResult::Failed(format!("创建失败: {e}")));
                    }
                }
            });
        }
    }
}
