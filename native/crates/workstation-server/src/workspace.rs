use crate::gitops;
use crate::store::Store;
use crate::types::*;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const REGISTERED_ROOTS_CACHE_TTL: Duration = Duration::from_secs(5);

struct CachedRegisteredRoots {
    generation: u64,
    refreshed_at: Instant,
    roots: Arc<Vec<PathBuf>>,
}

pub struct WorkspaceRootsCache {
    canon_home: PathBuf,
    canon_user_home: Option<PathBuf>,
    static_allowed_roots: Vec<PathBuf>,
    registered: parking_lot::RwLock<Option<CachedRegisteredRoots>>,
    refresh_lock: tokio::sync::Mutex<()>,
    ttl: Duration,
}

impl WorkspaceRootsCache {
    pub fn new(config: &crate::ServerConfig) -> Self {
        let canon_user_home = std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .and_then(|h| std::fs::canonicalize(PathBuf::from(h)).ok());
        Self::build(config, canon_user_home, REGISTERED_ROOTS_CACHE_TTL)
    }

    #[cfg(test)]
    pub(crate) fn with_user_home_and_ttl(
        config: &crate::ServerConfig,
        canon_user_home: Option<PathBuf>,
        ttl: Duration,
    ) -> Self {
        Self::build(config, canon_user_home, ttl)
    }

    fn build(
        config: &crate::ServerConfig,
        canon_user_home: Option<PathBuf>,
        ttl: Duration,
    ) -> Self {
        let canon_home =
            std::fs::canonicalize(&config.home).unwrap_or_else(|_| config.home.clone());
        let mut static_allowed_roots = Vec::new();
        for cfg_root in &config.allowed_workspace_roots {
            if let Ok(canon_root) = std::fs::canonicalize(cfg_root)
                && !is_disallowed_workspace_root(
                    &canon_root,
                    &canon_home,
                    canon_user_home.as_deref(),
                )
            {
                static_allowed_roots.push(canon_root);
            }
        }
        Self {
            canon_home,
            canon_user_home,
            static_allowed_roots,
            registered: parking_lot::RwLock::new(None),
            refresh_lock: tokio::sync::Mutex::new(()),
            ttl,
        }
    }

    pub fn canon_home(&self) -> &Path {
        &self.canon_home
    }

    pub fn matches_static_root(&self, canon_cwd: &Path) -> bool {
        self.static_allowed_roots
            .iter()
            .any(|root| canon_cwd.starts_with(root))
    }

    pub async fn registered_roots(&self, store: &Store) -> Arc<Vec<PathBuf>> {
        let current_gen = store.pool_roots_generation();
        let now = Instant::now();
        {
            let guard = self.registered.read();
            if let Some(snap) = guard.as_ref()
                && snap.generation == current_gen
                && now.duration_since(snap.refreshed_at) < self.ttl
            {
                return snap.roots.clone();
            }
        }

        let _refresh_guard = self.refresh_lock.lock().await;
        let current_gen = store.pool_roots_generation();
        let now = Instant::now();
        {
            let guard = self.registered.read();
            if let Some(snap) = guard.as_ref()
                && snap.generation == current_gen
                && now.duration_since(snap.refreshed_at) < self.ttl
            {
                return snap.roots.clone();
            }
        }

        // Observe generation before querying SQLite so concurrent import_pool_slots commits
        // bump the generation past observed_gen and force the next caller to refresh.
        let observed_gen = store.pool_roots_generation();
        let raw_roots = store.list_registered_workspace_roots().await;
        let mut roots = Vec::with_capacity(raw_roots.len());
        for raw in raw_roots {
            if let Ok(canon_root) = tokio::fs::canonicalize(&raw).await
                && !is_disallowed_workspace_root(
                    &canon_root,
                    &self.canon_home,
                    self.canon_user_home.as_deref(),
                )
            {
                roots.push(canon_root);
            }
        }
        let roots = Arc::new(roots);
        *self.registered.write() = Some(CachedRegisteredRoots {
            generation: observed_gen,
            refreshed_at: Instant::now(),
            roots: roots.clone(),
        });
        roots
    }
}

mod devices;
mod prepare;
mod roots;

pub use devices::DEVICE_PROBE_TIMEOUT_MS;
pub(crate) use devices::discover_devices_with_tools;
pub use prepare::prepare_workspace;
pub(crate) use prepare::{release_workspace, renew_workspace_lease};
pub use roots::PreparedWorkspace;
use roots::is_disallowed_workspace_root;
pub(crate) use roots::{
    is_inside_server_home, resolve_allowed_workspace_root, resolve_workspace_root,
};

#[cfg(test)]
mod tests;
