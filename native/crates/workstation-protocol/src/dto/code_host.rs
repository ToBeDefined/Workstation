use super::workspace::DiffFileEntry;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubReviewItem {
    pub iid: i64,
    pub number: i64,
    pub title: String,
    pub state: String,
    pub source_branch: String,
    pub target_branch: String,
    pub web_url: String,
    pub author: String,
    pub draft: bool,
    pub description: String,
    pub head_sha: String,
    pub updated_at: String,
    pub ci_status: String,
    pub checks_passed: i64,
    pub checks_failed: i64,
    pub checks_pending: i64,
    pub checks_total: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubListReviewsResponse {
    pub prs: Vec<GithubReviewItem>,
    pub repo: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitlabReviewSummary {
    pub iid: Option<i64>,
    pub id: Option<i64>,
    pub project_id: Option<i64>,
    pub title: Option<String>,
    pub state: Option<String>,
    pub source_branch: Option<String>,
    pub target_branch: Option<String>,
    pub head_sha: Option<String>,
    pub web_url: Option<String>,
    pub author: Option<String>,
    pub draft: Option<bool>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitlabListReviewsResponse {
    pub mrs: Vec<GitlabReviewSummary>,
    pub base_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ListReviewsResponse {
    Github(GithubListReviewsResponse),
    Gitlab(GitlabListReviewsResponse),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitlabReviewDetail {
    pub iid: Option<i64>,
    pub title: Option<String>,
    pub state: Option<String>,
    pub draft: Option<bool>,
    pub source_branch: Option<String>,
    pub target_branch: Option<String>,
    pub web_url: Option<String>,
    pub author: Option<String>,
    pub sha: Option<String>,
    pub merge_status: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum GetReviewResponse {
    Github(GithubReviewItem),
    Gitlab(GitlabReviewDetail),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewDiffSummary {
    pub files: usize,
    pub additions: i64,
    pub deletions: i64,
    pub truncated: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewDiffResponse {
    pub files: Vec<DiffFileEntry>,
    pub count: usize,
    pub patch: String,
    pub summary: ReviewDiffSummary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubCreateReviewResponse {
    pub number: Option<i64>,
    pub url: String,
    pub draft: bool,
    pub source_branch: String,
    pub target_branch: String,
    pub title: String,
    pub policy_note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitlabCreateReviewResponse {
    pub iid: Option<i64>,
    pub web_url: Option<String>,
    pub state: Option<String>,
    pub draft: Option<bool>,
    pub sha: Option<String>,
    pub policy_note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CreateDraftReviewResponse {
    Github(GithubCreateReviewResponse),
    Gitlab(GitlabCreateReviewResponse),
}

impl CreateDraftReviewResponse {
    pub fn url(&self) -> Option<&str> {
        match self {
            Self::Github(resp) => Some(resp.url.as_str()),
            Self::Gitlab(resp) => resp.web_url.as_deref(),
        }
    }

    pub fn number(&self) -> Option<i64> {
        match self {
            Self::Github(resp) => resp.number,
            Self::Gitlab(resp) => resp.iid,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewCheckItem {
    pub name: String,
    pub status: String,
    pub raw_state: String,
    pub workflow: String,
    pub description: String,
    pub link: String,
    pub started_at: String,
    pub completed_at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewChecksSummary {
    pub total: i64,
    pub passed: i64,
    pub failed: i64,
    pub pending: i64,
    pub ci_status: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewChecksResponse {
    pub number: i64,
    pub checks: Vec<ReviewCheckItem>,
    pub summary: ReviewChecksSummary,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewCommentItem {
    pub id: String,
    pub kind: String,
    pub author: String,
    pub body: String,
    pub path: Option<String>,
    pub line: Option<i64>,
    pub created_at: String,
    pub url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewCommentsResponse {
    pub number: i64,
    pub comments: Vec<ReviewCommentItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeHostProjectItem {
    pub id: Option<i64>,
    pub name: Option<String>,
    pub path_with_namespace: Option<String>,
    pub web_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListProjectsResponse {
    pub projects: Vec<CodeHostProjectItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestConnectionResponse {
    pub ok: bool,
    pub base_url: String,
    pub has_token: bool,
    pub token_source: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn assert_roundtrip<T>(value: Value, expected_variant_check: impl FnOnce(&T))
    where
        T: serde::de::DeserializeOwned + Serialize,
    {
        let dto: T = serde_json::from_value(value.clone()).expect("sample deserializes");
        expected_variant_check(&dto);
        let encoded = serde_json::to_value(&dto).expect("dto serializes");
        assert_eq!(encoded, value, "roundtrip must be lossless");
    }

    #[test]
    fn github_shapes_roundtrip_losslessly() {
        let pr = json!({
            "iid": 0, "number": 88, "title": "Draft: feat", "state": "open",
            "sourceBranch": "feat/x", "targetBranch": "main",
            "webUrl": "https://github.com/o/r/pull/88", "author": "alice",
            "draft": true, "description": "body", "headSha": "abc123",
            "updatedAt": "2027-01-01T00:00:00Z", "ciStatus": "success",
            "checksPassed": 3, "checksFailed": 0, "checksPending": 1, "checksTotal": 4
        });
        assert_roundtrip(pr.clone(), |dto: &GetReviewResponse| {
            assert!(matches!(dto, GetReviewResponse::Github(item) if item.number == 88));
        });
        assert_roundtrip(
            json!({ "prs": [pr], "repo": "o/r" }),
            |dto: &ListReviewsResponse| {
                assert!(
                    matches!(dto, ListReviewsResponse::Github(list) if list.prs.len() == 1 && list.repo.as_deref() == Some("o/r"))
                );
            },
        );
        assert_roundtrip(
            json!({ "prs": [], "repo": null }),
            |dto: &ListReviewsResponse| {
                assert!(
                    matches!(dto, ListReviewsResponse::Github(list) if list.prs.is_empty() && list.repo.is_none())
                );
            },
        );
        assert_roundtrip(
            json!({
                "number": null, "url": "https://github.com/o/r/pull/88", "draft": true,
                "sourceBranch": "feat/x", "targetBranch": "main", "title": "Draft: feat",
                "policyNote": "draft only"
            }),
            |dto: &CreateDraftReviewResponse| {
                assert!(
                    dto.number().is_none() && dto.url() == Some("https://github.com/o/r/pull/88")
                );
            },
        );
        assert_roundtrip(
            json!({
                "files": [{
                    "path": "src/a.rs", "oldPath": null, "status": "modified",
                    "oldContent": "a\n", "newContent": "b\n", "additions": 1, "deletions": 1,
                    "staged": false, "unstaged": false
                }],
                "count": 1, "patch": "diff --git a/src/a.rs b/src/a.rs\n",
                "summary": { "files": 1, "additions": 1, "deletions": 1, "truncated": false }
            }),
            |dto: &ReviewDiffResponse| assert_eq!(dto.count, 1),
        );
        assert_roundtrip(
            json!({
                "number": 88,
                "checks": [{
                    "name": "ci", "status": "in_progress", "rawState": "IN_PROGRESS",
                    "workflow": "CI", "description": "", "link": "",
                    "startedAt": "2027-01-01T00:00:00Z", "completedAt": ""
                }],
                "summary": { "total": 1, "passed": 0, "failed": 0, "pending": 1, "ciStatus": "pending" }
            }),
            |dto: &ReviewChecksResponse| assert_eq!(dto.summary.ci_status, "pending"),
        );
        assert_roundtrip(
            json!({
                "number": 88,
                "comments": [{
                    "id": "issue:1", "kind": "issue", "author": "bob", "body": "LGTM",
                    "path": null, "line": null, "createdAt": "2027-01-01T00:00:00Z",
                    "url": "https://github.com/o/r/issues/88#issuecomment-1"
                }]
            }),
            |dto: &ReviewCommentsResponse| assert_eq!(dto.comments.len(), 1),
        );
    }

    #[test]
    fn gitlab_shapes_roundtrip_losslessly() {
        assert_roundtrip(
            json!({
                "mrs": [{
                    "iid": 7, "id": 700, "projectId": 42, "title": "Draft: 特性 X",
                    "state": "opened", "sourceBranch": "feat/x", "targetBranch": "main",
                    "headSha": null, "webUrl": "https://git.local/mr/7", "author": "alice",
                    "draft": true, "description": null
                }],
                "baseUrl": "https://git.local"
            }),
            |dto: &ListReviewsResponse| {
                assert!(matches!(dto, ListReviewsResponse::Gitlab(list) if list.mrs.len() == 1));
            },
        );
        assert_roundtrip(
            json!({
                "iid": 7, "title": "Draft: 特性 X", "state": "opened", "draft": true,
                "sourceBranch": "feat/x", "targetBranch": "main",
                "webUrl": "https://git.local/mr/7", "author": "Alice", "sha": null,
                "mergeStatus": "can_be_merged", "description": null
            }),
            |dto: &GetReviewResponse| {
                assert!(matches!(dto, GetReviewResponse::Gitlab(detail) if detail.iid == Some(7)));
            },
        );
        assert_roundtrip(
            json!({
                "iid": 7, "webUrl": "https://git.local/mr/7", "state": "opened",
                "draft": true, "sha": "deadbeef", "policyNote": "policy"
            }),
            |dto: &CreateDraftReviewResponse| {
                assert!(
                    matches!(dto, CreateDraftReviewResponse::Gitlab(_)) && dto.number() == Some(7)
                );
            },
        );
        assert_roundtrip(
            json!({
                "projects": [{
                    "id": 42, "name": "demo-app", "pathWithNamespace": "team/demo-app",
                    "webUrl": "https://git.local/team/demo-app"
                }]
            }),
            |dto: &ListProjectsResponse| assert_eq!(dto.projects.len(), 1),
        );
        assert_roundtrip(
            json!({
                "ok": true, "baseUrl": "https://git.local", "hasToken": true,
                "tokenSource": "file"
            }),
            |dto: &TestConnectionResponse| assert!(dto.ok && dto.has_token),
        );
    }
}
