use super::*;

impl Supervisor {
    pub async fn fork_task(
        self: &Arc<Self>,
        state: &Arc<AppState>,
        task_id: &str,
        checkpoint_id: &str,
        opts: ForkTaskOptions,
    ) -> RpcResult<Value> {
        let task = state
            .store
            .get_task(task_id)
            .await?
            .ok_or_else(|| RpcError::not_found("task not found"))?;
        let cp = state
            .store
            .get_checkpoint(checkpoint_id)
            .await?
            .ok_or_else(|| RpcError::not_found("checkpoint not found"))?;
        if cp.task_id != task_id {
            return Err(
                RpcError::invalid("checkpoint does not belong to the requested task")
                    .with_reason("checkpoint_task_mismatch"),
            );
        }
        let eff_cwd = std::path::PathBuf::from(&task.effective_cwd);
        if !crate::gitops::is_git_repo(&eff_cwd).await {
            return Err(
                RpcError::invalid("workspace is not a git repository").with_reason("not_git_repo")
            );
        }

        let (code, root_out, err) =
            crate::gitops::run_git(&eff_cwd, &["rev-parse", "--show-toplevel"], 10_000).await;
        if code != 0 || root_out.trim().is_empty() {
            return Err(RpcError::new(
                "WORKSPACE_ERROR",
                format!("git rev-parse --show-toplevel failed: {}", err.trim()),
            ));
        }
        let repo_root = std::path::PathBuf::from(root_out.trim());

        let target_driver = opts
            .driver_kind
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&task.driver_kind)
            .to_string();
        let fork_title = opts
            .title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| truncate_chars(s, 300))
            .unwrap_or_else(|| {
                truncate_chars(&format!("{} (Fork #{})", task.title, cp.attempt), 300)
            });
        let fork_mode = if task.mode == "workflow" {
            "autonomy".to_string()
        } else {
            task.mode.clone()
        };

        let launch_req = LaunchRequest {
            goal: task.objective.clone(),
            title: Some(fork_title),
            mode: Some(fork_mode.clone()),
            cwd: Some(task.cwd.clone()),
            driver_kind: Some(target_driver.clone()),
            isolation_mode: Some("worktree".to_string()),
            autonomy_profile: Some(task.autonomy_profile.clone()),
            verify_commands: task.verify_commands.clone(),
            protected_paths: task.protected_paths.clone(),
            acceptance_contract: None,
            budget_usd: task.budget_usd,
            max_attempts: Some(task.max_attempts),
            idempotency_key: None,
            auto_start: false,
            parent_task_id: None,
            pool_slot_id: None,
            driver_command: None,
            model: task.model.clone(),
            reasoning_effort: task.reasoning_effort.clone(),
            plan_mode: false,
            mobile: None,
            workflow_spec: None,
            template_id: None,
            template_version: None,
            workflow_layout: None,
            mcp_servers: state.store.get_task_mcp_servers(&task.id).await,
            attachments: vec![],
        };

        let (created_task, _) = state.store.create_task(&launch_req, &fork_mode).await?;
        let wt_dir = self.home.join("worktrees").join(&created_task.id);
        let wt_path = match crate::gitops::create_worktree_from_tree(
            &repo_root,
            &wt_dir,
            &self.home,
            &created_task.id,
            &cp.tree_oid,
        )
        .await
        {
            Ok(path) => path,
            Err(err) => {
                let _ = state
                    .store
                    .archive_or_delete_task(&created_task.id, true)
                    .await;
                return Err(err);
            }
        };

        let repo_root_str = repo_root.to_string_lossy().into_owned();
        let forked_task = match state
            .store
            .record_task_forked(
                &created_task.id,
                &wt_path,
                &repo_root_str,
                &task.id,
                &cp.id,
                cp.attempt,
                &cp.tree_oid,
            )
            .await
        {
            Ok(t) => t,
            Err(err) => {
                crate::gitops::remove_worktree(&repo_root, &wt_dir).await;
                if wt_dir.exists() {
                    let _ = std::fs::remove_dir_all(&wt_dir);
                }
                let _ = state
                    .store
                    .archive_or_delete_task(&created_task.id, true)
                    .await;
                return Err(err);
            }
        };

        if opts.authorize_local {
            self.authorize_local_task(&forked_task.id);
        }

        let cap = crate::capsule::build_capsule_at_attempt(
            &state.store,
            &task,
            &target_driver,
            Some(cp.attempt),
            Some(std::path::Path::new(&wt_path)),
        )
        .await;
        state
            .store
            .save_capsule(
                &forked_task.id,
                &task.driver_kind,
                &target_driver,
                &cap.summary_markdown,
                cap.estimated_tokens,
                cap.omitted_count,
                &cap.capsule,
            )
            .await
            .ok();

        let opening_context = format!(
            "你正在从任务 `{}` 的第 {} 轮检查点（`{}`）分叉出的独立工作区中继续开发。以下是截至该检查点的上下文胶囊：\n\n{}",
            task.id, cp.attempt, cp.id, cap.summary_markdown
        );
        let user_prompt = opts
            .prompt
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let started = if let Some(prompt_text) = user_prompt {
            let first_prompt = format!("{opening_context}\n\n## 用户新指令\n{prompt_text}");
            self.spawn_loop(state.clone(), &forked_task.id, Some(first_prompt))
                .await?
        } else {
            state
                .store
                .enqueue_steer(&forked_task.id, &opening_context, "auto")
                .await
                .ok();
            false
        };

        state.hub.publish_push(
            "overview",
            json!({
                "reason": "task_forked",
                "taskId": forked_task.id,
                "forkedFromTaskId": task.id,
                "forkedFromCheckpointId": cp.id,
            }),
        );

        Ok(json!({
            "ok": true,
            "task": forked_task,
            "forkedFromTaskId": task.id,
            "forkedFromCheckpointId": cp.id,
            "worktreePath": wt_path,
            "started": started,
            "estimatedTokens": cap.estimated_tokens,
        }))
    }
}
