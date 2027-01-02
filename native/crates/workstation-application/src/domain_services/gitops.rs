use crate::error::AppError;
use crate::policy::ActorContext;
use crate::ports::GitOpsPort;
use serde_json::{Value, json};
use std::sync::Arc;
use workstation_protocol::{
    CreateDraftPrParams, GitHubPrListParams, GitHubPrQueryParams, RepoApplyToBaseParams,
    RepoCommitParams, RepoDiffFileParams, RepoDiffParams, RepoFileParams, RepoHunkParams,
    RepoPushParams, RepoStageParams, RepoTreeParams,
};

pub struct GitOpsAppService {
    port: Arc<dyn GitOpsPort>,
}

impl GitOpsAppService {
    pub fn new(port: Arc<dyn GitOpsPort>) -> Self {
        Self { port }
    }

    pub async fn repo_diff(&self, params: Value, actor: &ActorContext) -> Result<Value, AppError> {
        let params: RepoDiffParams =
            serde_json::from_value(params).map_err(|e| AppError::invalid(e.to_string()))?;
        let resp = self.port.repo_diff(params, actor).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn repo_diff_file(
        &self,
        params: Value,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        let params: RepoDiffFileParams =
            serde_json::from_value(params).map_err(|e| AppError::invalid(e.to_string()))?;
        let resp = self.port.repo_diff_file(params, actor).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn repo_branch_info(
        &self,
        params: Value,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        let params: RepoDiffParams =
            serde_json::from_value(params).map_err(|e| AppError::invalid(e.to_string()))?;
        let resp = self.port.repo_branch_info(params, actor).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn repo_commit(
        &self,
        params: Value,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        let params: RepoCommitParams = serde_json::from_value(params)
            .map_err(|e| AppError::invalid(format!("invalid repo.commit params: {}", e)))?;
        let resp = self.port.repo_commit(params, actor).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn repo_push(&self, params: Value, actor: &ActorContext) -> Result<Value, AppError> {
        let params: RepoPushParams = serde_json::from_value(params)
            .map_err(|e| AppError::invalid(format!("invalid repo.push params: {}", e)))?;
        let resp = self.port.repo_push(params, actor).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn repo_apply_to_base(
        &self,
        params: Value,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        let params: RepoApplyToBaseParams = serde_json::from_value(params)
            .map_err(|e| AppError::invalid(format!("invalid repo.applyToBase params: {}", e)))?;
        let resp = self.port.repo_apply_to_base(params, actor).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn github_create_draft_pr(
        &self,
        params: Value,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        let params: CreateDraftPrParams = serde_json::from_value(params).map_err(|e| {
            AppError::invalid(format!("invalid github.createDraftPr params: {}", e))
        })?;
        let resp = self.port.github_create_draft_pr(params, actor).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn github_list_prs(
        &self,
        params: Value,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        let params: GitHubPrListParams =
            serde_json::from_value(params).map_err(|e| AppError::invalid(e.to_string()))?;
        let resp = self.port.github_list_prs(params, actor).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn github_get_pr(
        &self,
        params: Value,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        let params: GitHubPrQueryParams =
            serde_json::from_value(params).map_err(|e| AppError::invalid(e.to_string()))?;
        let resp = self.port.github_get_pr(params, actor).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn github_get_pr_diff(
        &self,
        params: Value,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        let params: GitHubPrQueryParams =
            serde_json::from_value(params).map_err(|e| AppError::invalid(e.to_string()))?;
        let resp = self.port.github_get_pr_diff(params, actor).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn github_get_pr_checks(
        &self,
        params: Value,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        let params: GitHubPrQueryParams =
            serde_json::from_value(params).map_err(|e| AppError::invalid(e.to_string()))?;
        let resp = self.port.github_get_pr_checks(params, actor).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn github_get_pr_comments(
        &self,
        params: Value,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        let params: GitHubPrQueryParams =
            serde_json::from_value(params).map_err(|e| AppError::invalid(e.to_string()))?;
        let resp = self.port.github_get_pr_comments(params, actor).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn repo_stage(&self, params: Value, actor: &ActorContext) -> Result<Value, AppError> {
        let params: RepoStageParams =
            serde_json::from_value(params).map_err(|e| AppError::invalid(e.to_string()))?;
        let resp = self.port.repo_stage(params, actor).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn repo_unstage(
        &self,
        params: Value,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        let params: RepoStageParams =
            serde_json::from_value(params).map_err(|e| AppError::invalid(e.to_string()))?;
        let resp = self.port.repo_unstage(params, actor).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn repo_discard(
        &self,
        params: Value,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        let params: RepoStageParams =
            serde_json::from_value(params).map_err(|e| AppError::invalid(e.to_string()))?;
        let resp = self.port.repo_discard(params, actor).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn repo_stage_hunk(
        &self,
        params: Value,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        let params: RepoHunkParams =
            serde_json::from_value(params).map_err(|e| AppError::invalid(e.to_string()))?;
        let resp = self.port.repo_stage_hunk(params, actor).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn repo_unstage_hunk(
        &self,
        params: Value,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        let params: RepoHunkParams =
            serde_json::from_value(params).map_err(|e| AppError::invalid(e.to_string()))?;
        let resp = self.port.repo_unstage_hunk(params, actor).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn repo_discard_hunk(
        &self,
        params: Value,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        let params: RepoHunkParams =
            serde_json::from_value(params).map_err(|e| AppError::invalid(e.to_string()))?;
        let resp = self.port.repo_discard_hunk(params, actor).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn repo_tree(&self, params: Value, actor: &ActorContext) -> Result<Value, AppError> {
        let params: RepoTreeParams =
            serde_json::from_value(params).map_err(|e| AppError::invalid(e.to_string()))?;
        let resp = self.port.repo_tree(params, actor).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn repo_file(&self, params: Value, actor: &ActorContext) -> Result<Value, AppError> {
        let params: RepoFileParams =
            serde_json::from_value(params).map_err(|e| AppError::invalid(e.to_string()))?;
        let resp = self.port.repo_file(params, actor).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn gitlab_list_mrs(
        &self,
        project_id: &str,
        state: Option<String>,
    ) -> Result<Value, AppError> {
        let resp = self.port.gitlab_list_mrs(project_id, state).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn gitlab_get_mr_diff(&self, project_id: &str, iid: i64) -> Result<Value, AppError> {
        let resp = self.port.gitlab_get_mr_diff(project_id, iid).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn gitlab_create_draft_mr(
        &self,
        project_id: &str,
        source_branch: &str,
        target_branch: &str,
        title: &str,
        description: &str,
        task_id: Option<String>,
    ) -> Result<Value, AppError> {
        let resp = self
            .port
            .gitlab_create_draft_mr(
                project_id,
                source_branch,
                target_branch,
                title,
                description,
                task_id,
            )
            .await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn gitlab_get_config(&self) -> Result<Value, AppError> {
        let resp = self.port.gitlab_get_config().await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn gitlab_set_config(
        &self,
        base_url: Option<String>,
        token: Option<String>,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        if actor.is_remote() {
            return Err(AppError::forbidden_with_reason(
                "GitLab credentials can only be configured from local UDS",
                "local_only",
            ));
        }
        let resp = self.port.gitlab_set_config(base_url, token).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn gitlab_test_connection(&self) -> Result<Value, AppError> {
        let resp = self.port.gitlab_test_connection().await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn gitlab_list_projects(&self, search: Option<String>) -> Result<Value, AppError> {
        let resp = self.port.gitlab_list_projects(search).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn gitlab_get_mr(&self, project_id: &str, iid: i64) -> Result<Value, AppError> {
        let resp = self.port.gitlab_get_mr(project_id, iid).await?;
        serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()))
    }

    pub async fn mr_list(
        &self,
        project_id: Option<String>,
        state: Option<String>,
    ) -> Result<Value, AppError> {
        if let Some(pid) = project_id {
            let resp = self.port.gitlab_list_mrs(&pid, state).await?;
            return serde_json::to_value(resp).map_err(|e| AppError::internal(e.to_string()));
        }
        Ok(json!({ "mrs": [], "note": "pass projectId to query GitLab via gitlab.listMrs" }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BoxFuture;
    use crate::ports::*;
    use crate::test_support::block_on;
    use serde_json::json;

    struct FixedPort;

    macro_rules! stub {
        ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*) => {
            $(fn $name(&self, $($arg: $ty),*) -> BoxFuture<'_, $ret> {
                $(let _ = $arg;)*
                Box::pin(async { unreachable!("port method should not be called for invalid params") })
            })*
        };
    }

    impl GitOpsPort for FixedPort {
        stub! {
            repo_diff_file(params: RepoDiffFileParams, actor: &ActorContext) -> DiffFileEntry;
            repo_branch_info(params: RepoDiffParams, actor: &ActorContext) -> RepoBranchInfo;
            repo_commit(params: RepoCommitParams, actor: &ActorContext) -> RepoCommitResponse;
            repo_push(params: RepoPushParams, actor: &ActorContext) -> RepoPushResponse;
            repo_apply_to_base(params: RepoApplyToBaseParams, actor: &ActorContext) -> RepoApplyToBaseResponse;
            github_create_draft_pr(params: CreateDraftPrParams, actor: &ActorContext) -> CreateDraftReviewResponse;
            github_list_prs(params: GitHubPrListParams, actor: &ActorContext) -> ListReviewsResponse;
            github_get_pr(params: GitHubPrQueryParams, actor: &ActorContext) -> GetReviewResponse;
            github_get_pr_diff(params: GitHubPrQueryParams, actor: &ActorContext) -> ReviewDiffResponse;
            github_get_pr_checks(params: GitHubPrQueryParams, actor: &ActorContext) -> ReviewChecksResponse;
            github_get_pr_comments(params: GitHubPrQueryParams, actor: &ActorContext) -> ReviewCommentsResponse;
            repo_stage(params: RepoStageParams, actor: &ActorContext) -> RepoPathActionResponse;
            repo_unstage(params: RepoStageParams, actor: &ActorContext) -> RepoPathActionResponse;
            repo_discard(params: RepoStageParams, actor: &ActorContext) -> RepoDiscardResponse;
            repo_stage_hunk(params: RepoHunkParams, actor: &ActorContext) -> RepoPathActionResponse;
            repo_unstage_hunk(params: RepoHunkParams, actor: &ActorContext) -> RepoPathActionResponse;
            repo_discard_hunk(params: RepoHunkParams, actor: &ActorContext) -> RepoPathActionResponse;
            repo_tree(params: RepoTreeParams, actor: &ActorContext) -> RepoTreeResponse;
            repo_file(params: RepoFileParams, actor: &ActorContext) -> RepoFileResponse;
            gitlab_list_mrs(project_id: &str, state: Option<String>) -> ListReviewsResponse;
            gitlab_get_mr_diff(project_id: &str, iid: i64) -> ReviewDiffResponse;
            gitlab_create_draft_mr(project_id: &str, source_branch: &str, target_branch: &str, title: &str, description: &str, task_id: Option<String>) -> GitlabCreateReviewResponse;
            gitlab_get_config() -> GitlabConfigResponse;
            gitlab_set_config(base_url: Option<String>, token: Option<String>) -> GitlabConfigResponse;
            gitlab_test_connection() -> TestConnectionResponse;
            gitlab_list_projects(search: Option<String>) -> ListProjectsResponse;
            gitlab_get_mr(project_id: &str, iid: i64) -> GetReviewResponse;
        }

        fn repo_diff(
            &self,
            _params: RepoDiffParams,
            _actor: &ActorContext,
        ) -> BoxFuture<'_, RepoDiffResponse> {
            Box::pin(async {
                Ok(RepoDiffResponse {
                    files: vec![],
                    patch: String::new(),
                    summary: RepoDiffSummary {
                        cwd: "/r".into(),
                        is_git_repo: true,
                        files: 0,
                        additions: Some(0),
                        deletions: Some(0),
                        truncated: Some(false),
                    },
                })
            })
        }
    }

    #[test]
    fn invalid_params_preserve_custom_error_prefixes_and_codes() {
        let svc = GitOpsAppService::new(Arc::new(FixedPort));
        let actor = ActorContext::from_transport("u", true, vec![]);
        let cases = [
            (
                block_on(svc.repo_commit(json!({"cwd": "/r", "message": 123}), &actor)),
                "invalid repo.commit params: ",
            ),
            (
                block_on(svc.repo_push(json!({"cwd": "/r", "force": "x"}), &actor)),
                "invalid repo.push params: ",
            ),
            (
                block_on(svc.repo_apply_to_base(json!({}), &actor)),
                "invalid repo.applyToBase params: ",
            ),
            (
                block_on(svc.github_create_draft_pr(json!({"cwd": "/r", "title": 123}), &actor)),
                "invalid github.createDraftPr params: ",
            ),
            (block_on(svc.repo_tree(json!({"limit": "bad"}), &actor)), ""),
            (block_on(svc.repo_stage(json!({"path": 42}), &actor)), ""),
        ];
        for (res, prefix) in cases {
            let err = res.unwrap_err();
            assert_eq!(err.rpc_code(), "INVALID_INPUT");
            if !prefix.is_empty() {
                assert!(
                    err.safe_message().starts_with(prefix),
                    "got: {}",
                    err.safe_message()
                );
            }
        }
    }

    #[test]
    fn typed_port_response_serializes_back_to_expected_wire_json() {
        let svc = GitOpsAppService::new(Arc::new(FixedPort));
        let actor = ActorContext::from_transport("u", true, vec![]);
        let out = block_on(svc.repo_diff(json!({}), &actor)).unwrap();
        assert_eq!(
            out,
            json!({
                "files": [],
                "patch": "",
                "summary": {
                    "cwd": "/r", "isGitRepo": true, "files": 0,
                    "additions": 0, "deletions": 0, "truncated": false
                }
            })
        );
    }
}
