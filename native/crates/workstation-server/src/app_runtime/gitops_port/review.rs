use super::super::auth_from_actor;
use super::{ServerGitOpsPort, parse_pr_number, resolve_gitops_target};
use workstation_application::{
    ActorContext, AppError, BoxFuture, CodeHostTarget, CreateDraftPrParams,
    CreateDraftReviewRequest, CreateDraftReviewResponse, GetReviewResponse, GitHubPrListParams,
    GitHubPrQueryParams, ListReviewsResponse, ReviewChecksResponse, ReviewCommentsResponse,
    ReviewDiffResponse,
};

pub(super) fn github_create_draft_pr<'a>(
    state: &'a ServerGitOpsPort,
    params: CreateDraftPrParams,
    actor: &ActorContext,
) -> BoxFuture<'a, CreateDraftReviewResponse> {
    let auth = auth_from_actor(actor);
    Box::pin(async move {
        let cwd_arg = params.cwd.as_deref().or(params.repo_path.as_deref());
        let (canon_cwd, tid) =
            resolve_gitops_target(state, &auth, params.task_id.as_deref(), cwd_arg).await?;
        let source_branch = params.source_branch.ok_or_else(|| {
            AppError::invalid("invalid github.createDraftPr params: missing field `sourceBranch`")
        })?;
        let title = params.title.ok_or_else(|| {
            AppError::invalid("invalid github.createDraftPr params: missing field `title`")
        })?;
        let req = CreateDraftReviewRequest {
            title,
            body: params.body.unwrap_or_default(),
            base: params.target_branch,
            head: Some(source_branch),
            draft: params.draft,
            auto_merge: params.auto_merge,
        };
        let target = CodeHostTarget::Workspace(canon_cwd.clone());
        let resp = state
            .hosts
            .require("github")?
            .create_draft_review(&target, req)
            .await?;
        if let Some(ref task_id) = tid {
            let url = resp.url().unwrap_or_default();
            let number = resp.number();
            let (code, head_out, _) =
                crate::gitops::run_git(&canon_cwd, &["rev-parse", "HEAD"], 5_000).await;
            let head_sha = (code == 0)
                .then(|| head_out.trim().to_string())
                .filter(|s| !s.is_empty());
            let _ = state
                .store
                .set_task_pr_link(
                    task_id,
                    "github",
                    url,
                    number,
                    head_sha.as_deref(),
                    Some("pending"),
                )
                .await;
        }
        Ok(resp)
    })
}

pub(super) fn github_list_prs<'a>(
    state: &'a ServerGitOpsPort,
    params: GitHubPrListParams,
    actor: &ActorContext,
) -> BoxFuture<'a, ListReviewsResponse> {
    let auth = auth_from_actor(actor);
    Box::pin(async move {
        let cwd_arg = params.cwd.as_deref().or(params.repo_path.as_deref());
        let (canon_cwd, _) =
            resolve_gitops_target(state, &auth, params.task_id.as_deref(), cwd_arg).await?;
        let host = state.hosts.require("github")?;
        let target = CodeHostTarget::Workspace(canon_cwd);
        host.list_reviews(&target, params.state.as_deref(), params.limit)
            .await
    })
}

pub(super) fn github_get_pr<'a>(
    state: &'a ServerGitOpsPort,
    params: GitHubPrQueryParams,
    actor: &ActorContext,
) -> BoxFuture<'a, GetReviewResponse> {
    let auth = auth_from_actor(actor);
    Box::pin(async move {
        let cwd_arg = params.cwd.as_deref().or(params.repo_path.as_deref());
        let (canon_cwd, tid) =
            resolve_gitops_target(state, &auth, params.task_id.as_deref(), cwd_arg).await?;
        let number = parse_pr_number(params.number, params.pr_number, params.iid)?;
        let target = CodeHostTarget::Workspace(canon_cwd);
        let resp = state
            .hosts
            .require("github")?
            .get_review(&target, number)
            .await?;
        if let GetReviewResponse::Github(pr) = &resp
            && let Some(ref task_id) = tid
            && let Ok(Some(task)) = state.store.get_task(task_id).await
            && task.pr_provider.as_deref() == Some("github")
            && task.pr_number == Some(number)
            && !pr.ci_status.is_empty()
            && pr.ci_status != "none"
        {
            let _ = state
                .store
                .set_task_ci_status(
                    task_id,
                    &pr.ci_status,
                    (!pr.head_sha.is_empty()).then_some(pr.head_sha.as_str()),
                )
                .await;
        }
        Ok(resp)
    })
}

pub(super) fn github_get_pr_diff<'a>(
    state: &'a ServerGitOpsPort,
    params: GitHubPrQueryParams,
    actor: &ActorContext,
) -> BoxFuture<'a, ReviewDiffResponse> {
    let auth = auth_from_actor(actor);
    Box::pin(async move {
        let cwd_arg = params.cwd.as_deref().or(params.repo_path.as_deref());
        let (canon_cwd, _) =
            resolve_gitops_target(state, &auth, params.task_id.as_deref(), cwd_arg).await?;
        let number = parse_pr_number(params.number, params.pr_number, params.iid)?;
        let host = state.hosts.require("github")?;
        let target = CodeHostTarget::Workspace(canon_cwd);
        host.get_review_diff(&target, number).await
    })
}

pub(super) fn github_get_pr_checks<'a>(
    state: &'a ServerGitOpsPort,
    params: GitHubPrQueryParams,
    actor: &ActorContext,
) -> BoxFuture<'a, ReviewChecksResponse> {
    let auth = auth_from_actor(actor);
    Box::pin(async move {
        let cwd_arg = params.cwd.as_deref().or(params.repo_path.as_deref());
        let (canon_cwd, tid) =
            resolve_gitops_target(state, &auth, params.task_id.as_deref(), cwd_arg).await?;
        let number = parse_pr_number(params.number, params.pr_number, params.iid)?;
        let target = CodeHostTarget::Workspace(canon_cwd);
        let resp = state
            .hosts
            .require("github")?
            .get_review_checks(&target, number)
            .await?;
        if let Some(ref task_id) = tid
            && let Ok(Some(task)) = state.store.get_task(task_id).await
            && task.pr_provider.as_deref() == Some("github")
            && task.pr_number == Some(number)
        {
            let _ = state
                .store
                .set_task_ci_status(task_id, &resp.summary.ci_status, None)
                .await;
        }
        Ok(resp)
    })
}

pub(super) fn github_get_pr_comments<'a>(
    state: &'a ServerGitOpsPort,
    params: GitHubPrQueryParams,
    actor: &ActorContext,
) -> BoxFuture<'a, ReviewCommentsResponse> {
    let auth = auth_from_actor(actor);
    Box::pin(async move {
        let cwd_arg = params.cwd.as_deref().or(params.repo_path.as_deref());
        let (canon_cwd, _) =
            resolve_gitops_target(state, &auth, params.task_id.as_deref(), cwd_arg).await?;
        let number = parse_pr_number(params.number, params.pr_number, params.iid)?;
        let host = state.hosts.require("github")?;
        let target = CodeHostTarget::Workspace(canon_cwd);
        host.get_review_comments(&target, number).await
    })
}
