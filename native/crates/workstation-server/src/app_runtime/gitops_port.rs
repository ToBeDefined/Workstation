use super::app_err_from_rpc;

use crate::server::ConnAuth;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use workstation_application::{
    ActorContext, AppError, BoxFuture, CodeHostRegistry, CreateDraftPrParams,
    CreateDraftReviewResponse, DiffFileEntry, GetReviewResponse, GitHubPrListParams,
    GitHubPrQueryParams, GitOpsPort, GitlabConfigResponse, GitlabCreateReviewResponse,
    ListProjectsResponse, ListReviewsResponse, RepoApplyToBaseParams, RepoApplyToBaseResponse,
    RepoBranchInfo, RepoCommitParams, RepoCommitResponse, RepoDiffFileParams, RepoDiffParams,
    RepoDiffResponse, RepoDiscardResponse, RepoFileParams, RepoFileResponse, RepoHunkParams,
    RepoPathActionResponse, RepoPushParams, RepoPushResponse, RepoStageParams, RepoTreeParams,
    RepoTreeResponse, ReviewChecksResponse, ReviewCommentsResponse, ReviewDiffResponse,
    TestConnectionResponse,
};

pub(super) fn is_truthy_setting(val: Option<String>) -> bool {
    val.map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false)
}

pub(super) async fn resolve_git_trust_options(
    state: &ServerGitOpsPort,
) -> crate::gitops::GitTrustOptions {
    let allow_hooks =
        state.allow_hooks || is_truthy_setting(state.store.meta_get("git.allowHooks").await);
    let allow_custom_ssh_command = state.allow_custom_ssh_command
        || is_truthy_setting(state.store.meta_get("git.allowCustomSshCommand").await);
    crate::gitops::GitTrustOptions {
        allow_hooks,
        allow_custom_ssh_command,
    }
}

pub(super) async fn resolve_gitops_target(
    state: &ServerGitOpsPort,
    auth: &ConnAuth,
    task_id: Option<&str>,
    cwd_or_repo_path: Option<&str>,
) -> Result<(PathBuf, Option<String>), AppError> {
    let tid = task_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(ref task_id) = tid {
        let task = state
            .store
            .get_task(task_id)
            .await
            .map_err(app_err_from_rpc)?
            .ok_or_else(|| AppError::not_found("task not found"))?;
        let eff = task.effective_cwd.trim();
        let wt_root = state.home.join("worktrees");
        if let (Ok(canon_eff), Ok(canon_wt)) =
            (std::fs::canonicalize(eff), std::fs::canonicalize(&wt_root))
            && canon_eff.starts_with(&canon_wt)
            && !crate::drivers::has_sensitive_dir_component(&canon_eff)
        {
            return Ok((canon_eff, tid));
        }
        let canon = crate::workspace::resolve_workspace_root(&state.roots, &state.store, auth, eff)
            .await
            .map_err(app_err_from_rpc)?;
        return Ok((canon, tid));
    }
    let cwd = cwd_or_repo_path
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::invalid("taskId or cwd required"))?;
    let canon = crate::workspace::resolve_workspace_root(&state.roots, &state.store, auth, cwd)
        .await
        .map_err(app_err_from_rpc)?;
    Ok((canon, None))
}

pub(super) fn parse_pr_number(
    number: Option<i64>,
    pr_number: Option<i64>,
    iid: Option<i64>,
) -> Result<i64, AppError> {
    number
        .or(pr_number)
        .or(iid)
        .filter(|n| *n > 0)
        .ok_or_else(|| AppError::invalid("positive PR number required"))
}

mod gitlab;
mod repo;
mod review;
mod stage;

pub(super) struct ServerGitOpsPort {
    pub(super) roots: Arc<crate::workspace::WorkspaceRootsCache>,
    pub(super) store: crate::store::Store,
    pub(super) home: PathBuf,
    pub(super) gitlab: Arc<crate::gitlab::GitlabClient>,
    pub(super) hosts: CodeHostRegistry,
    pub(super) allow_hooks: bool,
    pub(super) allow_custom_ssh_command: bool,
}

pub(super) fn from_inner_json<T: DeserializeOwned>(value: Value) -> Result<T, AppError> {
    serde_json::from_value(value).map_err(|e| AppError::internal(e.to_string()))
}

pub(super) fn repo_cwd<'a>(
    cwd: &'a Option<String>,
    repo_path: &'a Option<String>,
) -> Option<&'a str> {
    cwd.as_deref().or(repo_path.as_deref())
}

impl GitOpsPort for ServerGitOpsPort {
    fn repo_diff(
        &self,
        params: RepoDiffParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoDiffResponse> {
        repo::repo_diff(self, params, actor)
    }

    fn repo_diff_file(
        &self,
        params: RepoDiffFileParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, DiffFileEntry> {
        repo::repo_diff_file(self, params, actor)
    }

    fn repo_branch_info(
        &self,
        params: RepoDiffParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoBranchInfo> {
        repo::repo_branch_info(self, params, actor)
    }

    fn repo_commit(
        &self,
        params: RepoCommitParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoCommitResponse> {
        repo::repo_commit(self, params, actor)
    }

    fn repo_push(
        &self,
        params: RepoPushParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoPushResponse> {
        repo::repo_push(self, params, actor)
    }

    fn repo_apply_to_base(
        &self,
        params: RepoApplyToBaseParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoApplyToBaseResponse> {
        repo::repo_apply_to_base(self, params, actor)
    }

    fn github_create_draft_pr(
        &self,
        params: CreateDraftPrParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, CreateDraftReviewResponse> {
        review::github_create_draft_pr(self, params, actor)
    }

    fn github_list_prs(
        &self,
        params: GitHubPrListParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, ListReviewsResponse> {
        review::github_list_prs(self, params, actor)
    }

    fn github_get_pr(
        &self,
        params: GitHubPrQueryParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, GetReviewResponse> {
        review::github_get_pr(self, params, actor)
    }

    fn github_get_pr_diff(
        &self,
        params: GitHubPrQueryParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, ReviewDiffResponse> {
        review::github_get_pr_diff(self, params, actor)
    }

    fn github_get_pr_checks(
        &self,
        params: GitHubPrQueryParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, ReviewChecksResponse> {
        review::github_get_pr_checks(self, params, actor)
    }

    fn github_get_pr_comments(
        &self,
        params: GitHubPrQueryParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, ReviewCommentsResponse> {
        review::github_get_pr_comments(self, params, actor)
    }

    fn repo_stage(
        &self,
        params: RepoStageParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoPathActionResponse> {
        stage::repo_stage(self, params, actor)
    }

    fn repo_unstage(
        &self,
        params: RepoStageParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoPathActionResponse> {
        stage::repo_unstage(self, params, actor)
    }

    fn repo_discard(
        &self,
        params: RepoStageParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoDiscardResponse> {
        stage::repo_discard(self, params, actor)
    }

    fn repo_stage_hunk(
        &self,
        params: RepoHunkParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoPathActionResponse> {
        stage::repo_stage_hunk(self, params, actor)
    }

    fn repo_unstage_hunk(
        &self,
        params: RepoHunkParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoPathActionResponse> {
        stage::repo_unstage_hunk(self, params, actor)
    }

    fn repo_discard_hunk(
        &self,
        params: RepoHunkParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoPathActionResponse> {
        stage::repo_discard_hunk(self, params, actor)
    }

    fn repo_tree(
        &self,
        params: RepoTreeParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoTreeResponse> {
        repo::repo_tree(self, params, actor)
    }

    fn repo_file(
        &self,
        params: RepoFileParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoFileResponse> {
        repo::repo_file(self, params, actor)
    }

    fn gitlab_list_mrs(
        &self,
        project_id: &str,
        st: Option<String>,
    ) -> BoxFuture<'_, ListReviewsResponse> {
        gitlab::gitlab_list_mrs(self, project_id, st)
    }

    fn gitlab_get_mr_diff(&self, project_id: &str, iid: i64) -> BoxFuture<'_, ReviewDiffResponse> {
        gitlab::gitlab_get_mr_diff(self, project_id, iid)
    }

    fn gitlab_create_draft_mr(
        &self,
        project_id: &str,
        source_branch: &str,
        target_branch: &str,
        title: &str,
        description: &str,
        task_id: Option<String>,
    ) -> BoxFuture<'_, GitlabCreateReviewResponse> {
        gitlab::gitlab_create_draft_mr(
            self,
            project_id,
            source_branch,
            target_branch,
            title,
            description,
            task_id,
        )
    }

    fn gitlab_get_config(&self) -> BoxFuture<'_, GitlabConfigResponse> {
        gitlab::gitlab_get_config(self)
    }

    fn gitlab_set_config(
        &self,
        base_url: Option<String>,
        token: Option<String>,
    ) -> BoxFuture<'_, GitlabConfigResponse> {
        gitlab::gitlab_set_config(self, base_url, token)
    }

    fn gitlab_test_connection(&self) -> BoxFuture<'_, TestConnectionResponse> {
        gitlab::gitlab_test_connection(self)
    }

    fn gitlab_list_projects(&self, search: Option<String>) -> BoxFuture<'_, ListProjectsResponse> {
        gitlab::gitlab_list_projects(self, search)
    }

    fn gitlab_get_mr(&self, project_id: &str, iid: i64) -> BoxFuture<'_, GetReviewResponse> {
        gitlab::gitlab_get_mr(self, project_id, iid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn review_queries_use_the_injected_registry() {
        let (_dir, state) = crate::AppState::for_test().await;
        let port = ServerGitOpsPort {
            roots: state.workspace_roots_cache.clone(),
            store: state.store.clone(),
            home: state.config.home.clone(),
            gitlab: Arc::new(state.gitlab.clone()),
            hosts: CodeHostRegistry::new(),
            allow_hooks: false,
            allow_custom_ssh_command: false,
        };
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path().to_string_lossy().into_owned();
        let actor = ActorContext::from_transport("local-user", true, vec![]);
        let results: Vec<Result<(), AppError>> = vec![
            port.github_create_draft_pr(
                CreateDraftPrParams {
                    cwd: Some(cwd.clone()),
                    source_branch: Some("feature".into()),
                    title: Some("title".into()),
                    ..Default::default()
                },
                &actor,
            )
            .await
            .map(|_| ()),
            port.github_list_prs(
                GitHubPrListParams {
                    cwd: Some(cwd.clone()),
                    ..Default::default()
                },
                &actor,
            )
            .await
            .map(|_| ()),
            port.github_get_pr(
                GitHubPrQueryParams {
                    cwd: Some(cwd.clone()),
                    number: Some(1),
                    ..Default::default()
                },
                &actor,
            )
            .await
            .map(|_| ()),
            port.github_get_pr_diff(
                GitHubPrQueryParams {
                    cwd: Some(cwd.clone()),
                    number: Some(1),
                    ..Default::default()
                },
                &actor,
            )
            .await
            .map(|_| ()),
            port.github_get_pr_checks(
                GitHubPrQueryParams {
                    cwd: Some(cwd.clone()),
                    number: Some(1),
                    ..Default::default()
                },
                &actor,
            )
            .await
            .map(|_| ()),
            port.github_get_pr_comments(
                GitHubPrQueryParams {
                    cwd: Some(cwd),
                    number: Some(1),
                    ..Default::default()
                },
                &actor,
            )
            .await
            .map(|_| ()),
            port.gitlab_list_mrs("project", None).await.map(|_| ()),
            port.gitlab_get_mr_diff("project", 1).await.map(|_| ()),
            port.gitlab_get_mr("project", 1).await.map(|_| ()),
            port.gitlab_list_projects(None).await.map(|_| ()),
            port.gitlab_test_connection().await.map(|_| ()),
        ];
        for result in results {
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("unknown code host provider")
            );
        }
    }
}
