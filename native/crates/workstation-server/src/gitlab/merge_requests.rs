use super::{GitlabClient, enc, internal_err};
use crate::types::*;
use serde_json::{Value, json};

impl GitlabClient {
    pub async fn list_projects(&self, search: Option<&str>) -> RpcResult<Value> {
        let (base, tok, _) = self.effective().await?;
        let q = search.map(enc).unwrap_or_default();
        let url = format!(
            "{}/api/v4/projects?membership=true&simple=true&per_page=30&order_by=last_activity_at&search={}",
            base, q
        );
        let resp = self
            .authed(reqwest::Method::GET, &url, &tok)
            .send()
            .await
            .map_err(|e| {
                RpcError::new("UPSTREAM_ERROR", format!("gitlab request failed: {}", e))
            })?;
        if !resp.status().is_success() {
            return Err(RpcError::new(
                "GITLAB_API_ERROR",
                format!("GitLab HTTP {}", resp.status().as_u16()),
            ));
        }
        let arr: Value = resp.json().await.map_err(internal_err)?;
        let items: Vec<Value> = arr.as_array().cloned().unwrap_or_default().into_iter().map(|p| json!({
            "id": p.get("id"), "name": p.get("name"), "pathWithNamespace": p.get("path_with_namespace"), "webUrl": p.get("web_url"),
        })).collect();
        Ok(json!({ "projects": items }))
    }

    pub async fn test_connection(&self) -> RpcResult<Value> {
        let (base, tok, src) = self.effective().await?;
        let url = format!("{}/api/v4/projects?per_page=1&membership=true", base);
        let resp = self
            .authed(reqwest::Method::GET, &url, &tok)
            .send()
            .await
            .map_err(|e| {
                RpcError::new("UPSTREAM_ERROR", format!("gitlab request failed: {}", e))
            })?;
        let code = resp.status().as_u16();
        if !resp.status().is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(RpcError::new(
                "GITLAB_API_ERROR",
                format!(
                    "GitLab 连接测试失败 HTTP {}: {}",
                    code,
                    truncate_chars(&body, 200)
                ),
            )
            .with_reason("gitlab_auth_failed"));
        }
        Ok(json!({ "ok": true, "baseUrl": base, "hasToken": tok.is_some(), "tokenSource": src }))
    }

    pub async fn list_mrs(&self, project_id: &str, state: Option<&str>) -> RpcResult<Value> {
        let (base, tok, _) = self.effective().await?;
        let st = state.unwrap_or("opened");
        let url = format!(
            "{}/api/v4/projects/{}/merge_requests?state={}&per_page=50&order_by=updated_at&sort=desc",
            base,
            enc(project_id),
            enc(st)
        );
        let resp = self
            .authed(reqwest::Method::GET, &url, &tok)
            .send()
            .await
            .map_err(|e| {
                RpcError::new("UPSTREAM_ERROR", format!("gitlab request failed: {}", e))
            })?;
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            return Err(RpcError::new(
                "GITLAB_API_ERROR",
                format!("GitLab HTTP {}: {}", code, truncate_chars(&body, 400)),
            ));
        }
        let arr: Value = resp.json().await.map_err(internal_err)?;
        let items: Vec<Value> = arr.as_array().cloned().unwrap_or_default().into_iter().map(|m| json!({
            "iid": m.get("iid"), "id": m.get("id"), "projectId": m.get("project_id"), "title": m.get("title"),
            "state": m.get("state"), "sourceBranch": m.get("source_branch"), "targetBranch": m.get("target_branch"),
            "headSha": m.get("sha"), "webUrl": m.get("web_url"), "author": m.get("author").and_then(|a| a.get("username")),
            "draft": m.get("draft"), "description": m.get("description").and_then(Value::as_str).map(|s| truncate_chars(s, 500).to_string()),
        })).collect();
        Ok(json!({ "mrs": items, "baseUrl": base }))
    }

    pub async fn get_mr(&self, project_id: &str, iid: i64) -> RpcResult<Value> {
        let (base, tok, _) = self.effective().await?;
        let url = format!(
            "{}/api/v4/projects/{}/merge_requests/{}",
            base,
            enc(project_id),
            iid
        );
        let resp = self
            .authed(reqwest::Method::GET, &url, &tok)
            .send()
            .await
            .map_err(|e| {
                RpcError::new("UPSTREAM_ERROR", format!("gitlab MR request failed: {}", e))
            })?;
        if !resp.status().is_success() {
            return Err(RpcError::new(
                "GITLAB_API_ERROR",
                format!("GitLab HTTP {}", resp.status().as_u16()),
            ));
        }
        let m: Value = resp.json().await.map_err(internal_err)?;
        Ok(json!({
            "iid": m.get("iid"), "title": m.get("title"), "state": m.get("state"), "draft": m.get("draft"),
            "sourceBranch": m.get("source_branch"), "targetBranch": m.get("target_branch"), "webUrl": m.get("web_url"),
            "author": m.get("author").and_then(|a| a.get("name")).or_else(|| m.get("author").and_then(|a| a.get("username"))),
            "sha": m.get("sha"), "mergeStatus": m.get("merge_status"), "description": m.get("description").and_then(Value::as_str).map(|s| truncate_chars(s, 4000).to_string()),
        }))
    }

    pub async fn get_mr_diff(
        &self,
        project_id: &str,
        iid: i64,
    ) -> RpcResult<(Vec<DiffFileEntry>, String, Value)> {
        let (base, tok, _) = self.effective().await?;
        let url = format!(
            "{}/api/v4/projects/{}/merge_requests/{}/diffs?per_page=100",
            base,
            enc(project_id),
            iid
        );
        let resp = self
            .authed(reqwest::Method::GET, &url, &tok)
            .send()
            .await
            .map_err(|e| RpcError::new("UPSTREAM_ERROR", format!("gitlab diff failed: {}", e)))?;
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            return Err(RpcError::new(
                "GITLAB_API_ERROR",
                format!("GitLab HTTP {}", code),
            ));
        }
        let arr: Value = resp.json().await.map_err(internal_err)?;
        let mut out = Vec::new();
        let mut full_patch = String::new();
        if let Some(list) = arr.as_array() {
            for item in list.iter().take(200) {
                let patch = item.get("diff").and_then(Value::as_str).unwrap_or("");
                let (old_c, new_c, adds, dels) = expand_patch(patch);
                let new_file = item
                    .get("new_file")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let del_file = item
                    .get("deleted_file")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let new_path = item
                    .get("new_path")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let old_path = item
                    .get("old_path")
                    .and_then(Value::as_str)
                    .map(|s| s.to_string());
                let old_p = old_path.as_deref().unwrap_or(&new_path);
                if !patch.is_empty() {
                    if !patch.starts_with("diff --git ") {
                        full_patch.push_str(&format!("diff --git a/{} b/{}\n", old_p, new_path));
                        if new_file {
                            full_patch.push_str(&format!(
                                "new file mode 100644\n--- /dev/null\n+++ b/{}\n",
                                new_path
                            ));
                        } else if del_file {
                            full_patch.push_str(&format!(
                                "deleted file mode 100644\n--- a/{}\n+++ /dev/null\n",
                                old_p
                            ));
                        } else {
                            full_patch.push_str(&format!("--- a/{}\n+++ b/{}\n", old_p, new_path));
                        }
                    }
                    full_patch.push_str(patch);
                    if !patch.ends_with('\n') {
                        full_patch.push('\n');
                    }
                }
                out.push(DiffFileEntry {
                    path: new_path,
                    old_path,
                    status: if new_file {
                        "added"
                    } else if del_file {
                        "deleted"
                    } else {
                        "modified"
                    }
                    .into(),
                    old_content: if new_file { String::new() } else { old_c },
                    new_content: if del_file { String::new() } else { new_c },
                    additions: adds,
                    deletions: dels,
                    staged: false,
                    unstaged: false,
                });
            }
        }
        let total_adds: i64 = out.iter().map(|f| f.additions).sum();
        let total_dels: i64 = out.iter().map(|f| f.deletions).sum();
        let max_patch_bytes = 4 * 1024 * 1024;
        let truncated = full_patch.len() > max_patch_bytes;
        if truncated {
            let mut end = max_patch_bytes;
            while !full_patch.is_char_boundary(end) && end > 0 {
                end -= 1;
            }
            full_patch.truncate(end);
        }
        let summary = json!({
            "files": out.len(),
            "additions": total_adds,
            "deletions": total_dels,
            "truncated": truncated,
        });
        Ok((out, full_patch, summary))
    }

    pub async fn create_draft_mr(
        &self,
        project_id: &str,
        source_branch: &str,
        target_branch: &str,
        title: &str,
        description: &str,
    ) -> RpcResult<Value> {
        let (base, tok, _) = self.effective().await?;
        let url = format!(
            "{}/api/v4/projects/{}/merge_requests",
            base,
            enc(project_id)
        );
        let t = if title.starts_with("Draft:") || title.starts_with("draft:") {
            title.to_string()
        } else {
            format!("Draft: {}", title)
        };
        let body = json!({
            "source_branch": source_branch, "target_branch": target_branch, "title": t,
            "description": description, "remove_source_branch": false, "squash": false
        });
        let resp = self
            .authed(reqwest::Method::POST, &url, &tok)
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                RpcError::new("UPSTREAM_ERROR", format!("gitlab create MR failed: {}", e))
            })?;
        if !resp.status().is_success() {
            let code = resp.status().as_u16();
            let txt = resp.text().await.unwrap_or_default();
            return Err(RpcError::new(
                "GITLAB_API_ERROR",
                format!(
                    "create Draft MR HTTP {}: {}",
                    code,
                    truncate_chars(&txt, 400)
                ),
            ));
        }
        let v: Value = resp.json().await.map_err(internal_err)?;
        Ok(json!({
            "iid": v.get("iid"), "webUrl": v.get("web_url"), "state": v.get("state"), "draft": v.get("draft"), "sha": v.get("sha"),
            "policyNote": "已创建 Draft MR（不自动合并，合并必须由人工在 GitLab 完成）"
        }))
    }
}

pub fn expand_patch(patch: &str) -> (String, String, i64, i64) {
    let mut old_lines: Vec<String> = Vec::new();
    let mut new_lines: Vec<String> = Vec::new();
    let mut adds = 0i64;
    let mut dels = 0i64;
    for line in patch.lines() {
        if line.starts_with("@@")
            || line.starts_with("diff --git")
            || line.starts_with("index ")
            || line.starts_with("--- ")
            || line.starts_with("+++ ")
        {
            continue;
        }
        if line.starts_with('\\') {
            continue;
        }
        let bytes = line.as_bytes();
        if bytes.first() == Some(&b'+') {
            new_lines.push(line[1..].to_string());
            adds += 1;
        } else if bytes.first() == Some(&b'-') {
            old_lines.push(line[1..].to_string());
            dels += 1;
        } else {
            let content = if bytes.first() == Some(&b' ') {
                &line[1..]
            } else {
                line
            };
            old_lines.push(content.to_string());
            new_lines.push(content.to_string());
        }
    }
    let mut o = old_lines.join("\n");
    let mut n = new_lines.join("\n");
    if !o.is_empty() {
        o.push('\n');
    }
    if !n.is_empty() {
        n.push('\n');
    }
    (o, n, adds, dels)
}
