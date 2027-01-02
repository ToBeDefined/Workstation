use crate::AppState;
use crate::types::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use workstation_protocol::{
    WorktreePruneInput, WorktreePruneResponse, WorktreeRemoveByPathResponse,
    WorktreeRemoveByTaskResponse, WorktreeRemoveInput, WorktreeRemoveResponse,
};

pub(super) async fn execute_worktree_remove(
    state: &Arc<AppState>,
    params: &WorktreeRemoveInput,
) -> RpcResult<WorktreeRemoveResponse> {
    let task_id = params.task_id.as_deref();
    let raw_path = params.path.as_deref();
    let force = params.force;

    if let Some(tid) = task_id {
        let task = state
            .store
            .get_task(tid)
            .await?
            .ok_or_else(|| RpcError::not_found("task not found"))?;
        if state.supervisor.is_turn_in_flight(tid).await {
            return Err(RpcError::conflict(
                "TASK_ACTIVE",
                "cannot remove worktree while task turn is in flight",
            ));
        }
        let opts = crate::supervisor::WorktreeCleanupOptions {
            force,
            keep_worktree: false,
        };
        let cleanup = state
            .supervisor
            .cleanup_task_worktree(state, &task, opts, true)
            .await?;
        state.hub.publish_push(
            "overview",
            json!({ "reason": "worktree_removed", "taskId": tid }),
        );
        return Ok(WorktreeRemoveResponse::ByTask(
            WorktreeRemoveByTaskResponse {
                ok: true,
                task_id: tid.to_string(),
                cleanup,
            },
        ));
    }

    let path_str = raw_path.ok_or_else(|| RpcError::invalid("taskId or path required"))?;
    let wt_path = PathBuf::from(path_str);
    let worktrees_root = PathBuf::from(&state.config.home).join("worktrees");
    let canon_root = tokio::fs::canonicalize(&worktrees_root)
        .await
        .unwrap_or_else(|_| worktrees_root.clone());
    let canon_target = tokio::fs::canonicalize(&wt_path)
        .await
        .unwrap_or_else(|_| wt_path.clone());
    if !canon_target.starts_with(&canon_root) || canon_target == canon_root {
        return Err(RpcError::forbidden(
            "worktree path must be inside workstation worktrees directory",
        )
        .with_reason("worktree_path_forbidden"));
    }

    // If a task owns this worktree, guard against active turns and clear its metadata after removal.
    let tasks = state
        .store
        .list_tasks_with_archive(
            None,
            crate::store::ArchiveFilter::IncludeAll,
            200,
            None,
            None,
        )
        .await
        .unwrap_or_default();
    let owner = tasks.iter().find(|t| {
        t.worktree_path
            .as_deref()
            .is_some_and(|p| Path::new(p) == wt_path || Path::new(p) == canon_target)
            || Path::new(&t.effective_cwd) == wt_path
            || Path::new(&t.effective_cwd) == canon_target
    });
    if let Some(t) = owner
        && state.supervisor.is_turn_in_flight(&t.id).await
    {
        return Err(RpcError::conflict(
            "TASK_ACTIVE",
            "cannot remove worktree while task turn is in flight",
        ));
    }

    let repo_root = params.repo_root.as_deref().map(PathBuf::from).or_else(|| {
        owner
            .and_then(|t| t.worktree_repo_root.as_deref())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    });
    let repo_root = match repo_root {
        Some(r) => r,
        None => crate::gitops::resolve_worktree_repo_root(&wt_path)
            .await
            .or_else(|| owner.map(|t| PathBuf::from(&t.cwd)))
            .unwrap_or_else(|| wt_path.clone()),
    };

    let res = crate::gitops::remove_worktree_safe(&repo_root, &wt_path, force).await?;
    if let Some(t) = owner
        && t.worktree_path.is_some()
    {
        state
            .store
            .patch_task(&t.id, json!({ "worktreePath": Value::Null }))
            .await
            .ok();
    }
    state.hub.publish_push(
        "overview",
        json!({ "reason": "worktree_removed", "path": wt_path.to_string_lossy() }),
    );
    Ok(WorktreeRemoveResponse::ByPath(
        WorktreeRemoveByPathResponse {
            ok: true,
            path: wt_path.to_string_lossy().into_owned(),
            repo_root: repo_root.to_string_lossy().into_owned(),
            removed: res.removed,
            pruned: res.pruned,
            already_missing: res.already_missing,
        },
    ))
}

pub(super) async fn execute_worktree_prune(
    state: &Arc<AppState>,
    params: &WorktreePruneInput,
) -> RpcResult<WorktreePruneResponse> {
    use std::collections::BTreeSet;

    let mut repos: BTreeSet<PathBuf> = BTreeSet::new();
    let mut cleared_tasks: Vec<String> = Vec::new();

    if let Some(rr) = params.repo_root.as_deref() {
        repos.insert(PathBuf::from(rr));
    } else {
        let tasks = state
            .store
            .list_tasks_with_archive(
                None,
                crate::store::ArchiveFilter::IncludeAll,
                200,
                None,
                None,
            )
            .await
            .unwrap_or_default();
        for t in &tasks {
            if let Some(rr) = t.worktree_repo_root.as_deref().filter(|s| !s.is_empty()) {
                repos.insert(PathBuf::from(rr));
            } else if !t.cwd.is_empty() && crate::gitops::is_git_repo(Path::new(&t.cwd)).await {
                repos.insert(PathBuf::from(&t.cwd));
            }
            if let Some(wt) = t.worktree_path.as_deref().filter(|s| !s.is_empty())
                && !tokio::fs::try_exists(wt).await.unwrap_or(false)
            {
                state
                    .store
                    .patch_task(&t.id, json!({ "worktreePath": Value::Null }))
                    .await
                    .ok();
                cleared_tasks.push(t.id.clone());
            }
        }
        let worktrees_root = PathBuf::from(&state.config.home).join("worktrees");
        if let Ok(mut rd) = tokio::fs::read_dir(&worktrees_root).await {
            while let Ok(Some(ent)) = rd.next_entry().await {
                let p = ent.path();
                if let Some(rr) = crate::gitops::resolve_worktree_repo_root(&p).await {
                    repos.insert(rr);
                }
            }
        }
    }

    let mut pruned_repos: Vec<String> = Vec::new();
    for repo in repos {
        if crate::gitops::prune_worktrees(&repo).await.is_ok() {
            pruned_repos.push(repo.to_string_lossy().into_owned());
        }
    }

    state.hub.publish_push(
        "overview",
        json!({ "reason": "worktree_pruned", "prunedRepos": pruned_repos.len() }),
    );
    Ok(WorktreePruneResponse {
        ok: true,
        pruned_repos,
        cleared_tasks,
    })
}
