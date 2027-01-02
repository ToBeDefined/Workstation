use super::super::app_err_from_rpc;
use super::{ServerGitOpsPort, from_inner_json};
use workstation_application::{
    BoxFuture, CodeHostTarget, GetReviewResponse, GitlabConfigResponse, GitlabCreateReviewResponse,
    ListProjectsResponse, ListReviewsResponse, ReviewDiffResponse, TestConnectionResponse,
};

pub(super) fn gitlab_list_mrs<'a>(
    state: &'a ServerGitOpsPort,
    project_id: &str,
    state_filter: Option<String>,
) -> BoxFuture<'a, ListReviewsResponse> {
    let pid = project_id.to_string();
    Box::pin(async move {
        let host = state.hosts.require("gitlab")?;
        host.list_reviews(&CodeHostTarget::Project(pid), state_filter.as_deref(), None)
            .await
    })
}

pub(super) fn gitlab_get_mr_diff<'a>(
    state: &'a ServerGitOpsPort,
    project_id: &str,
    iid: i64,
) -> BoxFuture<'a, ReviewDiffResponse> {
    let target = CodeHostTarget::Project(project_id.to_owned());
    Box::pin(async move {
        let host = state.hosts.require("gitlab")?;
        host.get_review_diff(&target, iid).await
    })
}

pub(super) fn gitlab_create_draft_mr<'a>(
    state: &'a ServerGitOpsPort,
    project_id: &str,
    source_branch: &str,
    target_branch: &str,
    title: &str,
    description: &str,
    task_id: Option<String>,
) -> BoxFuture<'a, GitlabCreateReviewResponse> {
    let pid = project_id.to_string();
    let sb = source_branch.to_string();
    let tb = target_branch.to_string();
    let title_s = title.to_string();
    let desc = description.to_string();
    Box::pin(async move {
        let raw = state
            .gitlab
            .create_draft_mr(&pid, &sb, &tb, &title_s, &desc)
            .await
            .map_err(app_err_from_rpc)?;
        let created: GitlabCreateReviewResponse = from_inner_json(raw)?;
        if let Some(tid) = task_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let url = created.web_url.as_deref().unwrap_or("");
            let _ = state
                .store
                .set_task_pr_link(
                    tid,
                    "gitlab",
                    url,
                    created.iid,
                    created.sha.as_deref(),
                    None,
                )
                .await;
        }
        Ok(created)
    })
}

pub(super) fn gitlab_get_config<'a>(
    state: &'a ServerGitOpsPort,
) -> BoxFuture<'a, GitlabConfigResponse> {
    Box::pin(async move {
        let raw = state.gitlab.public_config().await;
        from_inner_json(raw)
    })
}

pub(super) fn gitlab_set_config<'a>(
    state: &'a ServerGitOpsPort,
    base_url: Option<String>,
    token: Option<String>,
) -> BoxFuture<'a, GitlabConfigResponse> {
    Box::pin(async move {
        if let Some(u) = base_url.as_deref().filter(|s| !s.trim().is_empty()) {
            state
                .gitlab
                .set_base_url(u)
                .await
                .map_err(app_err_from_rpc)?;
        }
        if let Some(t) = token.as_deref() {
            state.gitlab.save_token(t).await.map_err(app_err_from_rpc)?;
        }
        let raw = state.gitlab.public_config().await;
        from_inner_json(raw)
    })
}

pub(super) fn gitlab_test_connection<'a>(
    state: &'a ServerGitOpsPort,
) -> BoxFuture<'a, TestConnectionResponse> {
    Box::pin(async move {
        let host = state.hosts.require("gitlab")?;
        host.test_connection().await
    })
}

pub(super) fn gitlab_list_projects<'a>(
    state: &'a ServerGitOpsPort,
    search: Option<String>,
) -> BoxFuture<'a, ListProjectsResponse> {
    Box::pin(async move {
        let host = state.hosts.require("gitlab")?;
        host.list_projects(search.as_deref()).await
    })
}

pub(super) fn gitlab_get_mr<'a>(
    state: &'a ServerGitOpsPort,
    project_id: &str,
    iid: i64,
) -> BoxFuture<'a, GetReviewResponse> {
    let pid = project_id.to_string();
    Box::pin(async move {
        let host = state.hosts.require("gitlab")?;
        host.get_review(&CodeHostTarget::Project(pid), iid).await
    })
}
