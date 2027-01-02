use super::workspace::DiffFileEntry;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoDiffParams {
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub repo_path: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub selected_path: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoDiffFileParams {
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub repo_path: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoStageParams {
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub repo_path: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoHunkParams {
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub repo_path: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub patch: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoCommitParams {
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub repo_path: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub stage_all: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoPushParams {
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub repo_path: Option<String>,
    #[serde(default)]
    pub remote: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub force: Option<bool>,
    #[serde(default)]
    pub force_with_lease: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoApplyToBaseParams {
    #[serde(alias = "id")]
    pub task_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateDraftPrParams {
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub repo_path: Option<String>,
    #[serde(default)]
    pub source_branch: Option<String>,
    #[serde(default)]
    pub target_branch: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default, alias = "description")]
    pub body: Option<String>,
    #[serde(default)]
    pub draft: Option<bool>,
    #[serde(default)]
    pub auto_merge: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubPrListParams {
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub repo_path: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubPrQueryParams {
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub repo_path: Option<String>,
    #[serde(default)]
    pub number: Option<i64>,
    #[serde(default)]
    pub pr_number: Option<i64>,
    #[serde(default)]
    pub iid: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoTreeParams {
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub repo_path: Option<String>,
    #[serde(default)]
    pub subdir: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoFileParams {
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub repo_path: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoDiffResponse {
    pub files: Vec<DiffFileEntry>,
    pub patch: String,
    pub summary: RepoDiffSummary,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoDiffSummary {
    pub cwd: String,
    pub is_git_repo: bool,
    pub files: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub additions: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deletions: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub truncated: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoCommitResponse {
    pub ok: bool,
    pub branch: String,
    pub commit_sha: String,
    pub short_sha: String,
    pub message: String,
    pub created_branch: bool,
    pub committed_files: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoPushResponse {
    pub ok: bool,
    pub remote: String,
    pub branch: String,
    pub upstream: String,
    pub output: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoApplyToBaseResponse {
    pub ok: bool,
    pub task_id: String,
    pub worktree_path: String,
    pub base_path: String,
    pub applied_files: Vec<String>,
    pub untracked_files: Vec<String>,
    pub additions: i64,
    pub deletions: i64,
    pub worktree_kept: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoPathActionResponse {
    pub ok: bool,
    pub path: String,
    pub action: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoDiscardResponse {
    pub ok: bool,
    pub path: String,
    pub action: String,
    pub mode: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoTreeResponse {
    pub cwd: String,
    pub subdir: String,
    pub parent: Option<String>,
    pub entries: Vec<RepoTreeEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoTreeEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoFileResponse {
    pub path: String,
    pub content: String,
    pub truncated: bool,
    pub total_bytes: u64,
    pub lines: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitlabConfigResponse {
    pub base_url: String,
    pub has_token: bool,
    pub token_source: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RepoBranchInfo;
    use serde_json::json;

    #[test]
    fn params_accept_camel_case_aliases_and_missing_optional_fields() {
        let p: RepoCommitParams = serde_json::from_value(json!({
            "taskId": "t1", "repoPath": "/tmp/r", "message": "m"
        }))
        .unwrap();
        assert_eq!(p.task_id.as_deref(), Some("t1"));
        assert_eq!(p.repo_path.as_deref(), Some("/tmp/r"));
        assert!(p.stage_all.is_none() && p.paths.is_empty());

        let apply: RepoApplyToBaseParams = serde_json::from_value(json!({ "id": "t9" })).unwrap();
        assert_eq!(apply.task_id, "t9");

        let pr: CreateDraftPrParams = serde_json::from_value(json!({
            "sourceBranch": "feat", "title": "T", "description": "body", "autoMerge": false
        }))
        .unwrap();
        assert_eq!(pr.body.as_deref(), Some("body"));
        assert_eq!(pr.auto_merge, Some(false));
        assert_eq!(pr.draft, None);

        let q: GitHubPrQueryParams = serde_json::from_value(json!({ "prNumber": 7 })).unwrap();
        assert_eq!(q.pr_number, Some(7));
        let q2: GitHubPrQueryParams = serde_json::from_value(json!({ "iid": 3 })).unwrap();
        assert_eq!(q2.iid, Some(3));

        let diff: RepoDiffParams = serde_json::from_value(json!({
            "selectedPath": "src/a.rs", "extraIgnored": true
        }))
        .unwrap();
        assert_eq!(diff.selected_path.as_deref(), Some("src/a.rs"));
    }

    #[test]
    fn response_dtos_preserve_null_and_field_names_on_roundtrip() {
        let tree_val = json!({
            "cwd": "/r", "subdir": "", "parent": null,
            "entries": [{"name": "src", "path": "src", "isDir": true, "size": 0}]
        });
        let tree: RepoTreeResponse = serde_json::from_value(tree_val.clone()).unwrap();
        assert_eq!(serde_json::to_value(&tree).unwrap(), tree_val);

        let branch = RepoBranchInfo {
            branch: None,
            ..RepoBranchInfo::default()
        };
        assert!(
            serde_json::to_value(&branch)
                .unwrap()
                .get("branch")
                .is_some()
        );
    }

    #[test]
    fn adapter_from_value_response_shapes_roundtrip_losslessly() {
        macro_rules! rt {
            ($ty:ty, $val:expr) => {{
                let v: serde_json::Value = $val;
                let parsed: $ty = serde_json::from_value(v.clone()).unwrap();
                assert_eq!(serde_json::to_value(parsed).unwrap(), v);
            }};
        }
        rt!(
            RepoDiffSummary,
            json!({"cwd": "/repo", "isGitRepo": true, "files": 2, "additions": 5, "deletions": 3, "truncated": false})
        );
        rt!(
            RepoPathActionResponse,
            json!({"ok": true, "path": "src/a.rs", "action": "stage"})
        );
        rt!(
            RepoDiscardResponse,
            json!({"ok": true, "path": "src/a.rs", "action": "discard", "mode": "restored_head"})
        );
        rt!(
            RepoFileResponse,
            json!({"path": "a.txt", "content": "hi", "truncated": false, "totalBytes": 2, "lines": 1})
        );
        rt!(
            GitlabConfigResponse,
            json!({"baseUrl": "https://gitlab.com", "hasToken": false, "tokenSource": "none"})
        );
        rt!(
            crate::GitlabCreateReviewResponse,
            json!({"iid": null, "webUrl": null, "state": null, "draft": null, "sha": null, "policyNote": "p"})
        );
    }
}
