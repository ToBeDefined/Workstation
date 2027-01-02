use super::super::{app_err_from_rpc, auth_from_actor};
use super::{
    ServerGitOpsPort, from_inner_json, repo_cwd, resolve_git_trust_options, resolve_gitops_target,
};
use crate::types::{RepoCommitRequest, RepoPushRequest, RpcError};
use workstation_application::{
    ActorContext, AppError, BoxFuture, DiffFileEntry, RepoApplyToBaseParams,
    RepoApplyToBaseResponse, RepoBranchInfo, RepoCommitParams, RepoCommitResponse,
    RepoDiffFileParams, RepoDiffParams, RepoDiffResponse, RepoDiffSummary, RepoFileParams,
    RepoFileResponse, RepoPushParams, RepoPushResponse, RepoTreeParams, RepoTreeResponse,
};

pub(super) fn repo_diff<'a>(
    state: &'a ServerGitOpsPort,
    params: RepoDiffParams,
    actor: &ActorContext,
) -> BoxFuture<'a, RepoDiffResponse> {
    let auth = auth_from_actor(actor);
    Box::pin(async move {
        let mode =
            crate::gitops::RepoDiffMode::parse(params.mode.as_deref()).map_err(app_err_from_rpc)?;
        let cwd = if let Some(c) = repo_cwd(&params.cwd, &params.repo_path) {
            c.to_string()
        } else if let Some(tid) = params.task_id.as_deref() {
            state
                .store
                .get_task(tid)
                .await
                .map_err(app_err_from_rpc)?
                .ok_or_else(|| AppError::not_found("task not found"))?
                .effective_cwd
        } else {
            ".".into()
        };
        let canon_cwd =
            crate::workspace::resolve_workspace_root(&state.roots, &state.store, &auth, &cwd)
                .await
                .map_err(app_err_from_rpc)?;
        let selected_path = match params
            .selected_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw) => {
                let norm = crate::gitops::validate_repo_rel_path(&canon_cwd, raw)
                    .map_err(app_err_from_rpc)?;
                if crate::drivers::has_sensitive_dir_component(std::path::Path::new(&norm)) {
                    return Err(app_err_from_rpc(
                        RpcError::forbidden("sensitive path rejected")
                            .with_reason("sensitive_path"),
                    ));
                }
                Some(norm)
            }
            None => None,
        };
        let (files, patch, summary) =
            crate::gitops::repo_diff_with_options(&canon_cwd, mode, selected_path.as_deref())
                .await
                .map_err(app_err_from_rpc)?;
        Ok(RepoDiffResponse {
            files,
            patch,
            summary: from_inner_json::<RepoDiffSummary>(summary)?,
        })
    })
}

pub(super) fn repo_diff_file<'a>(
    state: &'a ServerGitOpsPort,
    params: RepoDiffFileParams,
    actor: &ActorContext,
) -> BoxFuture<'a, DiffFileEntry> {
    let auth = auth_from_actor(actor);
    Box::pin(async move {
        let path = params
            .path
            .as_deref()
            .ok_or_else(|| AppError::invalid("path required"))?;
        let cwd_arg = repo_cwd(&params.cwd, &params.repo_path);
        let (canon_cwd, _) =
            resolve_gitops_target(state, &auth, params.task_id.as_deref(), cwd_arg).await?;
        crate::gitops::repo_diff_file(&canon_cwd, path)
            .await
            .map_err(app_err_from_rpc)
    })
}

pub(super) fn repo_branch_info<'a>(
    state: &'a ServerGitOpsPort,
    params: RepoDiffParams,
    actor: &ActorContext,
) -> BoxFuture<'a, RepoBranchInfo> {
    let auth = auth_from_actor(actor);
    Box::pin(async move {
        let cwd_arg = repo_cwd(&params.cwd, &params.repo_path);
        let (canon_cwd, tid) =
            resolve_gitops_target(state, &auth, params.task_id.as_deref(), cwd_arg).await?;
        crate::gitops::repo_branch_info(&canon_cwd, tid.as_deref())
            .await
            .map_err(app_err_from_rpc)
    })
}

pub(super) fn repo_commit<'a>(
    state: &'a ServerGitOpsPort,
    params: RepoCommitParams,
    actor: &ActorContext,
) -> BoxFuture<'a, RepoCommitResponse> {
    let auth = auth_from_actor(actor);
    Box::pin(async move {
        let cwd_arg = repo_cwd(&params.cwd, &params.repo_path);
        let (canon_cwd, _) =
            resolve_gitops_target(state, &auth, params.task_id.as_deref(), cwd_arg).await?;
        let message = params.message.ok_or_else(|| {
            AppError::invalid("invalid repo.commit params: missing field `message`")
        })?;
        let req = RepoCommitRequest {
            task_id: params.task_id,
            cwd: params.cwd,
            repo_path: params.repo_path,
            message,
            branch: params.branch,
            paths: params.paths,
            stage_all: params.stage_all,
        };
        let trust = resolve_git_trust_options(state).await;
        let r = crate::gitops::repo_commit_with_options(&canon_cwd, &req, trust)
            .await
            .map_err(app_err_from_rpc)?;
        Ok(RepoCommitResponse {
            ok: r.ok,
            branch: r.branch,
            commit_sha: r.commit_sha,
            short_sha: r.short_sha,
            message: r.message,
            created_branch: r.created_branch,
            committed_files: r.committed_files,
        })
    })
}

pub(super) fn repo_push<'a>(
    state: &'a ServerGitOpsPort,
    params: RepoPushParams,
    actor: &ActorContext,
) -> BoxFuture<'a, RepoPushResponse> {
    let auth = auth_from_actor(actor);
    Box::pin(async move {
        let cwd_arg = repo_cwd(&params.cwd, &params.repo_path);
        let (canon_cwd, _) =
            resolve_gitops_target(state, &auth, params.task_id.as_deref(), cwd_arg).await?;
        let req = RepoPushRequest {
            task_id: params.task_id,
            cwd: params.cwd,
            repo_path: params.repo_path,
            remote: params.remote,
            branch: params.branch,
            force: params.force,
            force_with_lease: params.force_with_lease,
        };
        let trust = resolve_git_trust_options(state).await;
        let r = crate::gitops::repo_push_with_options(&canon_cwd, &req, trust)
            .await
            .map_err(app_err_from_rpc)?;
        Ok(RepoPushResponse {
            ok: r.ok,
            remote: r.remote,
            branch: r.branch,
            upstream: r.upstream,
            output: r.output,
        })
    })
}

pub(super) fn repo_apply_to_base<'a>(
    state: &'a ServerGitOpsPort,
    params: RepoApplyToBaseParams,
    actor: &ActorContext,
) -> BoxFuture<'a, RepoApplyToBaseResponse> {
    let auth = auth_from_actor(actor);
    Box::pin(async move {
        let task_id = params.task_id.trim();
        if task_id.is_empty() {
            return Err(AppError::invalid("taskId required"));
        }
        let task = state
            .store
            .get_task(task_id)
            .await
            .map_err(app_err_from_rpc)?
            .ok_or_else(|| AppError::not_found("task not found"))?;
        if task.workspace_mode != "worktree" {
            return Err(AppError::invalid_with_reason(
                format!(
                    "task '{}' is running in '{}' mode, not 'worktree' mode",
                    task.id, task.workspace_mode
                ),
                "not_worktree_task",
            ));
        }
        let canon_base =
            crate::workspace::resolve_workspace_root(&state.roots, &state.store, &auth, &task.cwd)
                .await
                .map_err(app_err_from_rpc)?;
        let eff = task.effective_cwd.trim();
        let wt_root = state.home.join("worktrees");
        let canon_wt = if let (Ok(canon_eff), Ok(canon_wt_root)) =
            (std::fs::canonicalize(eff), std::fs::canonicalize(&wt_root))
            && canon_eff.starts_with(&canon_wt_root)
            && !crate::drivers::has_sensitive_dir_component(&canon_eff)
        {
            canon_eff
        } else {
            crate::workspace::resolve_workspace_root(&state.roots, &state.store, &auth, eff)
                .await
                .map_err(app_err_from_rpc)?
        };
        let trust = resolve_git_trust_options(state).await;
        let r =
            crate::gitops::repo_apply_to_base_with_options(&canon_wt, &canon_base, &task.id, trust)
                .await
                .map_err(app_err_from_rpc)?;
        Ok(RepoApplyToBaseResponse {
            ok: r.ok,
            task_id: r.task_id,
            worktree_path: r.worktree_path,
            base_path: r.base_path,
            applied_files: r.applied_files,
            untracked_files: r.untracked_files,
            additions: r.additions,
            deletions: r.deletions,
            worktree_kept: r.worktree_kept,
        })
    })
}

pub(super) fn repo_tree<'a>(
    state: &'a ServerGitOpsPort,
    params: RepoTreeParams,
    actor: &ActorContext,
) -> BoxFuture<'a, RepoTreeResponse> {
    let auth = auth_from_actor(actor);
    Box::pin(async move {
        let cwd = repo_cwd(&params.cwd, &params.repo_path)
            .ok_or_else(|| AppError::invalid("cwd required"))?;
        let sub = params.subdir.as_deref().unwrap_or("");
        let lim = params.limit.unwrap_or(300);
        let canon_cwd =
            crate::workspace::resolve_workspace_root(&state.roots, &state.store, &auth, cwd)
                .await
                .map_err(app_err_from_rpc)?;
        let raw = crate::gitops::repo_tree(&canon_cwd, sub, lim, &state.home)
            .await
            .map_err(app_err_from_rpc)?;
        from_inner_json(raw)
    })
}

pub(super) fn repo_file<'a>(
    state: &'a ServerGitOpsPort,
    params: RepoFileParams,
    actor: &ActorContext,
) -> BoxFuture<'a, RepoFileResponse> {
    let auth = auth_from_actor(actor);
    Box::pin(async move {
        let cwd_arg = repo_cwd(&params.cwd, &params.repo_path);
        let cwd = cwd_arg.ok_or_else(|| AppError::invalid("cwd required"))?;
        let rel = params
            .path
            .as_deref()
            .ok_or_else(|| AppError::invalid("path required"))?;
        let canon_cwd =
            crate::workspace::resolve_workspace_root(&state.roots, &state.store, &auth, cwd)
                .await
                .map_err(app_err_from_rpc)?;
        let raw = crate::gitops::repo_read_file(&canon_cwd, rel, &state.home)
            .await
            .map_err(app_err_from_rpc)?;
        from_inner_json(raw)
    })
}
