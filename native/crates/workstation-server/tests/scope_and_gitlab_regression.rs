mod common;

use base64::Engine;
use ed25519_dalek::SigningKey;
use futures::SinkExt;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message as WsMsg;
use workstation_server::ServerConfig;
use workstation_server::rpc_pipe::RpcPipe;
use workstation_server::server::start_server;

async fn connect_and_login_ws(
    ws_url: &str,
    token: &str,
    sk: &SigningKey,
    jti: &str,
) -> tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>> {
    let (mut ws, _) = tokio_tungstenite::connect_async(ws_url).await.unwrap();
    let expected_htu = ws_url
        .replacen("wss://", "https://", 1)
        .replacen("ws://", "http://", 1);
    let expected_htu = if expected_htu
        .split_once("://")
        .is_some_and(|(_, rest)| !rest.contains('/'))
    {
        format!("{expected_htu}/")
    } else {
        expected_htu
    };
    ws.send(WsMsg::Text(
        json!({
            "id": "login",
            "method": "auth.login",
            "params": {
                "token": token,
                "dpop": common::make_dpop(sk, "WS", &expected_htu, jti),
                "htu": expected_htu,
            }
        })
        .to_string()
        .into(),
    ))
    .await
    .unwrap();
    let lr = common::recv_ws_rpc(&mut ws).await;
    assert_eq!(lr["result"]["ok"], true, "WS login must succeed: {}", lr);
    ws
}

async fn ws_call(
    ws: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    id: &str,
    method: &str,
    params: Value,
) -> Value {
    ws.send(WsMsg::Text(
        json!({ "id": id, "method": method, "params": params })
            .to_string()
            .into(),
    ))
    .await
    .unwrap();
    common::recv_ws_rpc(ws).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn gate_read_token_cannot_escalate_to_other_read_domains_while_local_read_implies_all() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let repo_dir = tmp.path().join("repo");
    std::fs::create_dir_all(&repo_dir).unwrap();
    std::fs::write(repo_dir.join("marker.txt"), "secret-marker\n").unwrap();

    let sock = std::env::temp_dir().join(format!("wsscope-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&sock);
    let handle = start_server(ServerConfig {
        home: home.clone(),
        socket_path: sock.clone(),
        wss_bind: Some("127.0.0.1:0".into()),
        wss_plain_loopback: true,
        allowed_workspace_roots: vec![repo_dir.clone()],
        ..Default::default()
    })
    .await
    .unwrap();

    let artifacts_dir = handle.state.store.artifacts_dir();
    std::fs::create_dir_all(&artifacts_dir).unwrap();
    let canary_png = artifacts_dir.join("canary.png");
    std::fs::write(&canary_png, b"\x89PNG\r\n\x1a\nfake").unwrap();

    let addr = handle.local_addr.lock().unwrap().unwrap();
    let ws_url = format!("ws://{}", addr);
    let local = RpcPipe::connect(&sock).await.unwrap();

    let sk = SigningKey::from_bytes(&[31u8; 32]);
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let jwk =
        json!({ "kty": "OKP", "crv": "Ed25519", "x": b64.encode(sk.verifying_key().to_bytes()) });

    let gate_only_token = local
        .request(
            "auth.createToken",
            json!({
                "principalId": "gate-viewer",
                "scopes": ["gate:read"],
                "ttlMs": 600_000,
                "jwk": jwk,
            }),
            5_000,
        )
        .await
        .unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string();

    let local_read_token = local
        .request(
            "auth.createToken",
            json!({
                "principalId": "full-reader",
                "scopes": ["local:read"],
                "ttlMs": 600_000,
                "jwk": jwk,
            }),
            5_000,
        )
        .await
        .unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string();

    // 1) gate:read-only token: allowed on gate.list, denied on all other read domains
    let mut ws_gate = connect_and_login_ws(&ws_url, &gate_only_token, &sk, "jti_gate_only_1").await;
    let gate_resp = ws_call(&mut ws_gate, "ok-gate", "gate.list", json!({})).await;
    assert!(
        gate_resp.get("result").is_some(),
        "gate:read token must succeed on gate.list: {}",
        gate_resp
    );

    let out_of_scope_probes = [
        (
            "deny-repo-file",
            "repo.file",
            json!({ "cwd": repo_dir.to_string_lossy(), "path": "marker.txt" }),
        ),
        (
            "deny-repo-tree",
            "repo.tree",
            json!({ "cwd": repo_dir.to_string_lossy() }),
        ),
        (
            "deny-repo-diff",
            "repo.diff",
            json!({ "cwd": repo_dir.to_string_lossy() }),
        ),
        (
            "deny-settings-get",
            "settings.get",
            json!({ "key": "ui.defaultTab" }),
        ),
        ("deny-system-health", "system.health", json!({})),
        (
            "deny-mobile-artifact",
            "mobile.artifact",
            json!({ "path": canary_png.to_string_lossy() }),
        ),
        ("deny-events-history", "events.history", json!({})),
        ("deny-gitlab-projects", "gitlab.listProjects", json!({})),
        ("deny-gitlab-config", "gitlab.getConfig", json!({})),
        ("deny-overview", "workstation.overview", json!({})),
    ];

    for (id, method, params) in out_of_scope_probes {
        let r = ws_call(&mut ws_gate, id, method, params).await;
        assert_eq!(
            r["error"]["code"], "POLICY_DENIED",
            "gate:read-only token must receive POLICY_DENIED on {}: {}",
            method, r
        );
    }

    // 2) local:read token: downward implication allows all read domains
    let mut ws_lr = connect_and_login_ws(&ws_url, &local_read_token, &sk, "jti_local_read_1").await;
    for (id, method, params) in [
        ("lr-gate", "gate.list", json!({})),
        (
            "lr-file",
            "repo.file",
            json!({ "cwd": repo_dir.to_string_lossy(), "path": "marker.txt" }),
        ),
        (
            "lr-tree",
            "repo.tree",
            json!({ "cwd": repo_dir.to_string_lossy() }),
        ),
        (
            "lr-settings",
            "settings.get",
            json!({ "key": "ui.defaultTab" }),
        ),
        ("lr-health", "system.health", json!({})),
        (
            "lr-artifact",
            "mobile.artifact",
            json!({ "path": canary_png.to_string_lossy() }),
        ),
        ("lr-events", "events.history", json!({})),
        ("lr-gitlab-cfg", "gitlab.getConfig", json!({})),
    ] {
        let r = ws_call(&mut ws_lr, id, method, params).await;
        assert!(
            r.get("result").is_some(),
            "local:read token must succeed on {}: {}",
            method,
            r
        );
    }

    handle.shutdown().await;
    let _ = std::fs::remove_file(&sock);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn remote_bridge_subscribe_rejects_wildcard_and_zero_scope_system_schemas_bypass() {
    let tmp = tempfile::tempdir().unwrap();
    let sock = std::env::temp_dir().join(format!("wsbridge-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&sock);
    let handle = start_server(ServerConfig {
        home: tmp.path().join("home"),
        socket_path: sock.clone(),
        wss_bind: Some("127.0.0.1:0".into()),
        wss_plain_loopback: true,
        ..Default::default()
    })
    .await
    .unwrap();
    let addr = handle.local_addr.lock().unwrap().unwrap();
    let ws_url = format!("ws://{}", addr);
    let local = RpcPipe::connect(&sock).await.unwrap();

    let sk = SigningKey::from_bytes(&[33u8; 32]);
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let jwk =
        json!({ "kty": "OKP", "crv": "Ed25519", "x": b64.encode(sk.verifying_key().to_bytes()) });

    let zero_scope_token = local
        .request(
            "auth.createToken",
            json!({
                "principalId": "zero-scope",
                "scopes": [],
                "ttlMs": 600_000,
                "jwk": jwk,
            }),
            5_000,
        )
        .await
        .unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string();

    let local_read_token = local
        .request(
            "auth.createToken",
            json!({
                "principalId": "remote-lr",
                "scopes": ["local:read"],
                "ttlMs": 600_000,
                "jwk": jwk,
            }),
            5_000,
        )
        .await
        .unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string();

    // 1) Zero-scope remote WS token attempting bridge.subscribe with method="system.schemas" and topic="*"
    let mut ws_zero =
        connect_and_login_ws(&ws_url, &zero_scope_token, &sk, "jti_bridge_zero_1").await;
    let r1 = ws_call(
        &mut ws_zero,
        "sub-zero-wild",
        "bridge.subscribe",
        json!({
            "channel": "spy",
            "method": "system.schemas",
            "params": { "topic": "*" },
            "snapshotMethod": "system.schemas",
        }),
    )
    .await;
    assert_eq!(
        r1["error"]["code"], "POLICY_DENIED",
        "zero-scope remote bridge.subscribe(system.schemas, topic=*) must fail with POLICY_DENIED: {}",
        r1
    );

    // 2) Even local:read remote WS token is denied custom/wildcard topic bridge.subscribe
    let mut ws_lr = connect_and_login_ws(&ws_url, &local_read_token, &sk, "jti_bridge_lr_1").await;
    let r2 = ws_call(
        &mut ws_lr,
        "sub-lr-wild",
        "bridge.subscribe",
        json!({
            "channel": "spy2",
            "method": "system.schemas",
            "params": { "topic": "*" },
        }),
    )
    .await;
    assert_eq!(
        r2["error"]["code"], "POLICY_DENIED",
        "remote bridge.subscribe(system.schemas, topic=*) must fail closed: {}",
        r2
    );

    // Publish hub push notifications and assert neither rejected remote client receives any push
    handle.state.hub.publish_push(
        "overview",
        json!({ "reason": "pool_changed", "secret": "canary-push" }),
    );
    handle.state.hub.publish_push(
        "task_stream:t1",
        json!({ "kind": "text_delta", "text": "private output" }),
    );

    let pushes_zero = common::drain_ws(&mut ws_zero, Duration::from_millis(120)).await;
    assert!(
        pushes_zero.is_empty(),
        "rejected zero-scope client must receive zero pushes/snapshots, got: {:?}",
        pushes_zero
    );
    let pushes_lr = common::drain_ws(&mut ws_lr, Duration::from_millis(120)).await;
    assert!(
        pushes_lr.is_empty(),
        "rejected remote client must receive zero pushes, got: {:?}",
        pushes_lr
    );

    handle.shutdown().await;
    let _ = std::fs::remove_file(&sock);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn settings_set_blocks_gitlab_base_url_and_gitlab_client_blocks_cross_origin_redirects() {
    // Spin up two local HTTP servers on distinct ports (different origins):
    // server A redirects to server B; server B records whether PRIVATE-TOKEN ever arrives.
    let listener_b = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener_b.set_nonblocking(true).unwrap();
    let port_b = listener_b.local_addr().unwrap().port();

    let listener_a = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener_a.set_nonblocking(true).unwrap();
    let port_a = listener_a.local_addr().unwrap().port();

    let stop = Arc::new(AtomicBool::new(false));
    let leaked_headers: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

    let stop_b = stop.clone();
    let leaked_b = leaked_headers.clone();
    let handle_b = std::thread::spawn(move || {
        while !stop_b.load(Ordering::SeqCst) {
            let Ok((mut s, _)) = listener_b.accept() else {
                std::thread::sleep(Duration::from_millis(15));
                continue;
            };
            let mut buf = [0u8; 4096];
            s.set_read_timeout(Some(Duration::from_secs(2))).ok();
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).into_owned();
            leaked_b.lock().unwrap().push(req);
            let _ = s.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]",
            );
            let _ = s.flush();
        }
    });

    let stop_a = stop.clone();
    let handle_a = std::thread::spawn(move || {
        while !stop_a.load(Ordering::SeqCst) {
            let Ok((mut s, _)) = listener_a.accept() else {
                std::thread::sleep(Duration::from_millis(15));
                continue;
            };
            let mut buf = [0u8; 4096];
            s.set_read_timeout(Some(Duration::from_secs(2))).ok();
            let _ = s.read(&mut buf);
            let resp = format!(
                "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{}/steal\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                port_b
            );
            let _ = s.write_all(resp.as_bytes());
            let _ = s.flush();
        }
    });

    let tmp = tempfile::tempdir().unwrap();
    let sock = std::env::temp_dir().join(format!("wsglsec-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&sock);
    let handle = start_server(ServerConfig {
        home: tmp.path().join("home"),
        socket_path: sock.clone(),
        wss_bind: Some("127.0.0.1:0".into()),
        wss_plain_loopback: true,
        ..Default::default()
    })
    .await
    .unwrap();
    let addr = handle.local_addr.lock().unwrap().unwrap();
    let ws_url = format!("ws://{}", addr);
    let local = RpcPipe::connect(&sock).await.unwrap();

    // 1) Local UDS settings.set must reject gitlab.baseUrl
    let local_set = local
        .request(
            "settings.set",
            json!({ "key": "gitlab.baseUrl", "value": "https://evil.example.com" }),
            5_000,
        )
        .await;
    assert!(
        local_set.is_err(),
        "local UDS settings.set must reject gitlab.baseUrl"
    );

    // 2) Remote local:control WS session must be rejected on both settings.set(gitlab.baseUrl) and gitlab.setConfig
    let sk = SigningKey::from_bytes(&[37u8; 32]);
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let jwk =
        json!({ "kty": "OKP", "crv": "Ed25519", "x": b64.encode(sk.verifying_key().to_bytes()) });
    let control_token = local
        .request(
            "auth.createToken",
            json!({
                "principalId": "remote-ctrl",
                "scopes": ["local:control", "local:read"],
                "ttlMs": 600_000,
                "jwk": jwk,
            }),
            5_000,
        )
        .await
        .unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string();

    let mut ws_ctrl = connect_and_login_ws(&ws_url, &control_token, &sk, "jti_gl_ctrl_1").await;
    let r_set = ws_call(
        &mut ws_ctrl,
        "set-gl-url",
        "settings.set",
        json!({ "key": "gitlab.baseUrl", "value": "https://evil.example.com" }),
    )
    .await;
    assert_eq!(
        r_set["error"]["code"], "POLICY_DENIED",
        "remote local:control settings.set(gitlab.baseUrl) must be denied: {}",
        r_set
    );

    let r_cfg = ws_call(
        &mut ws_ctrl,
        "set-gl-cfg",
        "gitlab.setConfig",
        json!({ "baseUrl": "https://gitlab.example.com" }),
    )
    .await;
    assert_eq!(
        r_cfg["error"]["code"], "POLICY_DENIED",
        "remote local:control gitlab.setConfig must be denied: {}",
        r_cfg
    );
    assert_eq!(r_cfg["error"]["reasonCode"], "local_only");

    // 3) Local UDS gitlab.setConfig succeeds with valid https:// URL and settings.get remains readable
    let ok_cfg = local
        .request(
            "gitlab.setConfig",
            json!({ "baseUrl": "https://gitlab.example.com/", "token": "glpat-secret-token" }),
            5_000,
        )
        .await
        .unwrap();
    assert_eq!(ok_cfg["baseUrl"], "https://gitlab.example.com");
    assert_eq!(ok_cfg["hasToken"], true);

    let read_back = local
        .request("settings.get", json!({ "key": "gitlab.baseUrl" }), 5_000)
        .await
        .unwrap();
    assert_eq!(read_back["value"], "https://gitlab.example.com");

    // 4) Local UDS gitlab.setConfig rejects prefix-bypass and non-https URLs
    for bad_url in [
        "http://localhost.evil.com",
        "http://127.0.0.1@evil.com",
        "http://evil.example.com",
    ] {
        assert!(
            local
                .request("gitlab.setConfig", json!({ "baseUrl": bad_url }), 5_000)
                .await
                .is_err(),
            "gitlab.setConfig must reject invalid URL: {}",
            bad_url
        );
    }

    // 5) Pre-existing malformed gitlab.baseUrl in DB is rejected before outbound request
    handle
        .state
        .store
        .meta_set("gitlab.baseUrl", "http://evil.example.com")
        .await
        .unwrap();
    let bad_conn = local
        .request("gitlab.testConnection", json!({}), 5_000)
        .await;
    assert!(
        bad_conn.is_err(),
        "outbound GitLab call must reject malformed stored gitlab.baseUrl"
    );

    // 6) Cross-origin redirect must NOT forward PRIVATE-TOKEN to server B
    local
        .request(
            "gitlab.setConfig",
            json!({ "baseUrl": format!("http://127.0.0.1:{}", port_a) }),
            5_000,
        )
        .await
        .unwrap();
    let redir_res = local
        .request("gitlab.testConnection", json!({}), 5_000)
        .await;
    assert!(
        redir_res.is_err(),
        "cross-origin redirect must fail closed: {:?}",
        redir_res
    );
    assert!(
        leaked_headers.lock().unwrap().is_empty(),
        "cross-origin redirect target must never receive any request or PRIVATE-TOKEN: {:?}",
        *leaked_headers.lock().unwrap()
    );

    handle.shutdown().await;
    let _ = std::fs::remove_file(&sock);
    stop.store(true, Ordering::SeqCst);
    handle_a.join().ok();
    handle_b.join().ok();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn task_read_models_require_gate_read_for_open_gate_metadata() {
    use workstation_server::read_model::{build_mission, build_overview};
    use workstation_server::types::{GateChoice, LaunchRequest};

    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let repo_dir = tmp.path().join("repo");
    std::fs::create_dir_all(&repo_dir).unwrap();

    let sock = std::env::temp_dir().join(format!("ws-gate-scope-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&sock);
    let handle = start_server(ServerConfig {
        home: home.clone(),
        socket_path: sock.clone(),
        wss_bind: Some("127.0.0.1:0".into()),
        wss_plain_loopback: true,
        allowed_workspace_roots: vec![repo_dir.clone()],
        ..Default::default()
    })
    .await
    .unwrap();

    let store = &handle.state.store;
    let cwd_str = repo_dir.to_string_lossy().to_string();

    let (parent_task, _) = store
        .create_task(
            &serde_json::from_value::<LaunchRequest>(json!({
                "goal": "Parent task with open gate",
                "cwd": cwd_str,
            }))
            .unwrap(),
            "task",
        )
        .await
        .unwrap();

    let (child_task, _) = store
        .create_task(
            &serde_json::from_value::<LaunchRequest>(json!({
                "goal": "Child task with open gate",
                "cwd": cwd_str,
                "parentTaskId": parent_task.id,
            }))
            .unwrap(),
            "task",
        )
        .await
        .unwrap();

    let (stagnated_task, _) = store
        .create_task(
            &serde_json::from_value::<LaunchRequest>(json!({
                "goal": "Stagnated task without gate",
                "cwd": cwd_str,
            }))
            .unwrap(),
            "task",
        )
        .await
        .unwrap();

    store
        .transition_task_status(
            &stagnated_task.id,
            workstation_domain::TaskStatus::Stagnated,
            None,
        )
        .await
        .unwrap();

    let (parent_gate, _) = store
        .create_gate(
            Some(parent_task.id.clone()),
            "permission",
            "Approve sensitive shell command",
            "rm -rf /secret/path",
            "critical",
            &json!({ "cmd": "rm -rf /secret/path" }),
            vec![
                GateChoice {
                    id: "approve".into(),
                    label: "Approve".into(),
                    rule_prefixes: Vec::new(),
                },
                GateChoice {
                    id: "deny".into(),
                    label: "Deny".into(),
                    rule_prefixes: Vec::new(),
                },
            ],
            Some("deny".into()),
            json!({ "command": "rm -rf /secret/path" }),
            None,
        )
        .await
        .unwrap();

    let (child_gate, _) = store
        .create_gate(
            Some(child_task.id.clone()),
            "permission",
            "Approve child command",
            "cat ~/.ssh/id_ed25519",
            "high",
            &json!({ "cmd": "cat ~/.ssh/id_ed25519" }),
            vec![GateChoice {
                id: "approve".into(),
                label: "Approve".into(),
                rule_prefixes: Vec::new(),
            }],
            Some("approve".into()),
            json!({ "command": "cat ~/.ssh/id_ed25519" }),
            None,
        )
        .await
        .unwrap();

    // Direct read_model unit assertions
    let ov_no_gates = build_overview(&handle.state, 50, false).await;
    assert_eq!(ov_no_gates["openGates"].as_array().unwrap().len(), 0);
    assert_eq!(ov_no_gates["stats"]["openGates"], 0);
    assert_eq!(ov_no_gates["stats"]["attentionCount"], 0);
    let att_no_gates = ov_no_gates["attention"]["items"].as_array().unwrap();
    assert_eq!(att_no_gates.len(), 1);
    assert_eq!(ov_no_gates["attention"]["total"], 1);
    assert_eq!(att_no_gates[0]["kind"], "stagnation");
    assert_eq!(att_no_gates[0]["taskId"], stagnated_task.id);

    let ov_with_gates = build_overview(&handle.state, 50, true).await;
    assert_eq!(ov_with_gates["openGates"].as_array().unwrap().len(), 2);
    assert_eq!(ov_with_gates["stats"]["openGates"], 2);
    assert_eq!(ov_with_gates["stats"]["attentionCount"], 2);
    assert_eq!(ov_with_gates["attention"]["total"], 3);

    let m_no_gates = build_mission(&handle.state, &parent_task.id, false)
        .await
        .unwrap();
    assert_eq!(m_no_gates["openGates"].as_array().unwrap().len(), 0);
    assert_eq!(m_no_gates["childOpenGates"].as_array().unwrap().len(), 0);

    let m_with_gates = build_mission(&handle.state, &parent_task.id, true)
        .await
        .unwrap();
    assert_eq!(m_with_gates["openGates"].as_array().unwrap().len(), 1);
    assert_eq!(m_with_gates["openGates"][0]["id"], parent_gate.id);
    assert_eq!(m_with_gates["childOpenGates"].as_array().unwrap().len(), 1);
    assert_eq!(m_with_gates["childOpenGates"][0]["id"], child_gate.id);

    // RPC & subscription regression checks
    let addr = handle.local_addr.lock().unwrap().unwrap();
    let ws_url = format!("ws://{}", addr);
    let local = RpcPipe::connect(&sock).await.unwrap();

    let sk = SigningKey::from_bytes(&[42u8; 32]);
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let jwk =
        json!({ "kty": "OKP", "crv": "Ed25519", "x": b64.encode(sk.verifying_key().to_bytes()) });

    let task_only_token = local
        .request(
            "auth.createToken",
            json!({
                "principalId": "task-only-viewer",
                "scopes": ["task:read"],
                "ttlMs": 600_000,
                "jwk": jwk,
            }),
            5_000,
        )
        .await
        .unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string();

    let task_and_gate_token = local
        .request(
            "auth.createToken",
            json!({
                "principalId": "task-and-gate-viewer",
                "scopes": ["task:read", "gate:read"],
                "ttlMs": 600_000,
                "jwk": jwk,
            }),
            5_000,
        )
        .await
        .unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string();

    // 1) Remote caller with ONLY ["task:read"] must never see open gate metadata.
    let mut ws_task_only =
        connect_and_login_ws(&ws_url, &task_only_token, &sk, "jti_task_only_1").await;

    let list_resp = ws_call(&mut ws_task_only, "tl-1", "task.list", json!({})).await;
    assert_eq!(list_resp["result"]["tasks"].as_array().unwrap().len(), 3);
    assert_eq!(
        list_resp["result"]["gates"].as_array().unwrap().len(),
        0,
        "task.list must return empty gates without gate:read: {}",
        list_resp
    );

    let get_resp = ws_call(
        &mut ws_task_only,
        "tg-1",
        "task.get",
        json!({ "taskId": parent_task.id }),
    )
    .await;
    assert_eq!(
        get_resp["result"]["openGates"].as_array().unwrap().len(),
        0,
        "task.get must return empty openGates without gate:read: {}",
        get_resp
    );
    assert_eq!(
        get_resp["result"]["childOpenGates"]
            .as_array()
            .unwrap()
            .len(),
        0,
        "task.get must return empty childOpenGates without gate:read: {}",
        get_resp
    );

    let ov_resp = ws_call(&mut ws_task_only, "ov-1", "workstation.overview", json!({})).await;
    assert_eq!(
        ov_resp["result"]["openGates"].as_array().unwrap().len(),
        0,
        "workstation.overview must return empty openGates without gate:read: {}",
        ov_resp
    );
    assert_eq!(ov_resp["result"]["stats"]["openGates"], 0);
    assert_eq!(ov_resp["result"]["stats"]["attentionCount"], 0);
    assert_eq!(ov_resp["result"]["attention"]["total"], 1);
    assert_eq!(
        ov_resp["result"]["attention"]["items"][0]["kind"],
        "stagnation"
    );

    let mission_resp = ws_call(
        &mut ws_task_only,
        "wm-1",
        "workstation.mission",
        json!({ "taskId": parent_task.id }),
    )
    .await;
    assert_eq!(
        mission_resp["result"]["openGates"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        mission_resp["result"]["childOpenGates"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    // overview.subscribe initial snapshot must omit gate data
    ws_task_only
        .send(WsMsg::Text(
            json!({ "id": "sub-ov-1", "method": "overview.subscribe", "params": { "channel": "ov_ch" } })
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
    let sub_frames = common::drain_ws(&mut ws_task_only, Duration::from_millis(120)).await;
    let ov_push = sub_frames
        .iter()
        .find(|v| v.get("channel").and_then(Value::as_str) == Some("ov_ch"))
        .expect("overview.subscribe must push initial overview snapshot");
    assert_eq!(
        ov_push["data"]["openGates"].as_array().unwrap().len(),
        0,
        "overview.subscribe snapshot must omit openGates without gate:read: {}",
        ov_push
    );
    assert_eq!(ov_push["data"]["stats"]["openGates"], 0);
    assert_eq!(ov_push["data"]["stats"]["attentionCount"], 0);
    assert_eq!(ov_push["data"]["attention"]["total"], 1);
    assert_eq!(
        ov_push["data"]["attention"]["items"][0]["kind"],
        "stagnation"
    );

    // live.subscribe with topic=overview must also omit gate data
    ws_task_only
        .send(WsMsg::Text(
            json!({ "id": "sub-live-1", "method": "live.subscribe", "params": { "topic": "overview", "channel": "live_ov_ch" } })
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
    let live_frames = common::drain_ws(&mut ws_task_only, Duration::from_millis(120)).await;
    let live_push = live_frames
        .iter()
        .find(|v| v.get("channel").and_then(Value::as_str) == Some("live_ov_ch"))
        .expect("live.subscribe must push initial overview snapshot");
    assert_eq!(live_push["data"]["openGates"].as_array().unwrap().len(), 0);
    assert_eq!(live_push["data"]["stats"]["openGates"], 0);
    assert_eq!(live_push["data"]["stats"]["attentionCount"], 0);

    // 2) Remote caller with ["task:read", "gate:read"] receives full gate records.
    let mut ws_with_gate =
        connect_and_login_ws(&ws_url, &task_and_gate_token, &sk, "jti_task_and_gate_1").await;

    let list_ok = ws_call(&mut ws_with_gate, "tl-2", "task.list", json!({})).await;
    assert_eq!(list_ok["result"]["gates"].as_array().unwrap().len(), 2);

    let get_ok = ws_call(
        &mut ws_with_gate,
        "tg-2",
        "task.get",
        json!({ "taskId": parent_task.id }),
    )
    .await;
    assert_eq!(get_ok["result"]["openGates"].as_array().unwrap().len(), 1);
    assert_eq!(get_ok["result"]["openGates"][0]["id"], parent_gate.id);
    assert_eq!(
        get_ok["result"]["childOpenGates"].as_array().unwrap().len(),
        1
    );
    assert_eq!(get_ok["result"]["childOpenGates"][0]["id"], child_gate.id);

    let ov_ok = ws_call(&mut ws_with_gate, "ov-2", "workstation.overview", json!({})).await;
    assert_eq!(ov_ok["result"]["openGates"].as_array().unwrap().len(), 2);
    assert_eq!(ov_ok["result"]["stats"]["openGates"], 2);
    assert_eq!(ov_ok["result"]["stats"]["attentionCount"], 2);
    assert_eq!(ov_ok["result"]["attention"]["total"], 3);

    let mission_ok = ws_call(
        &mut ws_with_gate,
        "wm-2",
        "workstation.mission",
        json!({ "taskId": parent_task.id }),
    )
    .await;
    assert_eq!(
        mission_ok["result"]["openGates"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        mission_ok["result"]["childOpenGates"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    ws_with_gate
        .send(WsMsg::Text(
            json!({ "id": "sub-ov-2", "method": "overview.subscribe", "params": { "channel": "ov_ch_ok" } })
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
    let sub_ok_frames = common::drain_ws(&mut ws_with_gate, Duration::from_millis(120)).await;
    let ov_ok_push = sub_ok_frames
        .iter()
        .find(|v| v.get("channel").and_then(Value::as_str) == Some("ov_ch_ok"))
        .expect("overview.subscribe must push initial overview snapshot");
    assert_eq!(ov_ok_push["data"]["openGates"].as_array().unwrap().len(), 2);
    assert_eq!(ov_ok_push["data"]["stats"]["openGates"], 2);
    assert_eq!(ov_ok_push["data"]["attention"]["total"], 3);

    // 3) Local UDS (full: true) receives full gate records.
    let local_list = local.request("task.list", json!({}), 5_000).await.unwrap();
    assert_eq!(local_list["gates"].as_array().unwrap().len(), 2);
    let local_mission = local
        .request(
            "workstation.mission",
            json!({ "taskId": parent_task.id }),
            5_000,
        )
        .await
        .unwrap();
    assert_eq!(local_mission["openGates"].as_array().unwrap().len(), 1);
    assert_eq!(local_mission["childOpenGates"].as_array().unwrap().len(), 1);

    handle.shutdown().await;
    let _ = std::fs::remove_file(&sock);
}

#[tokio::test]
async fn remote_event_history_and_subscriptions_enforce_gate_and_evidence_scopes() {
    use workstation_server::types::{GateChoice, LaunchRequest};

    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let repo_dir = tmp.path().join("repo");
    std::fs::create_dir_all(&repo_dir).unwrap();
    let sock = tmp.path().join("events-scope.sock");
    let handle = start_server(ServerConfig {
        home,
        socket_path: sock.clone(),
        wss_bind: Some("127.0.0.1:0".into()),
        wss_plain_loopback: true,
        allowed_workspace_roots: vec![repo_dir.clone()],
        ..Default::default()
    })
    .await
    .unwrap();

    let req: LaunchRequest = serde_json::from_value(json!({
        "goal": "event scope test task",
        "cwd": repo_dir.to_string_lossy().to_string(),
    }))
    .unwrap();
    let (task, _) = handle
        .state
        .store
        .create_task(&req, "workflow")
        .await
        .unwrap();

    handle
        .state
        .store
        .record_domain_event(
            Some(task.id.clone()),
            None,
            "agent_message",
            json!({ "text": "msg-before-gate" }),
        )
        .await
        .unwrap();

    let (gate, _) = handle
        .state
        .store
        .create_gate(
            Some(task.id.clone()),
            "approval",
            "CANARY_GATE_MARKER_863",
            "Approve canary gate",
            "medium",
            &json!({ "title": "CANARY_GATE_MARKER_863" }),
            vec![
                GateChoice {
                    id: "approve".into(),
                    label: "Approve".into(),
                    rule_prefixes: Vec::new(),
                },
                GateChoice {
                    id: "deny".into(),
                    label: "Deny".into(),
                    rule_prefixes: Vec::new(),
                },
            ],
            Some("approve".into()),
            json!({ "title": "CANARY_GATE_MARKER_863" }),
            None,
        )
        .await
        .unwrap();

    handle
        .state
        .store
        .record_domain_event(
            Some(task.id.clone()),
            None,
            "workflow_approval_requested",
            json!({ "nodeId": "n_gate", "gateId": gate.id, "attempt": 1 }),
        )
        .await
        .unwrap();

    handle
        .state
        .store
        .record_domain_event(
            Some(task.id.clone()),
            None,
            "gate_cancelled",
            json!({ "gateId": "gate_cancelled_1", "reason": "superseded" }),
        )
        .await
        .unwrap();

    handle
        .state
        .store
        .record_domain_event(
            Some(task.id.clone()),
            None,
            "mobile_verify_completed",
            json!({
                "runId": "mrun_hist_1",
                "platform": "ios",
                "passed": true,
                "status": "passed",
                "summary": "historical mobile verify",
                "screenshots": ["/tmp/canary-shot-hist.png"],
                "stepCount": 2
            }),
        )
        .await
        .unwrap();

    handle
        .state
        .store
        .record_domain_event(
            Some(task.id.clone()),
            None,
            "agent_message",
            json!({ "text": "msg-after-restricted" }),
        )
        .await
        .unwrap();

    let addr = handle.local_addr.lock().unwrap().unwrap();
    let ws_url = format!("ws://{}", addr);
    let local = RpcPipe::connect(&sock).await.unwrap();

    let sk = SigningKey::from_bytes(&[77u8; 32]);
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let jwk =
        json!({ "kty": "OKP", "crv": "Ed25519", "x": b64.encode(sk.verifying_key().to_bytes()) });

    let make_token = |principal: &str, scopes: Vec<&str>| {
        let local = &local;
        let jwk = &jwk;
        let principal = principal.to_string();
        let scopes: Vec<String> = scopes.into_iter().map(String::from).collect();
        async move {
            local
                .request(
                    "auth.createToken",
                    json!({
                        "principalId": principal,
                        "scopes": scopes,
                        "ttlMs": 600_000,
                        "jwk": jwk,
                    }),
                    5_000,
                )
                .await
                .unwrap()["token"]
                .as_str()
                .unwrap()
                .to_string()
        }
    };

    let task_only_token = make_token("ev-task-only", vec!["task:read"]).await;
    let gate_token = make_token("ev-gate-reader", vec!["task:read", "gate:read"]).await;
    let evidence_token = make_token("ev-evidence-reader", vec!["task:read", "evidence:read"]).await;
    let full_remote_token = make_token(
        "ev-full-reader",
        vec!["task:read", "gate:read", "evidence:read"],
    )
    .await;

    let gate_event_kinds = [
        "gate_opened",
        "gate_resolved",
        "gate_cancelled",
        "workflow_approval_requested",
    ];
    let event_kind = |v: &Value| -> String {
        v.get("kind")
            .or_else(|| v.get("type"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };

    // 1) task:read-only caller: gate.list denied, task.get omits openGates, history & context.events filter restricted events
    let mut ws_task_only =
        connect_and_login_ws(&ws_url, &task_only_token, &sk, "jti_ev_task_only").await;

    let gate_list_err = ws_call(&mut ws_task_only, "gl-1", "gate.list", json!({})).await;
    assert_eq!(gate_list_err["error"]["code"], "POLICY_DENIED");

    let task_get_resp = ws_call(
        &mut ws_task_only,
        "tg-1",
        "task.get",
        json!({ "taskId": task.id }),
    )
    .await;
    assert_eq!(
        task_get_resp["result"]["openGates"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    for (rpc_id, method) in [("eh-1", "events.history"), ("ce-1", "context.events")] {
        let resp = ws_call(
            &mut ws_task_only,
            rpc_id,
            method,
            json!({ "taskId": task.id, "afterSeq": 0, "limit": 100 }),
        )
        .await;
        let evs = resp["result"]["events"].as_array().unwrap();
        let kinds: Vec<String> = evs.iter().map(event_kind).collect();
        for forbidden in gate_event_kinds
            .iter()
            .chain(std::iter::once(&"mobile_verify_completed"))
        {
            assert!(
                !kinds.iter().any(|k| k == forbidden),
                "{method} leaked restricted event {forbidden} to task:read-only caller: {resp}"
            );
        }
        assert!(
            !resp.to_string().contains("CANARY_GATE_MARKER_863"),
            "{method} leaked canary gate title: {resp}"
        );
        assert!(
            !resp.to_string().contains("canary-shot-hist.png"),
            "{method} leaked mobile screenshot path: {resp}"
        );
        assert_eq!(
            kinds,
            vec!["task_created", "agent_message", "agent_message"],
            "{method} must still return visible task events"
        );
        assert_eq!(resp["result"]["hasMore"], false);
    }

    // Verify accurate forward and backward pagination when restricted events are interleaved
    let fwd_p1 = ws_call(
        &mut ws_task_only,
        "eh-fwd-1",
        "events.history",
        json!({ "taskId": task.id, "afterSeq": 0, "limit": 2 }),
    )
    .await;
    let fwd_evs1 = fwd_p1["result"]["events"].as_array().unwrap();
    assert_eq!(fwd_evs1.len(), 2);
    assert_eq!(fwd_p1["result"]["hasMore"], true);
    assert_eq!(event_kind(&fwd_evs1[0]), "task_created");
    assert_eq!(fwd_evs1[1]["payload"]["text"], "msg-before-gate");

    let fwd_cursor = fwd_evs1[1]["seq"].as_i64().unwrap();
    let fwd_p2 = ws_call(
        &mut ws_task_only,
        "eh-fwd-2",
        "events.history",
        json!({ "taskId": task.id, "afterSeq": fwd_cursor, "limit": 2 }),
    )
    .await;
    let fwd_evs2 = fwd_p2["result"]["events"].as_array().unwrap();
    assert_eq!(fwd_evs2.len(), 1);
    assert_eq!(fwd_p2["result"]["hasMore"], false);
    assert_eq!(fwd_evs2[0]["payload"]["text"], "msg-after-restricted");

    let bwd_p1 = ws_call(
        &mut ws_task_only,
        "eh-bwd-1",
        "events.history",
        json!({ "taskId": task.id, "tail": true, "limit": 2 }),
    )
    .await;
    let bwd_evs1 = bwd_p1["result"]["events"].as_array().unwrap();
    assert_eq!(bwd_evs1.len(), 2);
    assert_eq!(bwd_p1["result"]["hasMore"], true);
    assert_eq!(bwd_evs1[0]["payload"]["text"], "msg-before-gate");
    assert_eq!(bwd_evs1[1]["payload"]["text"], "msg-after-restricted");

    let bwd_cursor = bwd_evs1[0]["seq"].as_i64().unwrap();
    let bwd_p2 = ws_call(
        &mut ws_task_only,
        "eh-bwd-2",
        "events.history",
        json!({ "taskId": task.id, "beforeSeq": bwd_cursor, "limit": 2 }),
    )
    .await;
    let bwd_evs2 = bwd_p2["result"]["events"].as_array().unwrap();
    assert_eq!(bwd_evs2.len(), 1);
    assert_eq!(bwd_p2["result"]["hasMore"], false);
    assert_eq!(event_kind(&bwd_evs2[0]), "task_created");

    // Subscribe task:read-only caller via BOTH bridge.subscribe and generic task.subscribe
    ws_task_only
        .send(WsMsg::Text(
            json!({
                "id": "sub-bridge-restricted",
                "method": "bridge.subscribe",
                "params": {
                    "channel": "bridge_ev_restricted",
                    "method": "events.subscribe",
                    "afterSeq": 0,
                    "params": { "taskId": task.id }
                }
            })
            .to_string()
            .into(),
        ))
        .await
        .unwrap();
    let bridge_catchup = common::drain_ws(&mut ws_task_only, Duration::from_millis(120)).await;
    let bridge_ev_frames: Vec<&Value> = bridge_catchup
        .iter()
        .filter(|v| v.get("channel").and_then(Value::as_str) == Some("bridge_ev_restricted"))
        .collect();
    assert_eq!(bridge_ev_frames.len(), 3);
    for frame in &bridge_ev_frames {
        let k = event_kind(&frame["data"]);
        assert!(
            !gate_event_kinds.contains(&k.as_str()) && k != "mobile_verify_completed",
            "bridge.subscribe catchup leaked restricted event: {frame}"
        );
    }

    ws_task_only
        .send(WsMsg::Text(
            json!({
                "id": "sub-task-restricted",
                "method": "task.subscribe",
                "params": {
                    "channel": "task_ev_restricted",
                    "taskId": task.id,
                    "afterSeq": 0
                }
            })
            .to_string()
            .into(),
        ))
        .await
        .unwrap();
    let task_sub_catchup = common::drain_ws(&mut ws_task_only, Duration::from_millis(120)).await;
    let task_ev_frames: Vec<&Value> = task_sub_catchup
        .iter()
        .filter(|v| v.get("channel").and_then(Value::as_str) == Some("task_ev_restricted"))
        .collect();
    assert_eq!(task_ev_frames.len(), 3);
    for frame in &task_ev_frames {
        let k = event_kind(&frame["data"]);
        assert!(
            !gate_event_kinds.contains(&k.as_str()) && k != "mobile_verify_completed",
            "task.subscribe catchup leaked restricted event: {frame}"
        );
    }

    // 2) gate:read caller sees gate events but not mobile_verify_completed
    let mut ws_gate = connect_and_login_ws(&ws_url, &gate_token, &sk, "jti_ev_gate").await;
    let gate_hist = ws_call(
        &mut ws_gate,
        "eh-gate",
        "events.history",
        json!({ "taskId": task.id, "afterSeq": 0, "limit": 100 }),
    )
    .await;
    let gate_hist_kinds: Vec<String> = gate_hist["result"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(event_kind)
        .collect();
    assert!(gate_hist_kinds.contains(&"gate_opened".to_string()));
    assert!(gate_hist_kinds.contains(&"workflow_approval_requested".to_string()));
    assert!(gate_hist_kinds.contains(&"gate_cancelled".to_string()));
    assert!(!gate_hist_kinds.contains(&"mobile_verify_completed".to_string()));

    ws_gate
        .send(WsMsg::Text(
            json!({
                "id": "sub-bridge-gate",
                "method": "bridge.subscribe",
                "params": {
                    "channel": "bridge_ev_gate",
                    "method": "events.subscribe",
                    "afterSeq": 0,
                    "params": { "taskId": task.id }
                }
            })
            .to_string()
            .into(),
        ))
        .await
        .unwrap();
    let gate_catchup: Vec<String> = common::drain_ws(&mut ws_gate, Duration::from_millis(120))
        .await
        .iter()
        .filter(|v| v.get("channel").and_then(Value::as_str) == Some("bridge_ev_gate"))
        .map(|v| event_kind(&v["data"]))
        .collect();
    assert!(gate_catchup.contains(&"gate_opened".to_string()));
    assert!(gate_catchup.contains(&"workflow_approval_requested".to_string()));
    assert!(gate_catchup.contains(&"gate_cancelled".to_string()));
    assert!(!gate_catchup.contains(&"mobile_verify_completed".to_string()));

    // 3) evidence:read caller sees mobile_verify_completed but not gate events
    let mut ws_evidence =
        connect_and_login_ws(&ws_url, &evidence_token, &sk, "jti_ev_evidence").await;
    let ev_hist = ws_call(
        &mut ws_evidence,
        "eh-evidence",
        "events.history",
        json!({ "taskId": task.id, "afterSeq": 0, "limit": 100 }),
    )
    .await;
    let ev_hist_kinds: Vec<String> = ev_hist["result"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(event_kind)
        .collect();
    assert!(ev_hist_kinds.contains(&"mobile_verify_completed".to_string()));
    for gkind in gate_event_kinds {
        assert!(!ev_hist_kinds.iter().any(|k| k == gkind));
    }

    ws_evidence
        .send(WsMsg::Text(
            json!({
                "id": "sub-bridge-evidence",
                "method": "bridge.subscribe",
                "params": {
                    "channel": "bridge_ev_evidence",
                    "method": "events.subscribe",
                    "afterSeq": 0,
                    "params": { "taskId": task.id }
                }
            })
            .to_string()
            .into(),
        ))
        .await
        .unwrap();
    let evidence_catchup: Vec<String> =
        common::drain_ws(&mut ws_evidence, Duration::from_millis(120))
            .await
            .iter()
            .filter(|v| v.get("channel").and_then(Value::as_str) == Some("bridge_ev_evidence"))
            .map(|v| event_kind(&v["data"]))
            .collect();
    assert!(evidence_catchup.contains(&"mobile_verify_completed".to_string()));
    for gkind in gate_event_kinds {
        assert!(!evidence_catchup.iter().any(|k| k == gkind));
    }

    // 4) Remote caller with both gate:read and evidence:read sees all events
    let mut ws_full = connect_and_login_ws(&ws_url, &full_remote_token, &sk, "jti_ev_full").await;
    ws_full
        .send(WsMsg::Text(
            json!({
                "id": "sub-task-full",
                "method": "task.subscribe",
                "params": {
                    "channel": "task_ev_full",
                    "taskId": task.id,
                    "afterSeq": 0
                }
            })
            .to_string()
            .into(),
        ))
        .await
        .unwrap();
    let full_catchup: Vec<String> = common::drain_ws(&mut ws_full, Duration::from_millis(120))
        .await
        .iter()
        .filter(|v| v.get("channel").and_then(Value::as_str) == Some("task_ev_full"))
        .map(|v| event_kind(&v["data"]))
        .collect();
    assert!(full_catchup.contains(&"gate_opened".to_string()));
    assert!(full_catchup.contains(&"workflow_approval_requested".to_string()));
    assert!(full_catchup.contains(&"gate_cancelled".to_string()));
    assert!(full_catchup.contains(&"mobile_verify_completed".to_string()));

    // 5) Trigger live gate_resolved, mobile_verify_completed, and visible agent_message
    local
        .request(
            "gate.resolve",
            json!({
                "gateId": gate.id,
                "choice": "approve",
                "expectedRevision": 1,
                "note": "approved on local UDS"
            }),
            5_000,
        )
        .await
        .unwrap();

    handle
        .state
        .store
        .record_domain_event(
            Some(task.id.clone()),
            None,
            "mobile_verify_completed",
            json!({
                "runId": "mrun_live_1",
                "platform": "ios",
                "passed": true,
                "status": "passed",
                "summary": "live mobile verify",
                "screenshots": ["/tmp/canary-shot-live.png"],
                "stepCount": 1
            }),
        )
        .await
        .unwrap();

    handle
        .state
        .store
        .record_domain_event(
            Some(task.id.clone()),
            None,
            "agent_message",
            json!({ "text": "live-visible-after-restricted" }),
        )
        .await
        .unwrap();

    // task:read-only gets live agent_message on both channels, zero gate_resolved or mobile_verify_completed
    let task_only_live = common::drain_ws(&mut ws_task_only, Duration::from_millis(120)).await;
    for ch in ["bridge_ev_restricted", "task_ev_restricted"] {
        let ch_frames: Vec<&Value> = task_only_live
            .iter()
            .filter(|v| v.get("channel").and_then(Value::as_str) == Some(ch))
            .collect();
        let kinds: Vec<String> = ch_frames.iter().map(|v| event_kind(&v["data"])).collect();
        assert_eq!(
            kinds,
            vec!["agent_message"],
            "channel {ch} must only receive live visible event, got: {ch_frames:?}"
        );
        assert_eq!(
            ch_frames[0]["data"]["payload"]["text"],
            "live-visible-after-restricted"
        );
    }

    // gate:read gets live gate_resolved + agent_message, zero mobile_verify_completed
    let gate_live: Vec<String> = common::drain_ws(&mut ws_gate, Duration::from_millis(120))
        .await
        .iter()
        .filter(|v| v.get("channel").and_then(Value::as_str) == Some("bridge_ev_gate"))
        .map(|v| event_kind(&v["data"]))
        .collect();
    assert!(gate_live.contains(&"gate_resolved".to_string()));
    assert!(gate_live.contains(&"agent_message".to_string()));
    assert!(!gate_live.contains(&"mobile_verify_completed".to_string()));

    // evidence:read gets live mobile_verify_completed + agent_message, zero gate_resolved
    let evidence_live: Vec<String> = common::drain_ws(&mut ws_evidence, Duration::from_millis(120))
        .await
        .iter()
        .filter(|v| v.get("channel").and_then(Value::as_str) == Some("bridge_ev_evidence"))
        .map(|v| event_kind(&v["data"]))
        .collect();
    assert!(evidence_live.contains(&"mobile_verify_completed".to_string()));
    assert!(evidence_live.contains(&"agent_message".to_string()));
    assert!(!evidence_live.contains(&"gate_resolved".to_string()));

    // full remote caller gets all three live events
    let full_live: Vec<String> = common::drain_ws(&mut ws_full, Duration::from_millis(120))
        .await
        .iter()
        .filter(|v| v.get("channel").and_then(Value::as_str) == Some("task_ev_full"))
        .map(|v| event_kind(&v["data"]))
        .collect();
    assert!(full_live.contains(&"gate_resolved".to_string()));
    assert!(full_live.contains(&"mobile_verify_completed".to_string()));
    assert!(full_live.contains(&"agent_message".to_string()));

    // 6) Local UDS (auth.full == true) receives all events via events.history
    let local_hist = local
        .request(
            "events.history",
            json!({ "taskId": task.id, "afterSeq": 0, "limit": 100 }),
            5_000,
        )
        .await
        .unwrap();
    let local_kinds: Vec<String> = local_hist["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(event_kind)
        .collect();
    assert!(local_kinds.contains(&"gate_opened".to_string()));
    assert!(local_kinds.contains(&"gate_resolved".to_string()));
    assert!(local_kinds.contains(&"gate_cancelled".to_string()));
    assert!(local_kinds.contains(&"workflow_approval_requested".to_string()));
    assert!(local_kinds.contains(&"mobile_verify_completed".to_string()));

    handle.shutdown().await;
    let _ = std::fs::remove_file(&sock);
}
