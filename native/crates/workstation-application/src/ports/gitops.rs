use super::BoxFuture;
use crate::policy::ActorContext;
use workstation_protocol::{
    CreateDraftReviewResponse, GetReviewResponse, ListProjectsResponse, ListReviewsResponse,
    ReviewChecksResponse, ReviewCommentsResponse, ReviewDiffResponse, TestConnectionResponse,
};

pub use workstation_protocol::{
    CreateDraftPrParams, DiffFileEntry, GitHubPrListParams, GitHubPrQueryParams,
    GitlabConfigResponse, GitlabCreateReviewResponse, RepoApplyToBaseParams,
    RepoApplyToBaseResponse, RepoBranchInfo, RepoCommitParams, RepoCommitResponse,
    RepoDiffFileParams, RepoDiffParams, RepoDiffResponse, RepoDiffSummary, RepoDiscardResponse,
    RepoFileParams, RepoFileResponse, RepoHunkParams, RepoPathActionResponse, RepoPushParams,
    RepoPushResponse, RepoStageParams, RepoTreeEntry, RepoTreeParams, RepoTreeResponse,
};

pub trait GitOpsPort: Send + Sync {
    fn repo_diff(
        &self,
        params: RepoDiffParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoDiffResponse>;
    fn repo_diff_file(
        &self,
        params: RepoDiffFileParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, DiffFileEntry>;
    fn repo_branch_info(
        &self,
        params: RepoDiffParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoBranchInfo>;
    fn repo_commit(
        &self,
        params: RepoCommitParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoCommitResponse>;
    fn repo_push(
        &self,
        params: RepoPushParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoPushResponse>;
    fn repo_apply_to_base(
        &self,
        params: RepoApplyToBaseParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoApplyToBaseResponse>;
    fn github_create_draft_pr(
        &self,
        params: CreateDraftPrParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, CreateDraftReviewResponse>;
    fn github_list_prs(
        &self,
        params: GitHubPrListParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, ListReviewsResponse>;
    fn github_get_pr(
        &self,
        params: GitHubPrQueryParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, GetReviewResponse>;
    fn github_get_pr_diff(
        &self,
        params: GitHubPrQueryParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, ReviewDiffResponse>;
    fn github_get_pr_checks(
        &self,
        params: GitHubPrQueryParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, ReviewChecksResponse>;
    fn github_get_pr_comments(
        &self,
        params: GitHubPrQueryParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, ReviewCommentsResponse>;
    fn repo_stage(
        &self,
        params: RepoStageParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoPathActionResponse>;
    fn repo_unstage(
        &self,
        params: RepoStageParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoPathActionResponse>;
    fn repo_discard(
        &self,
        params: RepoStageParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoDiscardResponse>;
    fn repo_stage_hunk(
        &self,
        params: RepoHunkParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoPathActionResponse>;
    fn repo_unstage_hunk(
        &self,
        params: RepoHunkParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoPathActionResponse>;
    fn repo_discard_hunk(
        &self,
        params: RepoHunkParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoPathActionResponse>;
    fn repo_tree(
        &self,
        params: RepoTreeParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoTreeResponse>;
    fn repo_file(
        &self,
        params: RepoFileParams,
        actor: &ActorContext,
    ) -> BoxFuture<'_, RepoFileResponse>;
    fn gitlab_list_mrs(
        &self,
        project_id: &str,
        state: Option<String>,
    ) -> BoxFuture<'_, ListReviewsResponse>;
    fn gitlab_get_mr_diff(&self, project_id: &str, iid: i64) -> BoxFuture<'_, ReviewDiffResponse>;
    fn gitlab_create_draft_mr(
        &self,
        project_id: &str,
        source_branch: &str,
        target_branch: &str,
        title: &str,
        description: &str,
        task_id: Option<String>,
    ) -> BoxFuture<'_, GitlabCreateReviewResponse>;
    fn gitlab_get_config(&self) -> BoxFuture<'_, GitlabConfigResponse>;
    fn gitlab_set_config(
        &self,
        base_url: Option<String>,
        token: Option<String>,
    ) -> BoxFuture<'_, GitlabConfigResponse>;
    fn gitlab_test_connection(&self) -> BoxFuture<'_, TestConnectionResponse>;
    fn gitlab_list_projects(&self, search: Option<String>) -> BoxFuture<'_, ListProjectsResponse>;
    fn gitlab_get_mr(&self, project_id: &str, iid: i64) -> BoxFuture<'_, GetReviewResponse>;
}
