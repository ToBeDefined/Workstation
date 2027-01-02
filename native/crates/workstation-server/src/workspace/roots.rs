use super::*;

#[derive(Clone)]
pub struct PreparedWorkspace {
    pub effective_cwd: String,
    pub workspace_mode: String,
    pub pool_slot_id: Option<String>,
    pub worktree_repo_root: Option<String>,
    pub worktree_path: Option<String>,
    pub writer_scope: String,
    pub lease_holder: String,
    pub family_shared: bool,
}

pub(crate) fn is_inside_server_home(canon_path: &Path, server_home: &Path) -> bool {
    let canon_home =
        std::fs::canonicalize(server_home).unwrap_or_else(|_| server_home.to_path_buf());
    canon_path.starts_with(&canon_home)
}

pub(super) fn is_disallowed_workspace_root(
    canon_root: &Path,
    canon_home: &Path,
    canon_user_home: Option<&Path>,
) -> bool {
    if canon_root.parent().is_none() {
        return true;
    }
    if canon_root.starts_with(canon_home) {
        return true;
    }
    if canon_user_home.is_some_and(|uh| uh.starts_with(canon_root)) {
        return true;
    }
    crate::drivers::has_sensitive_dir_component(canon_root)
}

pub(crate) async fn resolve_allowed_workspace_root(
    state: &crate::AppState,
    auth: &crate::server::ConnAuth,
    requested_cwd: &str,
) -> RpcResult<PathBuf> {
    resolve_workspace_root(
        &state.workspace_roots_cache,
        &state.store,
        auth,
        requested_cwd,
    )
    .await
}

pub(crate) async fn resolve_workspace_root(
    roots: &WorkspaceRootsCache,
    store: &Store,
    auth: &crate::server::ConnAuth,
    requested_cwd: &str,
) -> RpcResult<PathBuf> {
    let trimmed = requested_cwd.trim();
    if trimmed.is_empty() {
        return Err(RpcError::invalid("cwd required"));
    }
    let canon_cwd = match tokio::fs::canonicalize(trimmed).await {
        Ok(p) => p,
        Err(e) => {
            if auth.full {
                return Err(RpcError::not_found(format!("工程目录不存在: {}", e)));
            }
            return Err(RpcError::forbidden("workspace root is not allowed")
                .with_reason("workspace_root_forbidden"));
        }
    };

    if canon_cwd.starts_with(roots.canon_home()) {
        return Err(
            RpcError::forbidden("access to server home directory is forbidden")
                .with_reason("server_home_forbidden"),
        );
    }
    if crate::drivers::has_sensitive_dir_component(&canon_cwd) {
        return Err(
            RpcError::forbidden("access to sensitive or .git directory is forbidden")
                .with_reason("sensitive_path_forbidden"),
        );
    }

    if auth.full {
        return Ok(canon_cwd);
    }

    if roots.matches_static_root(&canon_cwd) {
        return Ok(canon_cwd);
    }

    let registered_roots = roots.registered_roots(store).await;
    if registered_roots
        .iter()
        .any(|root| canon_cwd.starts_with(root))
    {
        Ok(canon_cwd)
    } else {
        Err(
            RpcError::forbidden("cwd is outside registered workspace roots")
                .with_reason("workspace_root_forbidden"),
        )
    }
}
