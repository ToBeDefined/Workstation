use super::super::auth_from_actor;
use super::{ServerGitOpsPort, app_err_from_rpc, from_inner_json, resolve_gitops_target};
use workstation_application::{
    ActorContext, AppError, BoxFuture, RepoDiscardResponse, RepoHunkParams, RepoPathActionResponse,
    RepoStageParams,
};

pub(super) fn repo_stage<'a>(
    state: &'a ServerGitOpsPort,
    params: RepoStageParams,
    actor: &ActorContext,
) -> BoxFuture<'a, RepoPathActionResponse> {
    let auth = auth_from_actor(actor);
    Box::pin(async move {
        let path = params
            .path
            .ok_or_else(|| AppError::invalid("path required"))?;
        let cwd_arg = params.cwd.as_deref().or(params.repo_path.as_deref());
        let (canon_cwd, _) =
            resolve_gitops_target(state, &auth, params.task_id.as_deref(), cwd_arg).await?;
        let raw = crate::gitops::repo_stage(&canon_cwd, &path)
            .await
            .map_err(app_err_from_rpc)?;
        from_inner_json(raw)
    })
}

pub(super) fn repo_unstage<'a>(
    state: &'a ServerGitOpsPort,
    params: RepoStageParams,
    actor: &ActorContext,
) -> BoxFuture<'a, RepoPathActionResponse> {
    let auth = auth_from_actor(actor);
    Box::pin(async move {
        let path = params
            .path
            .ok_or_else(|| AppError::invalid("path required"))?;
        let cwd_arg = params.cwd.as_deref().or(params.repo_path.as_deref());
        let (canon_cwd, _) =
            resolve_gitops_target(state, &auth, params.task_id.as_deref(), cwd_arg).await?;
        let raw = crate::gitops::repo_unstage(&canon_cwd, &path)
            .await
            .map_err(app_err_from_rpc)?;
        from_inner_json(raw)
    })
}

pub(super) fn repo_discard<'a>(
    state: &'a ServerGitOpsPort,
    params: RepoStageParams,
    actor: &ActorContext,
) -> BoxFuture<'a, RepoDiscardResponse> {
    let auth = auth_from_actor(actor);
    Box::pin(async move {
        let path = params
            .path
            .ok_or_else(|| AppError::invalid("path required"))?;
        let cwd_arg = params.cwd.as_deref().or(params.repo_path.as_deref());
        let (canon_cwd, tid) =
            resolve_gitops_target(state, &auth, params.task_id.as_deref(), cwd_arg).await?;
        let protected_paths = if let Some(ref task_id) = tid {
            state
                .store
                .get_task(task_id)
                .await
                .map_err(app_err_from_rpc)?
                .map(|t| t.protected_paths)
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let raw = crate::gitops::repo_discard(&canon_cwd, &path, &protected_paths)
            .await
            .map_err(app_err_from_rpc)?;
        from_inner_json(raw)
    })
}

pub(super) fn repo_stage_hunk<'a>(
    state: &'a ServerGitOpsPort,
    params: RepoHunkParams,
    actor: &ActorContext,
) -> BoxFuture<'a, RepoPathActionResponse> {
    let auth = auth_from_actor(actor);
    Box::pin(async move {
        let path = params
            .path
            .ok_or_else(|| AppError::invalid("path required"))?;
        let patch = params
            .patch
            .ok_or_else(|| AppError::invalid("patch required"))?;
        let cwd_arg = params.cwd.as_deref().or(params.repo_path.as_deref());
        let (canon_cwd, _) =
            resolve_gitops_target(state, &auth, params.task_id.as_deref(), cwd_arg).await?;
        let raw = crate::gitops::repo_stage_hunk(&canon_cwd, &path, &patch)
            .await
            .map_err(app_err_from_rpc)?;
        from_inner_json(raw)
    })
}

pub(super) fn repo_unstage_hunk<'a>(
    state: &'a ServerGitOpsPort,
    params: RepoHunkParams,
    actor: &ActorContext,
) -> BoxFuture<'a, RepoPathActionResponse> {
    let auth = auth_from_actor(actor);
    Box::pin(async move {
        let path = params
            .path
            .ok_or_else(|| AppError::invalid("path required"))?;
        let patch = params
            .patch
            .ok_or_else(|| AppError::invalid("patch required"))?;
        let cwd_arg = params.cwd.as_deref().or(params.repo_path.as_deref());
        let (canon_cwd, _) =
            resolve_gitops_target(state, &auth, params.task_id.as_deref(), cwd_arg).await?;
        let raw = crate::gitops::repo_unstage_hunk(&canon_cwd, &path, &patch)
            .await
            .map_err(app_err_from_rpc)?;
        from_inner_json(raw)
    })
}

pub(super) fn repo_discard_hunk<'a>(
    state: &'a ServerGitOpsPort,
    params: RepoHunkParams,
    actor: &ActorContext,
) -> BoxFuture<'a, RepoPathActionResponse> {
    let auth = auth_from_actor(actor);
    Box::pin(async move {
        let path = params
            .path
            .ok_or_else(|| AppError::invalid("path required"))?;
        let patch = params
            .patch
            .ok_or_else(|| AppError::invalid("patch required"))?;
        let cwd_arg = params.cwd.as_deref().or(params.repo_path.as_deref());
        let (canon_cwd, tid) =
            resolve_gitops_target(state, &auth, params.task_id.as_deref(), cwd_arg).await?;
        let protected_paths = if let Some(ref task_id) = tid {
            state
                .store
                .get_task(task_id)
                .await
                .map_err(app_err_from_rpc)?
                .map(|t| t.protected_paths)
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let raw = crate::gitops::repo_discard_hunk(&canon_cwd, &path, &patch, &protected_paths)
            .await
            .map_err(app_err_from_rpc)?;
        from_inner_json(raw)
    })
}
