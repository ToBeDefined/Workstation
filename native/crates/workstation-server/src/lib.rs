pub mod acp_stdio;
pub mod app_runtime;
pub mod attachments;
pub mod auth;
pub mod bridge;
pub mod capsule;
pub mod cli_output;
pub mod code_host;
pub mod db;
pub mod drivers;
pub mod editor;
pub mod gitlab;
pub mod gitops;
pub mod hub;
pub mod mcp;
pub mod ndjson;
pub mod policy;
pub mod read_model;
pub mod rpc_pipe;
pub mod server;
pub mod store;
pub mod supervisor;
pub(crate) mod tail_buffer;
pub mod types;
pub mod verify;
pub mod workflow;
pub(crate) mod workflow_edit;
pub mod workflow_templates;
pub(crate) mod workflow_validate;
pub mod workspace;

use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::watch;

#[derive(Clone)]
pub struct ServerConfig {
    pub home: PathBuf,
    pub socket_path: PathBuf,
    pub omp_bin: Option<String>,
    pub baguette_bin: Option<String>,
    pub xcrun_bin: Option<String>,
    pub adb_bin: Option<String>,
    pub wss_bind: Option<String>,
    pub wss_plain_loopback: bool,
    pub tls_cert: Option<PathBuf>,
    pub tls_key: Option<PathBuf>,
    pub remote_enabled: bool,
    pub public_base_url: Option<String>,
    pub totp_secret_hex: Option<String>,
    pub allowed_workspace_roots: Vec<PathBuf>,
    pub git_allow_hooks: bool,
    pub git_allow_custom_ssh_command: bool,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            home: PathBuf::from("/tmp/workstation-home"),
            socket_path: PathBuf::from("/tmp/workstation-home/workstation.sock"),
            omp_bin: None,
            baguette_bin: None,
            xcrun_bin: None,
            adb_bin: None,
            wss_bind: None,
            wss_plain_loopback: true,
            tls_cert: None,
            tls_key: None,
            remote_enabled: false,
            public_base_url: None,
            totp_secret_hex: None,
            allowed_workspace_roots: Vec::new(),
            git_allow_hooks: false,
            git_allow_custom_ssh_command: false,
        }
    }
}

pub struct AppState {
    pub config: ServerConfig,
    pub store: store::Store,
    pub hub: Arc<hub::Hub>,
    pub supervisor: Arc<supervisor::Supervisor>,
    pub gitlab: gitlab::GitlabClient,
    pub auth: Arc<auth::AuthManager>,
    pub app_runtime: Arc<app_runtime::AppRuntime>,
    pub workspace_roots_cache: Arc<workspace::WorkspaceRootsCache>,
    pub started_at: i64,
    pub shutdown_tx: watch::Sender<bool>,
}

pub(crate) async fn wait_for_true(rx: &mut watch::Receiver<bool>) {
    let _ = rx.wait_for(|&v| v).await;
}

impl AppState {
    pub async fn acceptance_criteria(&self, task_id: &str) -> Vec<String> {
        let wus = self
            .store
            .list_work_units(task_id)
            .await
            .unwrap_or_default();
        wus.into_iter().map(|w| w.title).collect()
    }

    pub async fn max_attempts(&self, store: &store::Store, task_id: &str) -> Option<i64> {
        store
            .get_task(task_id)
            .await
            .ok()
            .flatten()
            .map(|t| t.max_attempts)
    }

    pub fn spawn_maintenance(self: &Arc<Self>) {
        let s = self.clone();
        let mut shutdown_rx = self.shutdown_tx.subscribe();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(30));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    _ = tick.tick() => {
                        s.store.reconcile_leases().await.ok();
                        if s.store.sweep_storage(20_000).await.unwrap_or(0) > 0 {
                            // compact/checkpoint handled in sqlite pragma settings
                        }
                    }
                    _ = wait_for_true(&mut shutdown_rx) => {
                        break;
                    }
                }
            }
        });
    }

    pub async fn shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
        if let Ok(map) = self.supervisor.runtimes.try_lock() {
            for rt in map.values() {
                rt.flags
                    .cancel_requested
                    .store(true, std::sync::atomic::Ordering::SeqCst);
                rt.set_cancel(true);
                rt.wf_notify.notify_waiters();
                if let Ok(mut g) = rt.driver.try_lock()
                    && let Some(h) = g.take()
                {
                    h.close();
                }
            }
        }
        self.store.db.close().await;
    }

    #[cfg(test)]
    pub(crate) async fn for_test() -> (tempfile::TempDir, Arc<Self>) {
        let dir = tempfile::tempdir().expect("create test tempdir");
        let db = db::Db::open(&dir.path().join("test.db"))
            .await
            .expect("open test db");
        let hub = Arc::new(hub::Hub::new());
        let store = store::Store::new(db, hub.clone());
        let auth = auth::AuthManager::load_or_init(store.clone(), dir.path());
        let supervisor = Arc::new(supervisor::Supervisor::new(dir.path().to_path_buf(), None));
        let config = ServerConfig {
            home: dir.path().to_path_buf(),
            socket_path: dir.path().join("workstation.sock"),
            allowed_workspace_roots: vec![dir.path().to_path_buf()],
            ..Default::default()
        };
        let gitlab = gitlab::GitlabClient::for_test(
            "http://127.0.0.1:1",
            None,
            Some(store.clone()),
            Some(dir.path().to_path_buf()),
        );
        let (shutdown_tx, _) = watch::channel(false);
        let workspace_roots_cache = workspace::WorkspaceRootsCache::new(&config);
        let workspace_roots_cache = Arc::new(workspace_roots_cache);
        let state = Arc::new({
            let app_runtime = Arc::new(app_runtime::AppRuntime::new(
                &config,
                &gitlab,
                workspace_roots_cache.clone(),
                store.clone(),
            ));
            Self {
                config,
                store,
                hub,
                supervisor,
                gitlab,
                auth,
                app_runtime,
                workspace_roots_cache,
                started_at: types::now_ms(),
                shutdown_tx,
            }
        });
        (dir, state)
    }
}
