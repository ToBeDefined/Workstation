use crate::state::*;

impl Store {
    pub fn request_cancel_task(&self, task_id: &str) {
        if task_id.is_empty() {
            return;
        }
        let title = {
            let l = self.mission.ledger.get();
            if l.task.id == task_id && !l.task.title.is_empty() {
                l.task.title.clone()
            } else {
                self.nav
                    .overview
                    .get()
                    .missions
                    .iter()
                    .find(|m| m.id == task_id)
                    .map(|m| m.title.clone())
                    .unwrap_or_else(|| task_id.to_string())
            }
        };
        self.gates.cancel_target_id.set(task_id.to_string());
        self.gates.cancel_target_title.set(title);
        self.gates.cancel_modal_open.set(true);
    }

    pub fn dismiss_cancel_modal(&self) {
        self.gates.cancel_modal_open.set(false);
        self.gates.cancel_target_id.set(String::new());
        self.gates.cancel_target_title.set(String::new());
    }

    pub fn confirm_cancel_task(&self) {
        let tid = self.gates.cancel_target_id.get();
        self.dismiss_cancel_modal();
        if !tid.is_empty() {
            self.cancel_task(&tid);
        }
    }

    pub fn cancel_task(&self, task_id: &str) {
        if task_id.is_empty() {
            return;
        }
        let known_status = {
            let m = self.mission.ledger.get();
            if m.task.id == task_id && !m.task.status.is_empty() {
                Some(m.task.status.clone())
            } else {
                self.nav
                    .overview
                    .get()
                    .missions
                    .iter()
                    .find(|x| x.id == task_id)
                    .map(|x| x.status.clone())
            }
        };
        if let Some(st_str) = known_status
            && is_terminal_task_status(&st_str)
        {
            return;
        }
        let tid = task_id.to_string();
        self.rpc_do::<Value, _>("task.cancel", json!({"taskId": tid}), 15, |st, _| {
            st.set_notice("已请求取消任务", "info");
            st.refresh_overview();
            st.refresh_ledger();
        });
    }

    pub fn task_lifecycle_busy_action(&self, task_id: &str) -> Option<&'static str> {
        if task_id.is_empty() {
            return None;
        }
        self.gates.lifecycle_busy.get().get(task_id).copied()
    }

    pub fn is_task_lifecycle_busy(&self, task_id: &str) -> bool {
        self.task_lifecycle_busy_action(task_id).is_some()
    }

    pub(crate) fn try_begin_lifecycle_action(&self, task_id: &str, action: &'static str) -> bool {
        if task_id.is_empty()
            || self
                .gates
                .lifecycle_busy
                .get_untracked()
                .contains_key(task_id)
        {
            return false;
        }
        let mut acquired = false;
        self.gates.lifecycle_busy.update(|map| {
            if !map.contains_key(task_id) {
                map.insert(task_id.to_string(), action);
                acquired = true;
            }
        });
        acquired
    }

    pub(crate) fn finish_lifecycle_action(&self, task_id: &str) {
        if task_id.is_empty() {
            return;
        }
        self.gates.lifecycle_busy.update(|map| {
            map.remove(task_id);
        });
    }

    pub fn interrupt_turn(&self, task_id: &str) {
        if !self.try_begin_lifecycle_action(task_id, "interrupt") {
            return;
        }
        let tid = task_id.to_string();
        let tid_done = tid.clone();
        self.rpc_silent::<Value, _>(
            "turn.interrupt",
            json!({"taskId": tid}),
            15,
            move |st, res| {
                st.finish_lifecycle_action(&tid_done);
                if let Err(e) = res {
                    st.set_notice(format!("中断轮次失败: {e}"), "bad");
                } else {
                    st.set_notice("已停止当前轮次", "info");
                    st.refresh_overview();
                    st.refresh_ledger();
                }
            },
        );
    }

    pub fn pause_or_resume_task(&self, task_id: &str, pause: bool) {
        let action = if pause { "pause" } else { "resume" };
        if !self.try_begin_lifecycle_action(task_id, action) {
            return;
        }
        let method = if pause { "task.pause" } else { "task.resume" };
        let ok_msg = if pause {
            "任务已暂停"
        } else {
            "任务已恢复运行"
        };
        let tid_done = task_id.to_string();
        self.rpc_silent::<Value, _>(method, json!({"taskId": task_id}), 15, move |st, res| {
            st.finish_lifecycle_action(&tid_done);
            if let Err(e) = res {
                st.set_notice(format!("操作失败: {e}"), "bad");
            } else {
                st.set_notice(ok_msg, "info");
                st.refresh_overview();
                st.refresh_ledger();
            }
        });
    }

    pub fn retry_task(&self, task_id: &str) {
        if !self.try_begin_lifecycle_action(task_id, "retry") {
            return;
        }
        let tid = task_id.to_string();
        let tid_done = tid.clone();
        self.rpc_silent::<Value, _>("task.retry", json!({"taskId": tid}), 15, move |st, res| {
            st.finish_lifecycle_action(&tid_done);
            if let Err(e) = res {
                st.set_notice(format!("重试任务失败: {e}"), "bad");
            } else {
                st.set_notice("已重新发起任务执行", "info");
                st.refresh_overview();
                st.refresh_ledger();
            }
        });
    }

    pub fn run_verify(&self, task_id: &str) {
        if !self.try_begin_lifecycle_action(task_id, "verify") {
            return;
        }
        let tid = task_id.to_string();
        let tid_done = tid.clone();
        self.set_notice("正在执行独立验证…", "info");
        self.rpc_silent::<Value, _>("verify.run", json!({"taskId": tid}), 60, move |st, res| {
            st.finish_lifecycle_action(&tid_done);
            match res {
                Ok(v) => {
                    let status = v.get("status").and_then(Value::as_str).unwrap_or("unknown");
                    let summary = v.get("summary").and_then(Value::as_str).unwrap_or("");
                    let (msg, tone) = crate::ui_copy::format_verify_run_notice(status, summary);
                    st.set_notice(msg, tone);
                    st.refresh_overview();
                    st.refresh_ledger();
                }
                Err(e) => st.set_notice(format!("验证执行失败: {e}"), "bad"),
            }
        });
    }

    pub fn set_task_archived(&self, task_id: &str, archived: bool) {
        let action = if archived { "archive" } else { "restore" };
        if !self.try_begin_lifecycle_action(task_id, action) {
            return;
        }
        let tid = task_id.to_string();
        let tid_done = tid.clone();
        self.rpc_silent::<Value, _>(
            "task.archive",
            json!({"taskId": tid, "archived": archived}),
            15,
            move |st, res| {
                st.finish_lifecycle_action(&tid_done);
                match res {
                    Ok(_) => {
                        st.set_notice(
                            if archived {
                                "任务已归档"
                            } else {
                                "任务已恢复到列表"
                            },
                            "ok",
                        );
                        st.refresh_overview();
                        st.refresh_ledger();
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        if archived && msg.contains("WORKTREE_DIRTY") {
                            st.set_notice(
                                "归档被阻止：Worktree 存在未提交或未合并改动，请先清理或在资源页强制移除",
                                "warn",
                            );
                        } else {
                            st.set_notice(
                                format!("{}失败: {msg}", if archived { "归档" } else { "恢复" }),
                                "bad",
                            );
                        }
                    }
                }
            },
        );
    }

    pub fn open_task_worktree_in_finder(&self) {
        let ledger = self.mission.ledger.get();
        let task = &ledger.task;
        let target = task
            .worktree_path
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&task.effective_cwd);
        self.open_path_in_finder(target);
    }

    pub fn remove_task_worktree(&self, task_id: &str, force: bool) {
        if task_id.is_empty() {
            return;
        }
        self.remove_worktree("", Some(task_id), force);
    }

    pub fn checkpoint_by_id(&self, checkpoint_id: &str) -> Option<Checkpoint> {
        if checkpoint_id.is_empty() {
            return None;
        }
        self.mission
            .ledger
            .get()
            .checkpoints
            .iter()
            .find(|c| c.id == checkpoint_id)
            .cloned()
    }

    pub fn checkpoint_for_verification(&self, v: &VerificationRecord) -> Option<Checkpoint> {
        let ledger = self.mission.ledger.get();
        if let Some(rid) = v.run_id.as_deref()
            && let Some(found) = ledger.checkpoints.iter().find(|c| c.run_id == rid)
        {
            return Some(found.clone());
        }
        ledger
            .checkpoints
            .iter()
            .find(|c| c.attempt == v.attempt)
            .cloned()
    }

    pub fn request_rewind(&self, cp: Checkpoint) {
        if !self.mission.ledger.get().is_git_repo {
            self.set_notice("当前工作区不是 Git 仓库，无法执行回退", "warn");
            return;
        }
        self.gates.rewind_target_checkpoint.set(Some(cp));
        self.gates.rewind_modal_open.set(true);
    }

    pub fn cancel_rewind(&self) {
        if self.gates.rewind_busy.get() {
            return;
        }
        self.gates.rewind_modal_open.set(false);
        self.gates.rewind_target_checkpoint.set(None);
    }

    pub fn confirm_rewind(&self) {
        if self.gates.rewind_busy.get() {
            return;
        }
        let tid = self.nav.selected_id.get();
        let Some(cp) = self.gates.rewind_target_checkpoint.get() else {
            return;
        };
        if tid.is_empty() || cp.id.is_empty() {
            return;
        }
        self.gates.rewind_busy.set(true);
        let attempt = cp.attempt;
        self.rpc_silent::<Value, _>(
            "task.rewind",
            json!({"taskId": tid, "checkpointId": cp.id}),
            30,
            move |st, res| {
                st.gates.rewind_busy.set(false);
                match res {
                    Ok(_) => {
                        st.gates.rewind_modal_open.set(false);
                        st.gates.rewind_target_checkpoint.set(None);
                        st.set_notice(
                            format!("已回退工作区到第 {attempt} 轮快照（对话历史已保留）"),
                            "ok",
                        );
                        st.refresh_overview();
                        st.refresh_ledger();
                        st.load_timeline();
                        st.load_diff();
                    }
                    Err(e) => {
                        st.set_notice(format!("回退失败: {e}"), "bad");
                    }
                }
            },
        );
    }

    pub fn request_fork(&self, cp: Checkpoint) {
        if !self.mission.ledger.get().is_git_repo {
            self.set_notice("当前工作区不是 Git 仓库，无法从快照分叉", "warn");
            return;
        }
        let base_title = self.mission.ledger.get().task.title.clone();
        let default_title = if base_title.trim().is_empty() {
            format!("Fork #{}", cp.attempt)
        } else {
            format!("{base_title} (Fork #{})", cp.attempt)
        };
        self.gates.fork_title.set(default_title);
        self.gates.fork_prompt.set(String::new());
        self.gates.fork_target_checkpoint.set(Some(cp));
        self.gates.fork_modal_open.set(true);
    }

    pub fn cancel_fork(&self) {
        if self.gates.fork_busy.get() {
            return;
        }
        self.gates.fork_modal_open.set(false);
        self.gates.fork_target_checkpoint.set(None);
        self.gates.fork_title.set(String::new());
        self.gates.fork_prompt.set(String::new());
    }

    pub fn confirm_fork(&self) {
        if self.gates.fork_busy.get() {
            return;
        }
        let tid = self.nav.selected_id.get();
        let Some(cp) = self.gates.fork_target_checkpoint.get() else {
            return;
        };
        if tid.is_empty() || cp.id.is_empty() {
            return;
        }
        let mut params = json!({
            "taskId": tid,
            "checkpointId": cp.id,
        });
        let title = self.gates.fork_title.get();
        if !title.trim().is_empty() {
            params["title"] = json!(title.trim());
        }
        let prompt = self.gates.fork_prompt.get();
        if !prompt.trim().is_empty() {
            params["prompt"] = json!(prompt.trim());
        }
        self.gates.fork_busy.set(true);
        let attempt = cp.attempt;
        self.rpc_silent::<Value, _>("task.fork", params, 30, move |st, res| {
            st.gates.fork_busy.set(false);
            match res {
                Ok(v) => {
                    st.gates.fork_modal_open.set(false);
                    st.gates.fork_target_checkpoint.set(None);
                    st.gates.fork_title.set(String::new());
                    st.gates.fork_prompt.set(String::new());
                    let new_id = v
                        .get("task")
                        .and_then(|t| t.get("id"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    st.set_notice(
                        format!("已从第 {attempt} 轮快照创建分叉任务（原任务未受影响）"),
                        "ok",
                    );
                    st.refresh_overview();
                    if !new_id.is_empty() {
                        st.select_task(&new_id);
                    }
                }
                Err(e) => {
                    st.set_notice(format!("分叉失败: {e}"), "bad");
                }
            }
        });
    }

    pub fn preview_capsule(&self) {
        if self.capsule.capsule_loading.get() {
            return;
        }
        let tid = self.nav.selected_id.get();
        if tid.is_empty() {
            return;
        }
        let tid_check = tid.clone();
        let driver = self.capsule.capsule_driver.get();
        let driver = if driver.is_empty() {
            "omp-rpc".to_string()
        } else {
            driver
        };
        self.capsule.capsule_loading.set(true);
        self.rpc_silent::<Value, _>(
            "context.preview",
            json!({"taskId": tid, "targetDriverKind": driver}),
            20,
            move |st, res| {
                st.capsule.capsule_loading.set(false);
                if st.nav.selected_id.get() != tid_check {
                    return;
                }
                match res {
                    Ok(v) => {
                        let md = v
                            .get("summaryMarkdown")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let est = v
                            .get("estimatedTokens")
                            .and_then(Value::as_i64)
                            .unwrap_or(0);
                        let omit = v.get("omittedCount").and_then(Value::as_i64).unwrap_or(0);
                        let preview =
                            workstation_desktop_core::format_capsule_preview(md, est, omit);
                        st.capsule.capsule_md.set(preview.markdown);
                        st.capsule.capsule_meta.set(preview.meta_text);
                    }
                    Err(e) => {
                        st.set_notice(format!("胶囊预览失败: {e}"), "bad");
                    }
                }
            },
        );
    }
}
