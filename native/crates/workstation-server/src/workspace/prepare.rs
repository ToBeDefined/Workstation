use super::*;

pub async fn prepare_workspace(
    store: &Store,
    task: &TaskRecord,
    home: &Path,
) -> RpcResult<PreparedWorkspace> {
    let iso = task.isolation_mode.as_str();
    let cwd = PathBuf::from(&task.cwd);
    let resolved_mode = match iso {
        "worktree" | "pool" | "in-place" => iso.to_string(),
        _ => {
            // auto: single git repo with no nested .git subdirs -> worktree; explicit pool preferred if pool preferred or multi-repo.
            if gitops::is_git_repo(&cwd).await && !has_nested_git_async(&cwd).await {
                "worktree".to_string()
            } else {
                let slots = store.list_pool_slots().await;
                let has_idle = slots.iter().any(|s| s.state == "idle");
                if has_idle {
                    "pool".to_string()
                } else {
                    "in-place".to_string()
                }
            }
        }
    };

    match resolved_mode.as_str() {
        "pool" => {
            // Global lock order: pool slot (implies its slot writer lease atomically in DB) -> later device leases.
            let slot = store
                .acquire_pool_slot(&task.id, task.pool_slot_id.clone(), 30 * 60_000)
                .await?;
            Ok(PreparedWorkspace {
                effective_cwd: slot.root_path.clone(),
                workspace_mode: "pool".into(),
                pool_slot_id: Some(slot.id.clone()),
                worktree_repo_root: None,
                worktree_path: None,
                writer_scope: format!("slot:{}", slot.id),
                lease_holder: task.id.clone(),
                family_shared: false,
            })
        }
        "worktree" => {
            // Acquire canonical repo lease scope for metadata then create isolated worktree path and release repo lock?
            // Worktrees have separate directories; mutual exclusion is by worktree path, branch/checkout isolation via git.
            let repo_root_out =
                gitops::run_git(&cwd, &["rev-parse", "--show-toplevel"], 10_000).await;
            let repo_root = repo_root_out.1.trim().to_string();
            let repo_root_path = if repo_root.is_empty() {
                cwd.clone()
            } else {
                PathBuf::from(&repo_root)
            };
            let wt_dir = home.join("worktrees").join(&task.id);
            if tokio::fs::try_exists(&wt_dir).await.unwrap_or(false) {
                return Ok(PreparedWorkspace {
                    effective_cwd: wt_dir.to_string_lossy().into_owned(),
                    workspace_mode: "worktree".into(),
                    pool_slot_id: None,
                    worktree_repo_root: Some(repo_root_path.to_string_lossy().into_owned()),
                    worktree_path: Some(wt_dir.to_string_lossy().into_owned()),
                    writer_scope: format!("wt:{}", task.id),
                    lease_holder: task.id.clone(),
                    family_shared: false,
                });
            }
            let t = gitops::create_worktree(&repo_root_path, &wt_dir).await?;
            Ok(PreparedWorkspace {
                effective_cwd: t.clone(),
                workspace_mode: "worktree".into(),
                pool_slot_id: None,
                worktree_repo_root: Some(repo_root_path.to_string_lossy().into_owned()),
                worktree_path: Some(t.clone()),
                writer_scope: format!("wt:{}", task.id),
                lease_holder: task.id.clone(),
                family_shared: false,
            })
        }
        _ => {
            let canon = tokio::fs::canonicalize(&cwd).await.unwrap_or(cwd);
            let scope = format!("repo:{}", canon.to_string_lossy());
            let holder = task
                .parent_task_id
                .clone()
                .unwrap_or_else(|| task.id.clone());
            store
                .acquire_writer_lease(&scope, &holder, 30 * 60_000)
                .await?;
            Ok(PreparedWorkspace {
                effective_cwd: canon.to_string_lossy().into_owned(),
                workspace_mode: "in-place".into(),
                pool_slot_id: None,
                worktree_repo_root: None,
                worktree_path: None,
                writer_scope: scope,
                lease_holder: holder,
                family_shared: task.parent_task_id.is_some(),
            })
        }
    }
}

async fn has_nested_git_async(cwd: &Path) -> bool {
    let cwd_owned = cwd.to_path_buf();
    tokio::task::spawn_blocking(move || has_nested_git(&cwd_owned))
        .await
        .unwrap_or(false)
}

fn has_nested_git(cwd: &Path) -> bool {
    if cwd.join(".gitmodules").exists() {
        return true;
    }
    if let Ok(rd) = std::fs::read_dir(cwd) {
        let mut count_git = 0;
        for e in rd.flatten().take(80) {
            let p = e.path();
            if p.join(".git").exists() {
                count_git += 1;
                if count_git >= 2 {
                    return true;
                }
            }
        }
    }
    false
}

pub(crate) async fn release_workspace(
    store: &Store,
    ws: &PreparedWorkspace,
    _task_id: &str,
    _success: bool,
) {
    match ws.workspace_mode.as_str() {
        "pool" => {
            if let Some(sid) = &ws.pool_slot_id {
                let _ = store.release_pool_slot(sid, &ws.lease_holder, false).await;
            }
        }
        "in-place" => {
            if !ws.family_shared {
                let _ = store
                    .release_writer_lease(&ws.writer_scope, &ws.lease_holder)
                    .await;
            }
        }
        "worktree" => {
            let _ = store
                .release_writer_lease(&ws.writer_scope, &ws.lease_holder)
                .await;
        }
        _ => {}
    }
}

pub(crate) async fn renew_workspace_lease(store: &Store, ws: &PreparedWorkspace, task_id: &str) {
    let exp = now_ms() + 30 * 60_000;
    let _ = store
        .renew_workspace_lease(
            &ws.writer_scope,
            &ws.lease_holder,
            task_id,
            ws.pool_slot_id.clone(),
            exp,
        )
        .await;
}
