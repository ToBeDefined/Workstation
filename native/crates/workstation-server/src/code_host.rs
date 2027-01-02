use crate::app_runtime::app_err_from_rpc;
use crate::gitlab::GitlabClient;
use crate::types::{
    DiffFileEntry, GithubCreateDraftPrRequest, GithubCreateDraftPrResponse, GithubPrCheckItem,
    GithubPrChecksResponse, GithubPrCommentItem, GithubPrItem,
};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;
use workstation_application::{
    AppError, BoxFuture, CodeHostCapabilities, CodeHostPort, CodeHostRegistry, CodeHostTarget,
    CreateDraftReviewRequest, CreateDraftReviewResponse, GetReviewResponse,
    GithubCreateReviewResponse, GithubListReviewsResponse, GithubReviewItem,
    GitlabCreateReviewResponse, GitlabListReviewsResponse, GitlabReviewDetail,
    ListProjectsResponse, ListReviewsResponse, ReviewCheckItem, ReviewChecksResponse,
    ReviewChecksSummary, ReviewCommentItem, ReviewCommentsResponse, ReviewDiffResponse,
    ReviewDiffSummary, TestConnectionResponse,
};

fn require_cwd<'a>(target: &'a CodeHostTarget, provider: &str) -> Result<&'a Path, AppError> {
    match target {
        CodeHostTarget::Workspace(cwd) => Ok(cwd),
        _ => Err(AppError::invalid(format!(
            "code host '{provider}' requires workspace cwd"
        ))),
    }
}

fn require_project_id<'a>(target: &'a CodeHostTarget, provider: &str) -> Result<&'a str, AppError> {
    match target {
        CodeHostTarget::Project(id) if !id.trim().is_empty() => Ok(id),
        _ => Err(AppError::invalid(format!(
            "code host '{provider}' requires project_id"
        ))),
    }
}

fn decode_dto<T: DeserializeOwned>(v: Value) -> Result<T, AppError> {
    serde_json::from_value(v).map_err(|e| AppError::internal(e.to_string()))
}

fn diff_response(
    files: Vec<DiffFileEntry>,
    patch: String,
    summary: Value,
) -> Result<ReviewDiffResponse, AppError> {
    let summary: ReviewDiffSummary = decode_dto(summary)?;
    Ok(ReviewDiffResponse {
        count: files.len(),
        files,
        patch,
        summary,
    })
}

fn review_item(p: GithubPrItem) -> GithubReviewItem {
    GithubReviewItem {
        iid: p.iid,
        number: p.number,
        title: p.title,
        state: p.state,
        source_branch: p.source_branch,
        target_branch: p.target_branch,
        web_url: p.web_url,
        author: p.author,
        draft: p.draft,
        description: p.description,
        head_sha: p.head_sha,
        updated_at: p.updated_at,
        ci_status: p.ci_status,
        checks_passed: p.checks_passed,
        checks_failed: p.checks_failed,
        checks_pending: p.checks_pending,
        checks_total: p.checks_total,
    }
}

fn check_item(c: GithubPrCheckItem) -> ReviewCheckItem {
    ReviewCheckItem {
        name: c.name,
        status: c.status,
        raw_state: c.raw_state,
        workflow: c.workflow,
        description: c.description,
        link: c.link,
        started_at: c.started_at,
        completed_at: c.completed_at,
    }
}

fn checks_response(r: GithubPrChecksResponse) -> ReviewChecksResponse {
    ReviewChecksResponse {
        number: r.number,
        checks: r.checks.into_iter().map(check_item).collect(),
        summary: ReviewChecksSummary {
            total: r.summary.total,
            passed: r.summary.passed,
            failed: r.summary.failed,
            pending: r.summary.pending,
            ci_status: r.summary.ci_status,
        },
    }
}

fn comment_item(c: GithubPrCommentItem) -> ReviewCommentItem {
    ReviewCommentItem {
        id: c.id,
        kind: c.kind,
        author: c.author,
        body: c.body,
        path: c.path,
        line: c.line,
        created_at: c.created_at,
        url: c.url,
    }
}

fn draft_response(r: GithubCreateDraftPrResponse) -> CreateDraftReviewResponse {
    CreateDraftReviewResponse::Github(GithubCreateReviewResponse {
        number: r.number,
        url: r.url,
        draft: r.draft,
        source_branch: r.source_branch,
        target_branch: r.target_branch,
        title: r.title,
        policy_note: r.policy_note,
    })
}

/// Built-in GitHub code-host adapter backed by `gh` CLI (`crate::gitops`).
pub struct GithubCodeHost;

impl CodeHostPort for GithubCodeHost {
    fn id(&self) -> &'static str {
        "github"
    }

    fn capabilities(&self) -> CodeHostCapabilities {
        CodeHostCapabilities {
            id: "github",
            label: "GitHub (gh CLI)",
            supports_checks: true,
            supports_comments: true,
            supports_project_list: false,
        }
    }

    fn list_reviews(
        &self,
        target: &CodeHostTarget,
        state: Option<&str>,
        limit: Option<i64>,
    ) -> BoxFuture<'_, ListReviewsResponse> {
        let target = target.clone();
        let pr_state = state.map(str::to_string);
        Box::pin(async move {
            let cwd = require_cwd(&target, "github")?;
            let resp = crate::gitops::github_list_prs(cwd, pr_state.as_deref(), limit)
                .await
                .map_err(app_err_from_rpc)?;
            Ok(ListReviewsResponse::Github(GithubListReviewsResponse {
                prs: resp.prs.into_iter().map(review_item).collect(),
                repo: resp.repo,
            }))
        })
    }

    fn get_review(&self, target: &CodeHostTarget, number: i64) -> BoxFuture<'_, GetReviewResponse> {
        let target = target.clone();
        Box::pin(async move {
            let cwd = require_cwd(&target, "github")?;
            let resp = crate::gitops::github_get_pr(cwd, number)
                .await
                .map_err(app_err_from_rpc)?;
            Ok(GetReviewResponse::Github(review_item(resp)))
        })
    }

    fn get_review_diff(
        &self,
        target: &CodeHostTarget,
        number: i64,
    ) -> BoxFuture<'_, ReviewDiffResponse> {
        let target = target.clone();
        Box::pin(async move {
            let cwd = require_cwd(&target, "github")?;
            let (files, patch, summary) = crate::gitops::github_get_pr_diff(cwd, number)
                .await
                .map_err(app_err_from_rpc)?;
            diff_response(files, patch, summary)
        })
    }

    fn create_draft_review(
        &self,
        target: &CodeHostTarget,
        req: CreateDraftReviewRequest,
    ) -> BoxFuture<'_, CreateDraftReviewResponse> {
        let target = target.clone();
        Box::pin(async move {
            let cwd = require_cwd(&target, "github")?;
            let gh_req = GithubCreateDraftPrRequest {
                task_id: None,
                cwd: Some(cwd.to_string_lossy().to_string()),
                repo_path: None,
                source_branch: req.head.unwrap_or_default(),
                target_branch: req.base,
                title: req.title,
                body: Some(req.body),
                draft: req.draft,
                auto_merge: req.auto_merge,
            };
            let resp = crate::gitops::github_create_draft_pr(cwd, &gh_req)
                .await
                .map_err(app_err_from_rpc)?;
            Ok(draft_response(resp))
        })
    }

    fn get_review_checks(
        &self,
        target: &CodeHostTarget,
        number: i64,
    ) -> BoxFuture<'_, ReviewChecksResponse> {
        let target = target.clone();
        Box::pin(async move {
            let cwd = require_cwd(&target, "github")?;
            let resp = crate::gitops::github_get_pr_checks(cwd, number)
                .await
                .map_err(app_err_from_rpc)?;
            Ok(checks_response(resp))
        })
    }

    fn get_review_comments(
        &self,
        target: &CodeHostTarget,
        number: i64,
    ) -> BoxFuture<'_, ReviewCommentsResponse> {
        let target = target.clone();
        Box::pin(async move {
            let cwd = require_cwd(&target, "github")?;
            let resp = crate::gitops::github_get_pr_comments(cwd, number)
                .await
                .map_err(app_err_from_rpc)?;
            Ok(ReviewCommentsResponse {
                number: resp.number,
                comments: resp.comments.into_iter().map(comment_item).collect(),
            })
        })
    }
}

/// Built-in GitLab code-host adapter backed by [`GitlabClient`].
pub struct GitlabCodeHost {
    client: Arc<GitlabClient>,
}

impl GitlabCodeHost {
    pub fn new(client: Arc<GitlabClient>) -> Self {
        Self { client }
    }
}

impl CodeHostPort for GitlabCodeHost {
    fn id(&self) -> &'static str {
        "gitlab"
    }

    fn capabilities(&self) -> CodeHostCapabilities {
        CodeHostCapabilities {
            id: "gitlab",
            label: "GitLab",
            supports_checks: false,
            supports_comments: false,
            supports_project_list: true,
        }
    }

    fn list_reviews(
        &self,
        target: &CodeHostTarget,
        state: Option<&str>,
        _limit: Option<i64>,
    ) -> BoxFuture<'_, ListReviewsResponse> {
        let target = target.clone();
        let state = state.map(str::to_string);
        Box::pin(async move {
            let pid = require_project_id(&target, "gitlab")?;
            let raw = self
                .client
                .list_mrs(pid, state.as_deref())
                .await
                .map_err(app_err_from_rpc)?;
            let list: GitlabListReviewsResponse = decode_dto(raw)?;
            Ok(ListReviewsResponse::Gitlab(list))
        })
    }

    fn get_review(&self, target: &CodeHostTarget, number: i64) -> BoxFuture<'_, GetReviewResponse> {
        let target = target.clone();
        Box::pin(async move {
            let pid = require_project_id(&target, "gitlab")?;
            let raw = self
                .client
                .get_mr(pid, number)
                .await
                .map_err(app_err_from_rpc)?;
            let detail: GitlabReviewDetail = decode_dto(raw)?;
            Ok(GetReviewResponse::Gitlab(detail))
        })
    }

    fn get_review_diff(
        &self,
        target: &CodeHostTarget,
        number: i64,
    ) -> BoxFuture<'_, ReviewDiffResponse> {
        let target = target.clone();
        Box::pin(async move {
            let pid = require_project_id(&target, "gitlab")?;
            let (files, patch, summary) = self
                .client
                .get_mr_diff(pid, number)
                .await
                .map_err(app_err_from_rpc)?;
            diff_response(files, patch, summary)
        })
    }

    fn create_draft_review(
        &self,
        target: &CodeHostTarget,
        req: CreateDraftReviewRequest,
    ) -> BoxFuture<'_, CreateDraftReviewResponse> {
        let target = target.clone();
        Box::pin(async move {
            let pid = require_project_id(&target, "gitlab")?;
            let src = req.head.unwrap_or_default();
            let tgt = req.base.unwrap_or_default();
            let raw = self
                .client
                .create_draft_mr(pid, &src, &tgt, &req.title, &req.body)
                .await
                .map_err(app_err_from_rpc)?;
            let created: GitlabCreateReviewResponse = decode_dto(raw)?;
            Ok(CreateDraftReviewResponse::Gitlab(created))
        })
    }

    fn list_projects(&self, search: Option<&str>) -> BoxFuture<'_, ListProjectsResponse> {
        let search = search.map(str::to_string);
        Box::pin(async move {
            let raw = self
                .client
                .list_projects(search.as_deref())
                .await
                .map_err(app_err_from_rpc)?;
            decode_dto(raw)
        })
    }

    fn test_connection(&self) -> BoxFuture<'_, TestConnectionResponse> {
        Box::pin(async move {
            let raw = self
                .client
                .test_connection()
                .await
                .map_err(app_err_from_rpc)?;
            decode_dto(raw)
        })
    }
}

/// Builds the default code-host registry containing built-in GitHub and GitLab adapters.
pub fn default_code_host_registry(gitlab: Arc<GitlabClient>) -> CodeHostRegistry {
    let mut registry = CodeHostRegistry::new();
    registry.register(Arc::new(GithubCodeHost));
    registry.register(Arc::new(GitlabCodeHost::new(gitlab)));
    registry
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_do_not_fall_back_to_another_provider_or_working_directory() {
        let project = CodeHostTarget::Project("team/project".into());
        let workspace = CodeHostTarget::Workspace("/repo".into());
        assert_eq!(
            require_project_id(&project, "gitlab").unwrap(),
            "team/project"
        );
        assert!(require_project_id(&workspace, "gitlab").is_err());
        assert!(require_project_id(&CodeHostTarget::Project("  ".into()), "gitlab").is_err());
        assert!(require_cwd(&project, "github").is_err());
    }

    #[test]
    fn default_registry_exposes_github_and_gitlab_capabilities() {
        let gitlab = Arc::new(GitlabClient::for_test(
            "http://127.0.0.1:1",
            None,
            None,
            None,
        ));
        let reg = default_code_host_registry(gitlab);
        let ids: Vec<&str> = reg.list_capabilities().into_iter().map(|c| c.id).collect();
        assert_eq!(ids, vec!["github", "gitlab"]);

        let gh = reg.get("github").expect("github registered");
        assert!(gh.capabilities().supports_checks);
        assert!(gh.capabilities().supports_comments);

        let gl = reg.get("gitlab").expect("gitlab registered");
        assert!(gl.capabilities().supports_project_list);
        assert!(!gl.capabilities().supports_checks);
    }

    #[test]
    fn github_and_gitlab_dto_adapters_preserve_json() {
        let gh_json = serde_json::json!({
            "number": 12, "url": "https://github.com/o/r/pull/12", "draft": true,
            "sourceBranch": "feat/a", "targetBranch": "main", "title": "t",
            "policyNote": "note"
        });
        let gh: GithubCreateReviewResponse = decode_dto(gh_json.clone()).unwrap();
        let encoded = serde_json::to_value(CreateDraftReviewResponse::Github(gh)).unwrap();
        assert_eq!(encoded, gh_json);

        let gl_json = serde_json::json!({
            "iid": 3, "webUrl": null, "state": "opened", "draft": null, "sha": null,
            "policyNote": "policy"
        });
        let gl: GitlabCreateReviewResponse = decode_dto(gl_json.clone()).unwrap();
        let encoded = serde_json::to_value(CreateDraftReviewResponse::Gitlab(gl)).unwrap();
        assert_eq!(encoded, gl_json);
    }
}
