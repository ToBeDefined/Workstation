use super::*;

impl Supervisor {
    pub async fn cleanup_task_checkpoints(
        &self,
        state: &Arc<AppState>,
        task_id: &str,
        cwd_hint: Option<&str>,
    ) {
        let deleted = state
            .store
            .delete_task_checkpoints(task_id)
            .await
            .unwrap_or_default();
        if let Some(cwd) = cwd_hint {
            let p = std::path::Path::new(cwd);
            let refs: Vec<&str> = deleted.iter().map(|cp| cp.ref_name.as_str()).collect();
            crate::gitops::delete_checkpoint_refs(p, &refs).await;
        }
        crate::gitops::cleanup_checkpoint_dir(&self.home, task_id);
    }

    pub(crate) async fn resolve_task_worktree(
        &self,
        task: &TaskRecord,
    ) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
        if let Some(wt) = task.worktree_path.as_deref().filter(|s| !s.is_empty()) {
            let wt_path = std::path::PathBuf::from(wt);
            let repo_root = if let Some(rr) =
                task.worktree_repo_root.as_deref().filter(|s| !s.is_empty())
            {
                std::path::PathBuf::from(rr)
            } else if let Some(resolved) = crate::gitops::resolve_worktree_repo_root(&wt_path).await
            {
                resolved
            } else {
                std::path::PathBuf::from(&task.cwd)
            };
            return Some((repo_root, wt_path));
        }

        // Legacy fallback for tasks created before worktree_path persistence:
        // match effective_cwd under <home>/worktrees/<task_id>.
        let expected_wt = self.home.join("worktrees").join(&task.id);
        let eff_path = std::path::PathBuf::from(&task.effective_cwd);
        let matches_legacy = eff_path == expected_wt
            || (tokio::fs::canonicalize(&eff_path).await.ok()
                == tokio::fs::canonicalize(&expected_wt).await.ok()
                && tokio::fs::try_exists(&expected_wt).await.unwrap_or(false))
            || (task.workspace_mode == "worktree"
                && tokio::fs::try_exists(&expected_wt).await.unwrap_or(false));

        if matches_legacy {
            let repo_root =
                if let Some(rr) = task.worktree_repo_root.as_deref().filter(|s| !s.is_empty()) {
                    std::path::PathBuf::from(rr)
                } else if let Some(resolved) =
                    crate::gitops::resolve_worktree_repo_root(&expected_wt).await
                {
                    resolved
                } else {
                    std::path::PathBuf::from(&task.cwd)
                };
            return Some((repo_root, expected_wt));
        }
        None
    }

    async fn preflight_worktree_cleanup(
        &self,
        task: &TaskRecord,
        opts: WorktreeCleanupOptions,
    ) -> RpcResult<Option<(std::path::PathBuf, std::path::PathBuf)>> {
        if opts.keep_worktree {
            return Ok(None);
        }
        let Some((repo_root, wt_path)) = self.resolve_task_worktree(task).await else {
            return Ok(None);
        };
        if !opts.force && tokio::fs::try_exists(&wt_path).await.unwrap_or(false) {
            let insp = crate::gitops::inspect_worktree(Some(&repo_root), &wt_path).await;
            if !insp.clean {
                return Err(RpcError::conflict(
                    "WORKTREE_DIRTY",
                    format!(
                        "worktree has uncommitted or unmerged changes (dirty={}, untracked={}, ahead={})",
                        insp.dirty_count, insp.untracked_count, insp.ahead_of_repo_head
                    ),
                )
                .with_reason("worktree_dirty")
                .with_details(json!({
                    "taskId": task.id,
                    "worktreePath": wt_path.to_string_lossy(),
                    "repoRoot": repo_root.to_string_lossy(),
                    "dirtyCount": insp.dirty_count,
                    "untrackedCount": insp.untracked_count,
                    "stagedCount": insp.staged_count,
                    "unstagedCount": insp.unstaged_count,
                    "aheadOfRepoHead": insp.ahead_of_repo_head,
                })));
            }
        }
        Ok(Some((repo_root, wt_path)))
    }

    pub(crate) async fn cleanup_task_worktree(
        &self,
        state: &Arc<AppState>,
        task: &TaskRecord,
        opts: WorktreeCleanupOptions,
        clear_task_record: bool,
    ) -> RpcResult<Value> {
        if opts.keep_worktree {
            return Ok(json!({ "skipped": true, "reason": "keep_worktree" }));
        }
        let Some((repo_root, wt_path)) = self.resolve_task_worktree(task).await else {
            return Ok(json!({ "skipped": true, "reason": "no_worktree" }));
        };
        let res = crate::gitops::remove_worktree_safe(&repo_root, &wt_path, opts.force).await?;
        if clear_task_record && task.worktree_path.is_some() {
            state
                .store
                .patch_task(&task.id, json!({ "worktreePath": Value::Null }))
                .await
                .ok();
        }
        Ok(json!({
            "skipped": false,
            "path": wt_path.to_string_lossy(),
            "repoRoot": repo_root.to_string_lossy(),
            "removed": res.removed,
            "pruned": res.pruned,
            "alreadyMissing": res.already_missing,
        }))
    }

    pub(crate) async fn archive_task(
        &self,
        state: &Arc<AppState>,
        task_id: &str,
        archived: bool,
        opts: WorktreeCleanupOptions,
    ) -> RpcResult<Value> {
        let task = self.store_task(&state.store, task_id).await?;
        let mut worktree_cleanup = json!({ "skipped": true });
        if archived {
            let in_flight = self.is_turn_in_flight(task_id).await;
            supervisor_policy::validate_archive_transition(&task.id, &task.status, in_flight)
                .map_err(map_lifecycle_err)?;
            let _ = self.preflight_worktree_cleanup(&task, opts).await?;
            self.cleanup_task_checkpoints(state, task_id, Some(&task.effective_cwd))
                .await;
            worktree_cleanup = self.cleanup_task_worktree(state, &task, opts, true).await?;
        }
        let updated = state.store.set_task_archived(task_id, archived).await?;
        let reason = if archived {
            "task_archived"
        } else {
            "task_restored"
        };
        state.hub.publish_push(
            "overview",
            json!({ "reason": reason, "taskId": task_id, "archived": archived }),
        );
        Ok(json!({
            "ok": true,
            "taskId": task_id,
            "archived": archived,
            "archivedAt": updated.archived_at,
            "status": if archived { "archived" } else { updated.status.as_str() },
            "task": updated,
            "worktreeCleanup": worktree_cleanup,
        }))
    }

    pub(crate) async fn delete_task(
        &self,
        state: &Arc<AppState>,
        task_id: &str,
        opts: WorktreeCleanupOptions,
    ) -> RpcResult<Value> {
        let task = state
            .store
            .get_task(task_id)
            .await?
            .ok_or_else(|| RpcError::not_found("task not found"))?;
        let _ = self.preflight_worktree_cleanup(&task, opts).await?;
        if self.is_turn_in_flight(task_id).await {
            self.cancel_task(state, task_id).await.ok();
        }
        self.cleanup_task_checkpoints(state, task_id, Some(&task.effective_cwd))
            .await;
        let worktree_cleanup = self
            .cleanup_task_worktree(state, &task, opts, false)
            .await?;
        state.store.archive_or_delete_task(task_id, true).await?;
        state.hub.publish_push(
            "overview",
            json!({ "reason": "task_deleted", "taskId": task_id }),
        );
        Ok(json!({
            "ok": true,
            "taskId": task_id,
            "deleted": true,
            "worktreeCleanup": worktree_cleanup,
        }))
    }
}
