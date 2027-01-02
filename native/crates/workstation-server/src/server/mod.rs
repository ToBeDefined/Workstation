mod bridge_subscriptions;
mod gitops;
mod mobile;
pub mod registry;
mod security;
mod system;
mod task;
mod transport;
mod workflow;

pub use registry::{RpcCapabilityModule, RpcContext, RpcFuture, RpcRouter};
pub use transport::BoxedIo;

use crate::gitlab::GitlabClient;
use crate::hub::{Hub, has_scope};
use crate::ndjson::{response_err, response_err_rpc, response_ok};
use crate::store::Store;
use crate::supervisor::Supervisor;
use crate::types::*;
use crate::{AppState, ServerConfig};
use bridge_subscriptions::{
    BridgeSubscriptionCoordinator, event_envelope_to_json, send_cancellable,
};
use futures::StreamExt;
use parking_lot::Mutex as StdMutex;
use security::event_visible_to_auth;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream, UnixListener, UnixStream};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, watch};
use transport::{EventSubState, NdjsonR, NdjsonW, SubSpec, WireRead, WireWrite, WsR, WsW};

const SESSION_RPC_QUEUE_CAP: usize = 512;
const SESSION_PUSH_QUEUE_CAP: usize = 512;
const MAX_PENDING_EVENTS_BUFFER: usize = 2048;

pub struct ServerHandle {
    pub state: Arc<AppState>,
    pub local_addr: Arc<std::sync::Mutex<Option<SocketAddr>>>,
    join_handles: Vec<tokio::task::JoinHandle<()>>,
}

impl ServerHandle {
    pub async fn shutdown(mut self) {
        let _ = self.state.shutdown_tx.send(true);
        self.state.shutdown().await;
        for h in self.join_handles.drain(..) {
            let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        }
    }
}

pub async fn start_server(config: ServerConfig) -> anyhow::Result<ServerHandle> {
    std::fs::create_dir_all(&config.home)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&config.home, std::fs::Permissions::from_mode(0o700));
    }
    if let Some(sock_parent) = config.socket_path.parent() {
        std::fs::create_dir_all(sock_parent).ok();
    }
    if config.socket_path.exists() && UnixStream::connect(&config.socket_path).await.is_ok() {
        return Err(anyhow::anyhow!(
            "another server is already listening at {}",
            config.socket_path.display()
        ));
    }

    let hub = Arc::new(Hub::new());
    let db = crate::db::Db::open(&config.home.join("workstation-server.db")).await?;
    let store = Store::new(db, hub.clone());
    store.reconcile_leases().await.ok();
    if let Err(e) = store.recover_after_restart().await {
        eprintln!(
            "[workstation-server] recover_after_restart warning: {}",
            e.message
        );
    }
    if let Err(e) = store.seed_builtin_templates().await {
        eprintln!(
            "[workstation-server] seed_builtin_templates warning: {}",
            e.message
        );
    }

    let supervisor = Arc::new(Supervisor::new(config.home.clone(), config.omp_bin.clone()));
    {
        let sup_weak = Arc::downgrade(&supervisor);
        store.set_status_hook(Arc::new(move |task_id, status| {
            if let Some(sup) = sup_weak.upgrade() {
                sup.publish_task_status(task_id, status);
            }
        }));
    }
    for tid in store.list_local_trusted_task_ids().await {
        supervisor.authorize_local_task(&tid);
    }
    let gitlab = GitlabClient::from_env().with_runtime(store.clone(), config.home.clone());
    let auth = crate::auth::AuthManager::load_or_init(store.clone(), &config.home);
    let (shutdown_tx, _) = watch::channel(false);

    let workspace_roots_cache = Arc::new(crate::workspace::WorkspaceRootsCache::new(&config));
    let app_runtime = Arc::new(crate::app_runtime::AppRuntime::new(
        &config,
        &gitlab,
        workspace_roots_cache.clone(),
        store.clone(),
    ));
    let state = Arc::new(AppState {
        config: config.clone(),
        store,
        hub,
        supervisor,
        gitlab,
        auth,
        app_runtime,
        workspace_roots_cache,
        started_at: now_ms(),
        shutdown_tx,
    });
    state.spawn_maintenance();

    if config.socket_path.exists() {
        if UnixStream::connect(&config.socket_path).await.is_ok() {
            return Err(anyhow::anyhow!(
                "another server is already listening at {}",
                config.socket_path.display()
            ));
        }
        let _ = std::fs::remove_file(&config.socket_path);
    }
    let uds = UnixListener::bind(&config.socket_path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ =
            std::fs::set_permissions(&config.socket_path, std::fs::Permissions::from_mode(0o600));
    }

    let mut joins = Vec::new();
    {
        let st = state.clone();
        let mut srx = st.shutdown_tx.subscribe();
        let h = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = crate::wait_for_true(&mut srx) => { break; }
                    accept = uds.accept() => {
                        match accept {
                            Ok((stream, _)) => {
                                let st_c = st.clone();
                                tokio::spawn(async move {
                                    let (r, w) = tokio::io::split(stream);
                                    run_session(st_c, NdjsonR::new(r), NdjsonW { w },
                                        vec!["local:all".into(), "local:control".into()], true, "principal-local-uds".into(), "uds".into()).await;
                                });
                            }
                            Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
                        }
                    }
                }
            }
        });
        joins.push(h);
    }

    let local_addr = Arc::new(std::sync::Mutex::new(None));
    if let Some(bind) = &config.wss_bind {
        let is_loopback = bind.starts_with("127.0.0.1:")
            || bind.starts_with("[::1]:")
            || bind.starts_with("localhost:");
        let has_tls = config.tls_cert.is_some() && config.tls_key.is_some();
        if !is_loopback && (!has_tls || !config.remote_enabled) {
            return Err(anyhow::anyhow!(
                "refusing non-loopback bind: requires both TLS cert/key and remote_enabled=true (fail-closed)"
            ));
        }
        if is_loopback && !has_tls && !config.wss_plain_loopback {
            return Err(anyhow::anyhow!(
                "refusing plain loopback WS because wss_plain_loopback=false (pass TLS or enable explicitly)"
            ));
        }
        let listener = TcpListener::bind(bind).await?;
        let actual = listener.local_addr()?;
        *local_addr.lock().unwrap() = Some(actual);

        let acceptor = if has_tls {
            let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
            let certs = load_certs(config.tls_cert.as_ref().unwrap())?;
            let key = load_key(config.tls_key.as_ref().unwrap())?;
            let sc = rustls::ServerConfig::builder_with_provider(Arc::new(
                rustls::crypto::aws_lc_rs::default_provider(),
            ))
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_single_cert(certs, key)?;
            Some(tokio_rustls::TlsAcceptor::from(Arc::new(sc)))
        } else {
            None
        };

        let st = state.clone();
        let mut srx = st.shutdown_tx.subscribe();
        let la = local_addr.clone();
        let h = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = crate::wait_for_true(&mut srx) => { break; }
                    accept = listener.accept() => {
                        let Ok((tcp, peer)) = accept else { continue };
                        let st_c = st.clone();
                        let acc = acceptor.clone();
                        let la_c = la.clone();
                        tokio::spawn(async move {
                            let bound_str = la_c.lock().unwrap().map(|a| a.to_string()).unwrap_or_default();
                            handle_ws_tcp(st_c, tcp, acc, peer, bound_str).await;
                        });
                    }
                }
            }
        });
        joins.push(h);
    }

    Ok(ServerHandle {
        state,
        local_addr,
        join_handles: joins,
    })
}

fn load_certs(p: &Path) -> anyhow::Result<Vec<rustls::pki_types::CertificateDer<'static>>> {
    use rustls::pki_types::pem::PemObject;
    Ok(rustls::pki_types::CertificateDer::pem_file_iter(p)?.collect::<Result<Vec<_>, _>>()?)
}

fn load_key(p: &Path) -> anyhow::Result<rustls::pki_types::PrivateKeyDer<'static>> {
    use rustls::pki_types::pem::PemObject;
    rustls::pki_types::PrivateKeyDer::from_pem_file(p).map_err(|e| match e {
        rustls::pki_types::pem::Error::NoItemsFound => anyhow::anyhow!("no private key found"),
        other => anyhow::Error::new(other),
    })
}

mod session;
mod ws;

use session::{run_session, run_session_with_mode};
#[cfg(test)]
use ws::{derive_expected_htu, split_origin_and_path};
use ws::{handle_ws_auth_login, handle_ws_tcp};

#[derive(Clone)]
pub struct ConnAuth {
    pub scopes: Vec<String>,
    pub full: bool,
    pub principal: String,
    pub peer: String,
}

pub(super) fn need_scope(auth: &ConnAuth, scope: &str) -> RpcResult<()> {
    if has_scope(&auth.scopes, auth.full, scope) {
        Ok(())
    } else {
        Err(
            RpcError::forbidden(format!("missing required scope '{}'", scope))
                .with_reason("scope_missing"),
        )
    }
}

pub(super) fn actor_from_auth(auth: &ConnAuth) -> workstation_application::ActorContext {
    workstation_application::ActorContext::from_transport(
        &auth.principal,
        auth.full,
        auth.scopes.clone(),
    )
}

pub async fn invoke_method(
    state: &Arc<AppState>,
    method: &str,
    params: Value,
    auth: &ConnAuth,
) -> RpcResult<Value> {
    RpcRouter::default_router()
        .dispatch(state, method, params, auth)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use ed25519_dalek::{Signer, SigningKey};
    use std::future::Future;
    use std::pin::Pin;

    const B64_URL: base64::engine::GeneralPurpose =
        base64::engine::general_purpose::URL_SAFE_NO_PAD;

    struct FakeWireRead {
        rx: mpsc::Receiver<Value>,
    }

    impl WireRead for FakeWireRead {
        fn recv_value(
            &mut self,
        ) -> Pin<Box<dyn Future<Output = anyhow::Result<Option<Value>>> + Send + '_>> {
            Box::pin(async move { Ok(self.rx.recv().await) })
        }
    }

    struct FakeWireWrite {
        tx: mpsc::Sender<Value>,
    }

    impl WireWrite for FakeWireWrite {
        fn send_value(
            &mut self,
            v: Value,
        ) -> Pin<Box<dyn Future<Output = anyhow::Result<()>> + Send + '_>> {
            Box::pin(async move {
                self.tx
                    .send(v)
                    .await
                    .map_err(|_| anyhow::anyhow!("fake wire write receiver closed"))
            })
        }
    }

    fn test_ed25519_keypair(seed_byte: u8) -> (SigningKey, Value) {
        let sk = SigningKey::from_bytes(&[seed_byte; 32]);
        let vk = sk.verifying_key();
        let jwk = json!({
            "kty": "OKP",
            "crv": "Ed25519",
            "x": B64_URL.encode(vk.to_bytes()),
        });
        (sk, jwk)
    }

    fn sign_dpop_proof(sk: &SigningKey, jwk: &Value, htm: &str, htu: &str, jti: &str) -> String {
        let header = json!({
            "alg": "EdDSA",
            "typ": "dpop+jwt",
            "jwk": jwk,
        });
        let payload = json!({
            "htm": htm,
            "htu": htu,
            "iat": now_ms() / 1000,
            "jti": jti,
        });
        let h_b64 = B64_URL.encode(serde_json::to_vec(&header).unwrap());
        let p_b64 = B64_URL.encode(serde_json::to_vec(&payload).unwrap());
        let signing_input = format!("{h_b64}.{p_b64}");
        let sig = sk.sign(signing_input.as_bytes());
        format!("{signing_input}.{}", B64_URL.encode(sig.to_bytes()))
    }

    fn auth_with(scopes: &[&str], full: bool) -> ConnAuth {
        ConnAuth {
            scopes: scopes.iter().map(|s| (*s).to_string()).collect(),
            full,
            principal: if full {
                "principal-local-uds".into()
            } else {
                "principal-remote".into()
            },
            peer: if full {
                "uds".into()
            } else {
                "ws:10.0.0.1".into()
            },
        }
    }

    async fn recv_timeout(rx: &mut mpsc::Receiver<Value>) -> Value {
        tokio::time::timeout(Duration::from_secs(3), rx.recv())
            .await
            .expect("timed out waiting for frame")
            .expect("channel closed before receiving frame")
    }

    #[test]
    fn split_origin_and_path_handles_valid_and_invalid_uris() {
        assert_eq!(
            split_origin_and_path("https://example.com/ws/v1"),
            Some(("https://example.com", "/ws/v1"))
        );
        assert_eq!(
            split_origin_and_path("http://127.0.0.1:8787/"),
            Some(("http://127.0.0.1:8787", "/"))
        );
        assert_eq!(split_origin_and_path("https://example.com"), None);
        assert_eq!(split_origin_and_path("example.com/ws"), None);
        assert_eq!(split_origin_and_path(""), None);
    }

    #[test]
    fn derive_expected_htu_handles_public_base_tls_host_fallback_and_stripping() {
        // public_base_url with root path appends cleaned request path (stripping query/fragment)
        assert_eq!(
            derive_expected_htu(
                Some("https://Workstation.Example.COM/"),
                false,
                Some("ignored.local"),
                "127.0.0.1:8787",
                "/ws/rpc?foo=bar#frag",
            )
            .as_deref(),
            Some("https://workstation.example.com/ws/rpc")
        );

        // public_base_url with explicit subpath preserves the normalized base URL
        assert_eq!(
            derive_expected_htu(
                Some("https://proxy.example.com/api/ws"),
                false,
                Some("ignored.local"),
                "127.0.0.1:8787",
                "/other?x=1",
            )
            .as_deref(),
            Some("https://proxy.example.com/api/ws")
        );

        // TLS vs plain HTTP scheme selection with Host header
        assert_eq!(
            derive_expected_htu(
                None,
                true,
                Some("relay.local:443"),
                "127.0.0.1:9",
                "/ws?a=1#b"
            )
            .as_deref(),
            Some("https://relay.local/ws")
        );
        assert_eq!(
            derive_expected_htu(None, false, Some("relay.local:80"), "127.0.0.1:9", "/ws")
                .as_deref(),
            Some("http://relay.local/ws")
        );

        // Host header missing or whitespace falls back to bound_addr
        assert_eq!(
            derive_expected_htu(None, false, None, "127.0.0.1:8787", "relative-no-slash")
                .as_deref(),
            Some("http://127.0.0.1:8787/")
        );
        assert_eq!(
            derive_expected_htu(None, true, Some("   "), "127.0.0.1:8443", "").as_deref(),
            Some("https://127.0.0.1:8443/")
        );

        // Empty Host and empty bound_addr rejected
        assert_eq!(
            derive_expected_htu(None, false, Some("   "), "", "/ws"),
            None
        );
    }

    #[test]
    fn need_scope_checks_full_explicit_and_missing_scopes() {
        assert!(need_scope(&auth_with(&[], true), "local:control").is_ok());
        assert!(need_scope(&auth_with(&["task:read"], false), "task:read").is_ok());
        assert!(need_scope(&auth_with(&["local:read"], false), "gate:read").is_ok());

        let err = need_scope(&auth_with(&["task:read"], false), "gate:resolve").unwrap_err();
        assert_eq!(err.code, "POLICY_DENIED");
        assert_eq!(err.reason_code.as_deref(), Some("scope_missing"));
    }

    #[tokio::test]
    async fn handle_ws_auth_login_enforces_lockout_htu_dpop_thumbprint_and_clears_failures() {
        let (_dir, state) = AppState::for_test().await;
        let expected_htu = "https://workstation.local/ws";
        let (sk_a, jwk_a) = test_ed25519_keypair(0x11);
        let (sk_b, jwk_b) = test_ed25519_keypair(0x22);

        let issued = state
            .auth
            .create_token(
                "user-1",
                vec!["task:read".into(), "gate:read".into()],
                Some(60_000),
                Some(jwk_a.clone()),
                "remote",
            )
            .await
            .unwrap();
        let token = issued["token"].as_str().unwrap().to_string();

        // Missing expected_htu records failures; 8 failures lock the IP (with ws: prefix stripped)
        let lock_peer = "ws:198.51.100.10";
        for _ in 0..8 {
            let err = handle_ws_auth_login(&state, lock_peer, &json!({ "token": token }), None)
                .await
                .unwrap_err();
            assert_eq!(err.0, "UNAUTHENTICATED");
            assert_eq!(err.2, "bad_credentials");
        }
        assert!(state.auth.is_ip_locked("198.51.100.10"));
        let locked_err = handle_ws_auth_login(
            &state,
            lock_peer,
            &json!({
                "token": token,
                "dpop": sign_dpop_proof(&sk_a, &jwk_a, "WS", expected_htu, "jti-locked-0001"),
            }),
            Some(expected_htu),
        )
        .await
        .unwrap_err();
        assert_eq!(locked_err.0, "RATE_LIMITED");
        assert_eq!(locked_err.2, "locked");

        // Fresh IP: missing/invalid DPoP proof rejected
        let peer = "ws:198.51.100.20";
        let err =
            handle_ws_auth_login(&state, peer, &json!({ "token": token }), Some(expected_htu))
                .await
                .unwrap_err();
        assert_eq!(err.0, "UNAUTHENTICATED");

        let err = handle_ws_auth_login(
            &state,
            peer,
            &json!({ "token": token, "dpop": "not.a.valid.jwt" }),
            Some(expected_htu),
        )
        .await
        .unwrap_err();
        assert_eq!(err.0, "UNAUTHENTICATED");

        // Mismatched JWK thumbprint (valid DPoP signed by key B for token bound to key A) rejected
        let wrong_proof = sign_dpop_proof(&sk_b, &jwk_b, "WS", expected_htu, "jti-mismatch-0001");
        let err = handle_ws_auth_login(
            &state,
            peer,
            &json!({ "token": token, "dpop": wrong_proof }),
            Some(expected_htu),
        )
        .await
        .unwrap_err();
        assert_eq!(err.0, "UNAUTHENTICATED");

        // Accumulate 4 more failures (7 total, just under 8-failure lock threshold)
        for _ in 0..4 {
            let _ = handle_ws_auth_login(&state, peer, &json!({}), Some(expected_htu)).await;
        }
        assert!(!state.auth.is_ip_locked("198.51.100.20"));

        // Valid token + matching DPoP succeeds and clears failure counter
        let valid_proof = sign_dpop_proof(&sk_a, &jwk_a, "WS", expected_htu, "jti-valid-0001");
        let (scopes, pid) = handle_ws_auth_login(
            &state,
            peer,
            &json!({ "token": token, "dpop": valid_proof }),
            Some(expected_htu),
        )
        .await
        .unwrap();
        assert_eq!(pid, "user-1");
        assert_eq!(
            scopes,
            vec!["task:read".to_string(), "gate:read".to_string()]
        );

        // Confirm failure state was cleared: one subsequent failure does not trigger lockout
        let _ = handle_ws_auth_login(&state, peer, &json!({}), Some(expected_htu)).await;
        assert!(!state.auth.is_ip_locked("198.51.100.20"));
    }

    #[tokio::test]
    async fn run_session_with_mode_gates_auth_routes_bridge_forwards_subs_and_cleans_up() {
        let (_dir, state) = AppState::for_test().await;
        let expected_htu = "https://workstation.local/ws";
        let (sk, jwk) = test_ed25519_keypair(0x33);
        let issued = state
            .auth
            .create_token(
                "mobile-1",
                vec!["task:read".into()],
                Some(60_000),
                Some(jwk.clone()),
                "remote",
            )
            .await
            .unwrap();
        let token = issued["token"].as_str().unwrap().to_string();

        let (in_tx, in_rx) = mpsc::channel::<Value>(64);
        let (out_tx, mut out_rx) = mpsc::channel::<Value>(64);

        let st_session = state.clone();
        let session_task = tokio::spawn(async move {
            run_session_with_mode(
                st_session,
                FakeWireRead { rx: in_rx },
                FakeWireWrite { tx: out_tx },
                vec![],
                false,
                "pending-auth".into(),
                "ws:203.0.113.5".into(),
                true,
                Some(expected_htu.to_string()),
            )
            .await;
        });

        // Unauthenticated RPC rejected with login_required
        in_tx
            .send(json!({ "id": 1, "method": "bridge.ping", "params": {} }))
            .await
            .unwrap();
        let r1 = recv_timeout(&mut out_rx).await;
        assert_eq!(r1["id"], 1);
        assert_eq!(r1["error"]["code"], "UNAUTHENTICATED");
        assert_eq!(r1["error"]["reasonCode"], "login_required");

        // Upgrade via auth.login
        let proof1 = sign_dpop_proof(&sk, &jwk, "WS", expected_htu, "jti-session-0001");
        in_tx
            .send(json!({
                "id": 2,
                "method": "auth.login",
                "params": { "token": token, "dpop": proof1 }
            }))
            .await
            .unwrap();
        let r2 = recv_timeout(&mut out_rx).await;
        assert_eq!(r2["id"], 2);
        assert_eq!(r2["result"]["ok"], true);
        assert_eq!(r2["result"]["principalId"], "mobile-1");

        // Also verify auth.dpopLogin alias works
        let proof2 = sign_dpop_proof(&sk, &jwk, "WS", expected_htu, "jti-session-0002");
        in_tx
            .send(json!({
                "id": 3,
                "method": "auth.dpopLogin",
                "params": { "token": token, "dpop": proof2 }
            }))
            .await
            .unwrap();
        let r3 = recv_timeout(&mut out_rx).await;
        assert_eq!(r3["id"], 3);
        assert_eq!(r3["result"]["ok"], true);

        // bridge.ping now succeeds
        in_tx
            .send(json!({ "id": 4, "method": "bridge.ping", "params": {} }))
            .await
            .unwrap();
        let r4 = recv_timeout(&mut out_rx).await;
        assert_eq!(r4["id"], 4);
        assert_eq!(r4["result"]["ok"], true);
        assert_eq!(r4["result"]["connected"], true);

        // Subscribe to custom topic via live.subscribe and verify push forwarding adds _topic
        in_tx
            .send(json!({
                "id": 5,
                "method": "live.subscribe",
                "params": { "channel": "ch-custom", "topic": "custom-topic" }
            }))
            .await
            .unwrap();
        let r5 = recv_timeout(&mut out_rx).await;
        assert_eq!(r5["id"], 5);
        assert_eq!(r5["result"]["subscribed"], true);

        state
            .hub
            .publish_push("custom-topic", json!({ "hello": "world" }));
        let pushed = recv_timeout(&mut out_rx).await;
        assert_eq!(pushed["type"], "push");
        assert_eq!(pushed["channel"], "ch-custom");
        assert_eq!(pushed["data"]["hello"], "world");
        assert_eq!(pushed["data"]["_topic"], "custom-topic");

        // Subscribe to events via bridge.subscribe and verify live event forwarding + gate visibility filtering
        in_tx
            .send(json!({
                "id": 6,
                "method": "bridge.subscribe",
                "params": {
                    "subscriptionId": "ev-sub-1",
                    "channel": "ch-ev",
                    "method": "events.subscribe"
                }
            }))
            .await
            .unwrap();
        let r6 = recv_timeout(&mut out_rx).await;
        assert_eq!(r6["id"], 6);
        assert_eq!(r6["result"]["subscribed"], true);

        // Caller lacks gate:read, so gate_opened is suppressed while task_log is forwarded
        state.hub.publish_event(EventEnvelope {
            seq: 10,
            task_seq: 1,
            task_id: Some("t1".into()),
            run_id: None,
            kind: "gate_opened".into(),
            ts: now_ms(),
            schema_version: 1,
            payload: json!({ "secret": true }),
        });
        state.hub.publish_event(EventEnvelope {
            seq: 11,
            task_seq: 2,
            task_id: Some("t1".into()),
            run_id: None,
            kind: "task_log".into(),
            ts: now_ms(),
            schema_version: 1,
            payload: json!({ "line": "visible" }),
        });
        let ev_frame = recv_timeout(&mut out_rx).await;
        assert_eq!(ev_frame["type"], "push");
        assert_eq!(ev_frame["channel"], "ch-ev");
        assert_eq!(ev_frame["data"]["seq"], 11);
        assert_eq!(ev_frame["data"]["kind"], "task_log");
        assert_eq!(ev_frame["data"]["payload"]["line"], "visible");

        // Hub has the active client registered before shutdown
        assert_eq!(state.hub.client_count(), 1);

        // Closing input channel exits session cleanly and unregisters client from hub
        drop(in_tx);
        tokio::time::timeout(Duration::from_secs(3), session_task)
            .await
            .expect("session should exit on EOF")
            .unwrap();
        assert_eq!(state.hub.client_count(), 0);
    }

    #[tokio::test]
    async fn replay_events_catchup_paginates_500_boundary_dedups_and_errors_on_closed_channel() {
        let (dir, state) = AppState::for_test().await;
        let req: LaunchRequest = serde_json::from_value(json!({
            "goal": "replay catchup test task",
            "cwd": dir.path().to_string_lossy().to_string(),
        }))
        .unwrap();
        let (task, _) = state.store.create_task(&req, "autonomy").await.unwrap();

        // Seed 504 more events (task_created is seq 1 => total seqs 1..=505) to exercise multi-batch replay across the 500-event page boundary
        let seeded: Vec<_> = (2..=505i64)
            .map(|i| {
                let kind = if i == 504 { "gate_opened" } else { "task_log" };
                (Some(task.id.clone()), kind.to_string(), json!({ "i": i }))
            })
            .collect();
        state.store.seed_events_for_test(seeded).await.unwrap();

        let (out_tx, mut out_rx) = mpsc::channel::<Value>(600);
        let (_stop_tx, mut stop_rx) = watch::channel(false);
        // Start after seq 2 to verify dedup/skip of seqs <= last_seq, with include_gates = false
        let ev_state = EventSubState::new_buffering(2);
        BridgeSubscriptionCoordinator::replay_events_catchup(
            &state,
            None,
            &Some(task.id.clone()),
            &ev_state,
            "ev-ch",
            &out_tx,
            &mut stop_rx,
            false,
            true,
        )
        .await
        .unwrap();

        // Expected: seqs 3..=505 minus hidden gate_opened at seq 504 => 502 frames
        let mut received_seqs = Vec::new();
        while let Ok(frame) = out_rx.try_recv() {
            assert_eq!(frame["type"], "push");
            assert_eq!(frame["channel"], "ev-ch");
            received_seqs.push(frame["data"]["seq"].as_i64().unwrap());
        }
        assert_eq!(received_seqs.len(), 502);
        assert_eq!(received_seqs.first().copied(), Some(3));
        assert_eq!(received_seqs.last().copied(), Some(505));
        assert!(!received_seqs.contains(&504));
        assert_eq!(ev_state.lock().last_seq, 505);

        // Closed client channel returns INTERNAL error
        let (closed_tx, closed_rx) = mpsc::channel::<Value>(1);
        drop(closed_rx);
        let ev_state_closed = EventSubState::new_buffering(0);
        let err = BridgeSubscriptionCoordinator::replay_events_catchup(
            &state,
            None,
            &Some(task.id),
            &ev_state_closed,
            "ev-ch",
            &closed_tx,
            &mut stop_rx,
            true,
            true,
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "INTERNAL_ERROR");
        assert!(err.message.contains("client channel closed during replay"));
    }

    #[tokio::test]
    async fn drain_pending_and_activate_live_sorts_dedups_transitions_and_errors_on_close() {
        let ev_state = EventSubState::new_buffering(10);
        {
            let mut g = ev_state.lock();
            let buf = g.pending.as_mut().unwrap();
            buf.push((13, json!({ "seq": 13 })));
            buf.push((9, json!({ "seq": 9 })));
            buf.push((11, json!({ "seq": 11 })));
            buf.push((11, json!({ "seq": 11, "dup": true })));
            buf.push((12, json!({ "seq": 12 })));
        }

        let (out_tx, mut out_rx) = mpsc::channel::<Value>(16);
        let (_stop_tx, mut stop_rx) = watch::channel(false);
        assert!(
            BridgeSubscriptionCoordinator::drain_pending_and_activate_live(
                None,
                &ev_state,
                "live-ch",
                &out_tx,
                &mut stop_rx,
            )
            .await
            .unwrap()
        );

        let mut seqs = Vec::new();
        while let Ok(frame) = out_rx.try_recv() {
            assert_eq!(frame["type"], "push");
            assert_eq!(frame["channel"], "live-ch");
            seqs.push(frame["data"]["seq"].as_i64().unwrap());
        }
        assert_eq!(seqs, vec![11, 12, 13]);
        assert_eq!(ev_state.lock().last_seq, 13);
        assert!(ev_state.lock().pending.is_none());

        // Calling again when already live (pending == None) is a no-op
        assert!(
            BridgeSubscriptionCoordinator::drain_pending_and_activate_live(
                None,
                &ev_state,
                "live-ch",
                &out_tx,
                &mut stop_rx,
            )
            .await
            .unwrap()
        );

        // Closed channel during live handoff returns INTERNAL error
        let ev_state_closed = EventSubState::new_buffering(0);
        ev_state_closed
            .lock()
            .pending
            .as_mut()
            .unwrap()
            .push((1, json!({ "seq": 1 })));
        let (closed_tx, closed_rx) = mpsc::channel::<Value>(1);
        drop(closed_rx);
        let err = BridgeSubscriptionCoordinator::drain_pending_and_activate_live(
            None,
            &ev_state_closed,
            "live-ch",
            &closed_tx,
            &mut stop_rx,
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "INTERNAL_ERROR");
        assert!(
            err.message
                .contains("client channel closed during live handoff")
        );
    }

    #[tokio::test]
    async fn handle_bridge_local_covers_control_auth_snapshot_and_rollback() {
        let (_dir, state) = AppState::for_test().await;
        let subs: Arc<StdMutex<HashMap<String, SubSpec>>> = Arc::new(StdMutex::new(HashMap::new()));
        let (out_tx, mut out_rx) = mpsc::channel::<Value>(32);
        let (_stop_tx, mut stop_rx) = watch::channel(false);
        let local_auth = auth_with(&["local:all"], true);
        let remote_read_auth = auth_with(&["task:read", "local:read"], false);

        // bridge.ping, bridge.status, bridge.resync, unknown method
        let ping = BridgeSubscriptionCoordinator::handle_bridge_local(
            &state,
            &subs,
            &out_tx,
            &mut stop_rx,
            "bridge.ping",
            json!({}),
            &local_auth,
        )
        .await
        .unwrap();
        assert_eq!(ping["ok"], true);
        assert_eq!(ping["subscriptions"], 0);

        let status = BridgeSubscriptionCoordinator::handle_bridge_local(
            &state,
            &subs,
            &out_tx,
            &mut stop_rx,
            "bridge.status",
            json!({}),
            &local_auth,
        )
        .await
        .unwrap();
        assert_eq!(status["connected"], true);

        let resync = BridgeSubscriptionCoordinator::handle_bridge_local(
            &state,
            &subs,
            &out_tx,
            &mut stop_rx,
            "bridge.resync",
            json!({}),
            &local_auth,
        )
        .await
        .unwrap();
        assert_eq!(resync["resynced"], 0);

        let err = BridgeSubscriptionCoordinator::handle_bridge_local(
            &state,
            &subs,
            &out_tx,
            &mut stop_rx,
            "bridge.unknown",
            json!({}),
            &local_auth,
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "METHOD_NOT_FOUND");

        // Rejection of nested bridge.* and other *.subscribe methods
        let err = BridgeSubscriptionCoordinator::handle_bridge_local(
            &state,
            &subs,
            &out_tx,
            &mut stop_rx,
            "bridge.subscribe",
            json!({ "method": "bridge.ping" }),
            &local_auth,
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "INVALID_INPUT");

        let err = BridgeSubscriptionCoordinator::handle_bridge_local(
            &state,
            &subs,
            &out_tx,
            &mut stop_rx,
            "bridge.subscribe",
            json!({ "method": "overview.subscribe" }),
            &local_auth,
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "POLICY_DENIED");

        // Remote wildcard and custom topic denials (local_only)
        let err = BridgeSubscriptionCoordinator::handle_bridge_local(
            &state,
            &subs,
            &out_tx,
            &mut stop_rx,
            "bridge.subscribe",
            json!({ "method": "system.health", "params": { "topic": "*" } }),
            &remote_read_auth,
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "POLICY_DENIED");
        assert_eq!(err.reason_code.as_deref(), Some("local_only"));

        let err = BridgeSubscriptionCoordinator::handle_bridge_local(
            &state,
            &subs,
            &out_tx,
            &mut stop_rx,
            "bridge.subscribe",
            json!({ "method": "system.health", "params": { "topic": "custom" } }),
            &remote_read_auth,
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "POLICY_DENIED");
        assert_eq!(err.reason_code.as_deref(), Some("local_only"));

        // snapshotMethod: bridge.* rejected
        let err = BridgeSubscriptionCoordinator::handle_bridge_local(
            &state,
            &subs,
            &out_tx,
            &mut stop_rx,
            "bridge.subscribe",
            json!({ "method": "events.subscribe", "snapshotMethod": "bridge.ping" }),
            &local_auth,
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "INVALID_INPUT");

        // snapshotMethod: fail-closed when caller lacks scope for snapshotMethod
        let minimal_auth = auth_with(&["task:read"], false);
        let err = BridgeSubscriptionCoordinator::handle_bridge_local(
            &state,
            &subs,
            &out_tx,
            &mut stop_rx,
            "bridge.subscribe",
            json!({
                "subscriptionId": "sub-fail-closed",
                "channel": "ch-fc",
                "method": "events.subscribe",
                "snapshotMethod": "gate.list"
            }),
            &minimal_auth,
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "POLICY_DENIED");
        assert!(!subs.lock().contains_key("sub-fail-closed"));
        assert!(out_rx.try_recv().is_err());

        // Authorized snapshotMethod + events.subscribe pushes snapshot and registers subscription
        let sub_res = BridgeSubscriptionCoordinator::handle_bridge_local(
            &state,
            &subs,
            &out_tx,
            &mut stop_rx,
            "bridge.subscribe",
            json!({
                "subscriptionId": "sub-1",
                "channel": "ch-1",
                "method": "events.subscribe",
                "snapshotMethod": "system.health"
            }),
            &local_auth,
        )
        .await
        .unwrap();
        assert_eq!(sub_res["subscribed"], true);
        assert!(subs.lock().contains_key("sub-1"));
        let snap_frame = out_rx.try_recv().expect("expected snapshot notification");
        assert_eq!(snap_frame["type"], "push");
        assert_eq!(snap_frame["channel"], "ch-1");
        assert_eq!(snap_frame["data"]["kind"], "snapshot");

        // Unsubscribe by subscriptionId
        let unsub1 = BridgeSubscriptionCoordinator::handle_bridge_local(
            &state,
            &subs,
            &out_tx,
            &mut stop_rx,
            "bridge.unsubscribe",
            json!({ "subscriptionId": "sub-1" }),
            &local_auth,
        )
        .await
        .unwrap();
        assert_eq!(unsub1["unsubscribed"], true);
        assert!(!subs.lock().contains_key("sub-1"));

        // Subscribe again and unsubscribe by channel name
        BridgeSubscriptionCoordinator::handle_bridge_local(
            &state,
            &subs,
            &out_tx,
            &mut stop_rx,
            "bridge.subscribe",
            json!({
                "subscriptionId": "sub-2",
                "channel": "ch-by-name",
                "method": "events.subscribe"
            }),
            &local_auth,
        )
        .await
        .unwrap();
        let unsub2 = BridgeSubscriptionCoordinator::handle_bridge_local(
            &state,
            &subs,
            &out_tx,
            &mut stop_rx,
            "bridge.unsubscribe",
            json!({ "channel": "ch-by-name" }),
            &local_auth,
        )
        .await
        .unwrap();
        assert_eq!(unsub2["unsubscribed"], true);
        assert!(subs.lock().is_empty());

        // Unsubscribe missing returns unsubscribed: false
        let unsub_miss = BridgeSubscriptionCoordinator::handle_bridge_local(
            &state,
            &subs,
            &out_tx,
            &mut stop_rx,
            "bridge.unsubscribe",
            json!({ "subscriptionId": "does-not-exist" }),
            &local_auth,
        )
        .await
        .unwrap();
        assert_eq!(unsub_miss["unsubscribed"], false);

        // Failed replay on closed channel leaves no dangling subscription in subs
        state
            .store
            .seed_events_for_test(vec![(None, "task_log".to_string(), json!({}))])
            .await
            .unwrap();
        let (closed_tx, closed_rx) = mpsc::channel::<Value>(1);
        drop(closed_rx);
        let err = BridgeSubscriptionCoordinator::handle_bridge_local(
            &state,
            &subs,
            &closed_tx,
            &mut stop_rx,
            "bridge.subscribe",
            json!({
                "subscriptionId": "sub-rollback",
                "channel": "ch-rb",
                "method": "events.subscribe"
            }),
            &local_auth,
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "INTERNAL_ERROR");
        assert!(!subs.lock().contains_key("sub-rollback"));
    }

    #[tokio::test]
    async fn handle_generic_subscribe_handles_scopes_overview_snapshot_and_rollback() {
        let (_dir, state) = AppState::for_test().await;
        let subs: Arc<StdMutex<HashMap<String, SubSpec>>> = Arc::new(StdMutex::new(HashMap::new()));
        let (out_tx, mut out_rx) = mpsc::channel::<Value>(32);
        let (_stop_tx, mut stop_rx) = watch::channel(false);

        // Missing task:read rejected
        let no_scope_auth = auth_with(&[], false);
        let err = BridgeSubscriptionCoordinator::handle_generic_subscribe(
            &state,
            &subs,
            &json!(1),
            "overview.subscribe",
            json!({}),
            &out_tx,
            &mut stop_rx,
            &no_scope_auth,
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "POLICY_DENIED");
        assert_eq!(err.reason_code.as_deref(), Some("scope_missing"));

        // overview.subscribe registers topic sub and pushes initial overview snapshot
        let read_auth = auth_with(&["task:read"], false);
        let ov_res = BridgeSubscriptionCoordinator::handle_generic_subscribe(
            &state,
            &subs,
            &json!(2),
            "overview.subscribe",
            json!({ "channel": "ov-ch" }),
            &out_tx,
            &mut stop_rx,
            &read_auth,
        )
        .await
        .unwrap();
        assert_eq!(ov_res["subscribed"], true);
        assert_eq!(ov_res["channel"], "ov-ch");
        let ov_sub_id = ov_res["subscriptionId"].as_str().unwrap().to_string();
        assert!(subs.lock().contains_key(&ov_sub_id));

        let ov_frame = out_rx
            .try_recv()
            .expect("expected initial overview snapshot push");
        assert_eq!(ov_frame["type"], "push");
        assert_eq!(ov_frame["channel"], "ov-ch");
        assert!(ov_frame["data"].is_object());

        // Generic events subscribe activates live mode (pending == None)
        let ev_res = BridgeSubscriptionCoordinator::handle_generic_subscribe(
            &state,
            &subs,
            &json!(3),
            "tasks.subscribe",
            json!({ "subscriptionId": "ev-generic-1" }),
            &out_tx,
            &mut stop_rx,
            &read_auth,
        )
        .await
        .unwrap();
        assert_eq!(ev_res["subscribed"], true);
        assert_eq!(ev_res["subscriptionId"], "ev-generic-1");
        {
            let map = subs.lock();
            let spec = map.get("ev-generic-1").unwrap();
            assert_eq!(spec.channel, "events");
            assert!(spec.ev_state.lock().pending.is_none());
        }

        // Failed replay on closed channel leaves no dangling subscription
        state
            .store
            .seed_events_for_test(vec![(None, "task_log".to_string(), json!({}))])
            .await
            .unwrap();
        let (closed_tx, closed_rx) = mpsc::channel::<Value>(1);
        drop(closed_rx);
        let err = BridgeSubscriptionCoordinator::handle_generic_subscribe(
            &state,
            &subs,
            &json!(4),
            "tasks.subscribe",
            json!({ "subscriptionId": "ev-generic-rb" }),
            &closed_tx,
            &mut stop_rx,
            &read_auth,
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "INTERNAL_ERROR");
        assert!(!subs.lock().contains_key("ev-generic-rb"));
    }
}
