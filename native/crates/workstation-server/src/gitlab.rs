use crate::store::Store;
use crate::types::*;
use serde_json::{Value, json};
use std::path::PathBuf;

#[derive(Clone)]
pub struct GitlabClient {
    pub base_url: String,
    pub token: Option<String>,
    pub store: Option<Store>,
    pub home: Option<PathBuf>,
    client: reqwest::Client,
}

fn build_http_client() -> reqwest::Client {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.error("too many redirects");
        }
        if let Some(prev) = attempt.previous().last() {
            let same_origin = prev.scheme() == attempt.url().scheme()
                && prev.host_str() == attempt.url().host_str()
                && prev.port_or_known_default() == attempt.url().port_or_known_default();
            if !same_origin {
                return attempt.error("refusing cross-origin redirect for GitLab request");
            }
        }
        attempt.follow()
    });
    reqwest::Client::builder()
        .redirect(policy)
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

pub(crate) fn validate_gitlab_base_url(raw: &str) -> RpcResult<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(RpcError::invalid(
            "GitLab URL 不能为空，必须使用 https://（本机回环测试可用 http://127.0.0.1）",
        ));
    }
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|e| RpcError::invalid(format!("GitLab URL 格式无效: {}", e)))?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(RpcError::invalid("GitLab URL 不能包含嵌入的用户名或密码"));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(RpcError::invalid("GitLab URL 不能包含查询参数或片段"));
    }
    let host_str = parsed
        .host_str()
        .ok_or_else(|| RpcError::invalid("GitLab URL 缺少主机名"))?;
    match parsed.scheme() {
        "https" => {}
        "http" => {
            let unbracketed = host_str
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
                .unwrap_or(host_str);
            let is_loopback = unbracketed.eq_ignore_ascii_case("localhost")
                || unbracketed
                    .parse::<std::net::IpAddr>()
                    .map(|ip| ip.is_loopback())
                    .unwrap_or(false);
            if !is_loopback {
                return Err(RpcError::invalid(
                    "GitLab URL 必须使用 https://（本机回环测试可用 http://127.0.0.1）",
                ));
            }
        }
        _ => {
            return Err(RpcError::invalid(
                "GitLab URL 必须使用 https://（本机回环测试可用 http://127.0.0.1）",
            ));
        }
    }
    Ok(parsed.as_str().trim_end_matches('/').to_string())
}

impl GitlabClient {
    pub fn from_env() -> Self {
        let base = std::env::var("WORKSTATION_GITLAB_URL")
            .unwrap_or_else(|_| "https://gitlab.com".into())
            .trim_end_matches('/')
            .to_string();
        let token = std::env::var("WORKSTATION_GITLAB_TOKEN")
            .ok()
            .filter(|s| !s.is_empty());
        Self {
            base_url: base,
            token,
            store: None,
            home: None,
            client: build_http_client(),
        }
    }

    pub fn with_runtime(mut self, store: Store, home: PathBuf) -> Self {
        self.store = Some(store);
        self.home = Some(home);
        self
    }

    #[cfg(test)]
    pub(crate) fn for_test(
        base_url: impl Into<String>,
        token: Option<String>,
        store: Option<Store>,
        home: Option<PathBuf>,
    ) -> Self {
        Self {
            base_url: base_url.into(),
            token,
            store,
            home,
            client: build_http_client(),
        }
    }

    async fn load_token(&self) -> (Option<String>, String) {
        let mut token = self.token.clone();
        let mut source = if token.is_some() {
            "env_or_config".into()
        } else {
            "none".into()
        };
        if let Some(h) = &self.home {
            let p = h.join("secrets/gitlab-token");
            if let Ok(raw) = tokio::fs::read_to_string(&p).await {
                let t = raw.trim().to_string();
                if !t.is_empty() {
                    token = Some(t);
                    source = "secrets_file_0600".into();
                }
            }
        }
        (token, source)
    }

    async fn effective(&self) -> RpcResult<(String, Option<String>, String)> {
        let mut base = self.base_url.clone();
        if let Some(st) = &self.store
            && let Some(b) = st
                .meta_get("gitlab.baseUrl")
                .await
                .filter(|s| !s.trim().is_empty())
        {
            base = b;
        }
        let validated_base = validate_gitlab_base_url(&base)?;
        let (token, source) = self.load_token().await;
        Ok((validated_base, token, source))
    }

    pub async fn public_config(&self) -> Value {
        match self.effective().await {
            Ok((base, tok, src)) => {
                json!({ "baseUrl": base, "hasToken": tok.is_some(), "tokenSource": src })
            }
            Err(_) => {
                let fallback = validate_gitlab_base_url(&self.base_url)
                    .unwrap_or_else(|_| "https://gitlab.com".to_string());
                let (tok, src) = self.load_token().await;
                json!({ "baseUrl": fallback, "hasToken": tok.is_some(), "tokenSource": src })
            }
        }
    }

    pub async fn set_base_url(&self, url: &str) -> RpcResult<()> {
        let normalized = validate_gitlab_base_url(url)?;
        if let Some(st) = &self.store {
            st.meta_set("gitlab.baseUrl", &normalized).await?;
        }
        Ok(())
    }

    pub async fn save_token(&self, token: &str) -> RpcResult<()> {
        let t = token.trim();
        let Some(home) = &self.home else {
            return Err(RpcError::internal(
                "home not configured for secrets storage",
            ));
        };
        let dir = home.join("secrets");
        std::fs::create_dir_all(&dir).map_err(RpcError::internal)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        }
        if t.is_empty() {
            let _ = std::fs::remove_file(dir.join("gitlab-token"));
            return Ok(());
        }
        let file = dir.join("gitlab-token");
        tokio::fs::write(&file, t)
            .await
            .map_err(RpcError::internal)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    fn authed(
        &self,
        method: reqwest::Method,
        url: &str,
        token: &Option<String>,
    ) -> reqwest::RequestBuilder {
        let rb = self
            .client
            .request(method, url)
            .timeout(std::time::Duration::from_secs(30));
        match token {
            Some(t) => rb.header("PRIVATE-TOKEN", t),
            None => rb,
        }
    }
}

mod merge_requests;

pub use merge_requests::expand_patch;

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_' || *b == b'.' || *b == b'~' {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn internal_err<E: std::fmt::Display>(e: E) -> RpcError {
    RpcError::internal(e)
}

#[cfg(test)]
mod tests {
    use super::validate_gitlab_base_url;

    #[test]
    fn validate_gitlab_base_url_accepts_https_and_loopback_http() {
        assert_eq!(
            validate_gitlab_base_url("https://gitlab.example.com/").unwrap(),
            "https://gitlab.example.com"
        );
        assert_eq!(
            validate_gitlab_base_url("https://gitlab.example.com/subpath/").unwrap(),
            "https://gitlab.example.com/subpath"
        );
        assert_eq!(
            validate_gitlab_base_url("http://127.0.0.1:8080/").unwrap(),
            "http://127.0.0.1:8080"
        );
        assert_eq!(
            validate_gitlab_base_url("http://localhost:8080").unwrap(),
            "http://localhost:8080"
        );
        assert_eq!(
            validate_gitlab_base_url("http://[::1]:8080").unwrap(),
            "http://[::1]:8080"
        );
    }

    #[test]
    fn validate_gitlab_base_url_rejects_non_https_and_bypass_urls() {
        for bad in [
            "",
            "   ",
            "http://gitlab.example.com",
            "http://localhost.evil.com",
            "http://127.0.0.1.evil.com",
            "http://127.0.0.1@evil.com",
            "https://user:pass@gitlab.example.com",
            "https://gitlab.example.com?foo=bar",
            "https://gitlab.example.com#frag",
            "file:///etc/passwd",
            "ftp://gitlab.example.com",
            "not a url",
        ] {
            assert!(
                validate_gitlab_base_url(bad).is_err(),
                "expected invalid URL to be rejected: {bad:?}"
            );
        }
    }

    #[test]
    fn enc_preserves_unreserved_and_percent_encodes_special_bytes() {
        assert_eq!(super::enc("abc-123_4.5~"), "abc-123_4.5~");
        assert_eq!(super::enc("group/sub project"), "group%2Fsub%20project");
        assert_eq!(super::enc("a+b?c=1"), "a%2Bb%3Fc%3D1");
    }

    #[test]
    fn expand_patch_reconstructs_old_and_new_content_and_counts_changes() {
        let patch = "\
diff --git a/src/lib.rs b/src/lib.rs
index 111..222 100644
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -1,3 +1,4 @@
 fn main() {
-    println!(\"old\");
+    println!(\"new\");
+    println!(\"extra\");
 }
\\ No newline at end of file
";
        let (old_c, new_c, adds, dels) = super::expand_patch(patch);
        assert_eq!(adds, 2);
        assert_eq!(dels, 1);
        assert_eq!(old_c, "fn main() {\n    println!(\"old\");\n}\n");
        assert_eq!(
            new_c,
            "fn main() {\n    println!(\"new\");\n    println!(\"extra\");\n}\n"
        );

        assert_eq!(
            super::expand_patch(""),
            (String::new(), String::new(), 0, 0)
        );
    }

    #[tokio::test]
    async fn load_token_and_save_token_handle_env_and_secrets_file_precedence() {
        let dir = tempfile::tempdir().unwrap();

        let none_client = super::GitlabClient::for_test(
            "http://127.0.0.1:9999",
            None,
            None,
            Some(dir.path().to_path_buf()),
        );
        assert_eq!(none_client.load_token().await, (None, "none".to_string()));

        let env_client = super::GitlabClient::for_test(
            "http://127.0.0.1:9999",
            Some("env-tok".into()),
            None,
            Some(dir.path().to_path_buf()),
        );
        assert_eq!(
            env_client.load_token().await,
            (Some("env-tok".to_string()), "env_or_config".to_string())
        );

        // Secrets file overrides env token.
        env_client.save_token("  file-tok  ").await.unwrap();
        assert_eq!(
            env_client.load_token().await,
            (
                Some("file-tok".to_string()),
                "secrets_file_0600".to_string()
            )
        );

        // Empty save_token removes secrets file and falls back to env token.
        env_client.save_token("   ").await.unwrap();
        assert_eq!(
            env_client.load_token().await,
            (Some("env-tok".to_string()), "env_or_config".to_string())
        );
    }

    async fn spawn_stub_http_server(
        status_line: &'static str,
        body: String,
    ) -> (String, tokio::sync::oneshot::Receiver<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let _ = tx.send(req);
                let resp = format!(
                    "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
        (format!("http://{}", addr), rx)
    }

    #[tokio::test]
    async fn get_mr_diff_parses_loopback_http_response_and_sends_token() {
        let payload = serde_json::json!([
            {
                "old_path": "src/a.rs",
                "new_path": "src/a.rs",
                "new_file": false,
                "deleted_file": false,
                "diff": "@@ -1,1 +1,2 @@\n-old\n+new\n+more\n"
            },
            {
                "old_path": "src/added.rs",
                "new_path": "src/added.rs",
                "new_file": true,
                "deleted_file": false,
                "diff": "@@ -0,0 +1,1 @@\n+hello\n"
            },
            {
                "old_path": "src/gone.rs",
                "new_path": "src/gone.rs",
                "new_file": false,
                "deleted_file": true,
                "diff": "@@ -1,1 +0,0 @@\n-bye\n"
            }
        ])
        .to_string();

        let (base_url, req_rx) = spawn_stub_http_server("200 OK", payload).await;
        let client = super::GitlabClient::for_test(base_url, Some("glpat-test".into()), None, None);

        let (files, full_patch, summary) = client.get_mr_diff("org/repo", 42).await.unwrap();
        let raw_req = req_rx.await.unwrap();
        assert!(
            raw_req.starts_with(
                "GET /api/v4/projects/org%2Frepo/merge_requests/42/diffs?per_page=100 "
            ),
            "unexpected request line: {raw_req}"
        );
        assert!(
            raw_req
                .to_ascii_lowercase()
                .contains("private-token: glpat-test"),
            "expected PRIVATE-TOKEN header in request: {raw_req}"
        );

        assert_eq!(files.len(), 3);
        assert_eq!(files[0].status, "modified");
        assert_eq!(files[0].additions, 2);
        assert_eq!(files[0].deletions, 1);
        assert_eq!(files[1].status, "added");
        assert_eq!(files[1].old_content, "");
        assert_eq!(files[1].new_content, "hello\n");
        assert_eq!(files[2].status, "deleted");
        assert_eq!(files[2].new_content, "");
        assert_eq!(files[2].old_content, "bye\n");

        assert!(full_patch.contains("diff --git a/src/a.rs b/src/a.rs"));
        assert!(full_patch.contains("new file mode 100644"));
        assert!(full_patch.contains("deleted file mode 100644"));
        assert_eq!(summary["files"], 3);
        assert_eq!(summary["additions"], 3);
        assert_eq!(summary["deletions"], 2);
        assert_eq!(summary["truncated"], false);
    }

    #[tokio::test]
    async fn get_mr_diff_maps_http_error_to_gitlab_api_error() {
        let (base_url, _req_rx) =
            spawn_stub_http_server("401 Unauthorized", r#"{"message":"401"}"#.into()).await;
        let client = super::GitlabClient::for_test(base_url, None, None, None);
        let err = client.get_mr_diff("org/repo", 7).await.unwrap_err();
        assert_eq!(err.code, "GITLAB_API_ERROR");
        assert!(err.message.contains("401"));
    }
}
