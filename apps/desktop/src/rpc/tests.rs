use super::uds::*;
use super::wss::*;
use super::*;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::sync::atomic::AtomicUsize;

fn make_test_inner() -> (Arc<UdsInner>, Arc<AtomicUsize>) {
    let status_count = Arc::new(AtomicUsize::new(0));
    let sc = status_count.clone();
    let inner = Arc::new(UdsInner {
        socket_path: "/tmp/unused-test.sock".to_string(),
        writer: Mutex::new(None),
        pending: Mutex::new(HashMap::new()),
        seq: AtomicU64::new(1),
        conn_gen: AtomicU64::new(0),
        connected: AtomicBool::new(false),
        closed: AtomicBool::new(false),
        last_error: Mutex::new(String::new()),
        on_lifecycle: Arc::new(move |ev| {
            if matches!(
                ev,
                ConnectionEvent::Connected { .. } | ConnectionEvent::Disconnected { .. }
            ) {
                sc.fetch_add(1, Ordering::SeqCst);
            }
        }),
        on_push: Arc::new(|_, _| {}),
    });
    (inner, status_count)
}

#[test]
fn stale_disconnect_from_old_generation_cannot_kill_new_connection() {
    let (inner, _sc) = make_test_inner();
    let (c1, _p1) = StdUnixStream::pair().unwrap();
    let (c2, _p2) = StdUnixStream::pair().unwrap();

    inner.attach_stream(c1);
    assert_eq!(inner.conn_gen.load(Ordering::SeqCst), 1);
    assert!(inner.connected.load(Ordering::SeqCst));

    inner.attach_stream(c2);
    assert_eq!(inner.conn_gen.load(Ordering::SeqCst), 2);

    // Late EOF from connection #1's reader thread must be ignored.
    inner.handle_disconnect(1);
    assert!(
        inner.connected.load(Ordering::SeqCst),
        "stale disconnect must not drop new conn"
    );
    assert!(
        inner.writer.lock().unwrap().is_some(),
        "writer for new conn preserved"
    );

    // Disconnect for current generation (2) must clean up.
    inner.handle_disconnect(2);
    assert!(!inner.connected.load(Ordering::SeqCst));
}

#[test]
fn close_shuts_down_socket_and_fails_pending_requests_immediately() {
    let (inner, sc) = make_test_inner();
    let (c1, _p1) = StdUnixStream::pair().unwrap();
    inner.attach_stream(c1);
    let before = sc.load(Ordering::SeqCst);

    // Simulate a pending request hanging on a reader thread.
    let (tx, rx) = mpsc::sync_channel(1);
    inner
        .pending
        .lock()
        .unwrap()
        .insert("nsh-pend-1".to_string(), tx);

    let client = UdsClient {
        inner: inner.clone(),
    };
    client.close_inner();
    assert!(client.is_closed_flag());
    assert!(!inner.connected.load(Ordering::SeqCst));
    assert_eq!(
        sc.load(Ordering::SeqCst),
        before + 1,
        "on_status(false) fired once"
    );
    client.close_inner();
    assert_eq!(
        sc.load(Ordering::SeqCst),
        before + 1,
        "idempotent close does not double-fire"
    );

    let res = rx
        .recv_timeout(Duration::from_secs(1))
        .expect("pending failed promptly");
    assert!(res.is_err());
    assert_eq!(res.unwrap_err().code, "CLOSED");
}

#[test]
fn derive_dpop_htu_canonicalizes_ws_and_wss_urls() {
    assert_eq!(
        derive_dpop_htu("wss://localhost:8787/workstation").as_deref(),
        Some("https://localhost:8787/workstation")
    );
    assert_eq!(
        derive_dpop_htu("wss://Example.COM:443/workstation?x=1#y").as_deref(),
        Some("https://example.com/workstation")
    );
    assert_eq!(
        derive_dpop_htu("ws://127.0.0.1:80/ws").as_deref(),
        Some("http://127.0.0.1/ws")
    );
    assert_eq!(
        derive_dpop_htu("wss://[::1]:8443/workstation").as_deref(),
        Some("https://[::1]:8443/workstation")
    );
    assert_eq!(derive_dpop_htu("/workstation"), None);
}

#[test]
fn sanitize_connection_error_redacts_tokens_and_private_keys() {
    let tok = "ws_secret_token_999";
    let sanitized = sanitize_connection_error(
        &format!("WSS auth.login failed with {tok} and Bearer abc.def.ghi"),
        tok,
    );
    assert!(!sanitized.contains(tok));
    assert!(!sanitized.contains("abc.def.ghi"));
    assert!(sanitized.contains("[REDACTED]"));

    let key_err = sanitize_connection_error(
        "failed parsing -----BEGIN PRIVATE KEY-----\nMIIE...\n-----END PRIVATE KEY-----",
        "",
    );
    assert!(!key_err.contains("MIIE"));
    assert_eq!(key_err, "TLS_KEY_CONFIG_ERROR");
}

#[test]
fn ws_client_forwards_malformed_ca_pem_error_via_lifecycle() {
    let (tx, rx) = mpsc::channel();
    let dpop = Arc::new(DPoPKey::from_seed([7u8; 32]));
    let ws = WsClient::new_with_lifecycle(
        "wss://127.0.0.1:19999/workstation",
        "secret-tok-123",
        dpop,
        Some(
            b"-----BEGIN CERTIFICATE-----\nNOT_VALID_BASE64!!!\n-----END CERTIFICATE-----".to_vec(),
        ),
        false,
        Arc::new(move |ev| {
            let _ = tx.send(ev);
        }),
        Arc::new(|_, _| {}),
    )
    .expect("construct ws client");

    let deadline = Instant::now() + Duration::from_secs(3);
    let mut saw_failed = None;
    while Instant::now() < deadline {
        if let Ok(ev) = rx.recv_timeout(Duration::from_millis(50))
            && let ConnectionEvent::Failed { error } = ev
        {
            saw_failed = Some(error);
            break;
        }
    }
    ws.close();
    let err = saw_failed.expect("expected ConnectionEvent::Failed for malformed CA PEM");
    assert!(
        err.contains("CA") || err.contains("PEM"),
        "unexpected CA error message: {err}"
    );
    assert!(!err.contains("secret-tok-123"));
}

#[test]
fn ws_session_disconnects_and_emits_error_on_pong_timeout() {
    use tokio_tungstenite::tungstenite::Message;

    // Bind a local plain ws:// server that approves auth.login and intentionally drops Pings (no Pong).
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind tcp");
    let addr = listener.local_addr().expect("local addr");
    listener.set_nonblocking(true).expect("nonblocking");

    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    let srv_handle = std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            if let Ok((stream, _)) = tokio::time::timeout(Duration::from_secs(3), listener.accept())
                .await
                .unwrap()
            {
                let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
                // Read auth.login and reply with scopes.
                if let Some(Ok(Message::Text(txt))) = ws.next().await {
                    let req: Value = serde_json::from_str(&txt).unwrap();
                    let id = req["id"].as_str().unwrap_or("nsh-auth-initial");
                    let reply = json!({
                        "id": id,
                        "result": { "scopes": ["task:read", "gate:resolve"] }
                    })
                    .to_string();
                    ws.send(Message::Text(reply.into())).await.unwrap();
                }
                // Keep socket open without reading/answering Ping frames so tungstenite won't auto-Pong.
                while !stop_srv.load(Ordering::SeqCst) {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            }
        });
    });

    let (tx, rx) = mpsc::channel();
    let dpop = Arc::new(DPoPKey::from_seed([8u8; 32]));
    let ws = WsClient::new_with_lifecycle_and_heartbeat(
        &format!("ws://{addr}/workstation"),
        "hb-token-xyz",
        dpop,
        None,
        false,
        WsHeartbeatConfig {
            ping_interval: Duration::from_millis(40),
            pong_timeout: Duration::from_millis(60),
        },
        Arc::new(move |ev| {
            let _ = tx.send(ev);
        }),
        Arc::new(|_, _| {}),
    )
    .expect("construct ws client");

    let mut saw_connected_scopes = None;
    let mut saw_timeout_error = None;
    let mut saw_disconnected = false;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Ok(ev) = rx.recv_timeout(Duration::from_millis(50)) {
            match ev {
                ConnectionEvent::Connected { scopes } => {
                    saw_connected_scopes = Some(scopes);
                }
                ConnectionEvent::Failed { error } if error.contains("pong timeout") => {
                    saw_timeout_error = Some(error);
                }
                ConnectionEvent::Disconnected { .. } => {
                    saw_disconnected = true;
                    if saw_timeout_error.is_some() {
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    ws.close();
    stop.store(true, Ordering::SeqCst);
    let _ = srv_handle.join();

    assert_eq!(
        saw_connected_scopes,
        Some(vec!["task:read".to_string(), "gate:resolve".to_string()])
    );
    assert!(
        saw_timeout_error.is_some(),
        "expected heartbeat pong timeout failure event"
    );
    assert!(
        saw_disconnected,
        "expected Disconnected event after pong timeout"
    );
}

#[test]
fn parse_incoming_frame_handles_string_and_i64_response_ids() {
    match parse_incoming_frame(&json!({ "id": "nsh-7", "result": { "ok": true } })) {
        Some(IncomingFrame::Response { id, outcome: Ok(v) }) => {
            assert_eq!(id, "nsh-7");
            assert_eq!(v, json!({ "ok": true }));
        }
        other => panic!("expected Ok Response for string id, got {other:?}"),
    }

    match parse_incoming_frame(&json!({ "id": 42, "result": null })) {
        Some(IncomingFrame::Response { id, outcome: Ok(v) }) => {
            assert_eq!(id, "42");
            assert_eq!(v, Value::Null);
        }
        other => panic!("expected Ok Response for i64 id, got {other:?}"),
    }
}

#[test]
fn parse_incoming_frame_decodes_wire_errors_and_handles_null_error_fields() {
    let err_frame = json!({
        "id": "wss-9",
        "error": {
            "code": "FORBIDDEN",
            "domainCode": "AUTH_SCOPE",
            "message": "scope denied",
            "reasonCode": "MISSING_SCOPE",
            "retryable": true,
            "details": { "scope": "task:submit" }
        }
    });
    match parse_incoming_frame(&err_frame) {
        Some(IncomingFrame::Response {
            id,
            outcome: Err(err),
        }) => {
            assert_eq!(id, "wss-9");
            assert_eq!(err.code, "FORBIDDEN");
            assert_eq!(err.domain_code, "AUTH_SCOPE");
            assert_eq!(err.message, "scope denied");
            assert_eq!(err.reason_code, "MISSING_SCOPE");
            assert!(err.retryable);
            assert_eq!(*err.details, json!({ "scope": "task:submit" }));
        }
        other => panic!("expected Err Response, got {other:?}"),
    }

    // Null error with a result is treated as a successful response.
    match parse_incoming_frame(&json!({ "id": "nsh-8", "result": 123, "error": null })) {
        Some(IncomingFrame::Response { id, outcome: Ok(v) }) => {
            assert_eq!(id, "nsh-8");
            assert_eq!(v, json!(123));
        }
        other => {
            panic!("expected Ok Response when error is null and result present, got {other:?}")
        }
    }

    // Null error without a result must NOT be treated as a valid response.
    assert!(parse_incoming_frame(&json!({ "id": "nsh-9", "error": null })).is_none());
}

#[test]
fn parse_incoming_frame_classifies_push_frames_and_ignores_unknown_frames() {
    match parse_incoming_frame(&json!({
        "channel": "workstation_domain_events",
        "data": { "seq": 11 }
    })) {
        Some(IncomingFrame::Push { channel, data }) => {
            assert_eq!(channel, "workstation_domain_events");
            assert_eq!(data, json!({ "seq": 11 }));
        }
        other => panic!("expected Push with data, got {other:?}"),
    }

    // Missing push data defaults to `{}` across both transports.
    match parse_incoming_frame(&json!({
        "channel": "workstation_hub_push",
        "extra": "should_not_leak"
    })) {
        Some(IncomingFrame::Push { channel, data }) => {
            assert_eq!(channel, "workstation_hub_push");
            assert_eq!(data, json!({}));
        }
        other => panic!("expected Push with empty object fallback, got {other:?}"),
    }

    // `type: "push"` without channel still classifies as Push with empty object fallback.
    match parse_incoming_frame(&json!({ "type": "push" })) {
        Some(IncomingFrame::Push { channel, data }) => {
            assert_eq!(channel, "");
            assert_eq!(data, json!({}));
        }
        other => panic!("expected Push for type=push, got {other:?}"),
    }

    // Ignored frames.
    assert!(parse_incoming_frame(&json!(null)).is_none());
    assert!(parse_incoming_frame(&json!([1, 2, 3])).is_none());
    assert!(parse_incoming_frame(&json!({ "id": "orphan" })).is_none());
    assert!(parse_incoming_frame(&json!({ "foo": "bar" })).is_none());
}

#[test]
fn stale_response_id_does_not_invoke_on_push_in_uds_or_ws() {
    let uds_pushes = Arc::new(AtomicUsize::new(0));
    let uds_pushes_cb = Arc::clone(&uds_pushes);
    let uds_inner = UdsInner {
        socket_path: "/tmp/unused-test.sock".to_string(),
        writer: Mutex::new(None),
        pending: Mutex::new(HashMap::new()),
        seq: AtomicU64::new(1),
        conn_gen: AtomicU64::new(0),
        connected: AtomicBool::new(true),
        closed: AtomicBool::new(false),
        last_error: Mutex::new(String::new()),
        on_lifecycle: Arc::new(|_| {}),
        on_push: Arc::new(move |_, _| {
            uds_pushes_cb.fetch_add(1, Ordering::SeqCst);
        }),
    };
    let stale_frame = json!({
        "id": "stale-1",
        "result": { "ok": true },
        "channel": "workstation_domain_events",
        "type": "push"
    });
    uds_inner.dispatch_value(stale_frame.clone());
    assert_eq!(uds_pushes.load(Ordering::SeqCst), 0);

    let ws_pushes = Arc::new(AtomicUsize::new(0));
    let ws_pushes_cb = Arc::clone(&ws_pushes);
    let (cmd_tx, _cmd_rx) = tokio::sync::mpsc::unbounded_channel();
    let ws_shared = Arc::new(WsShared {
        url: "ws://127.0.0.1:1/workstation".to_string(),
        htu: "http://127.0.0.1:1/workstation".to_string(),
        ca_pem: None,
        insecure: false,
        heartbeat: WsHeartbeatConfig::default(),
        token: Mutex::new(String::new()),
        dpop: Arc::new(DPoPKey::from_seed([9u8; 32])),
        seq: AtomicU64::new(1),
        connected: AtomicBool::new(true),
        closed: AtomicBool::new(false),
        last_error: Mutex::new(String::new()),
        scopes: Mutex::new(Vec::new()),
        cmd_tx,
        on_lifecycle: Arc::new(|_| {}),
        on_push: Arc::new(move |_, _| {
            ws_pushes_cb.fetch_add(1, Ordering::SeqCst);
        }),
    });
    let mut pending = HashMap::new();
    handle_ws_value(&ws_shared, &stale_frame, &mut pending);
    assert_eq!(ws_pushes.load(Ordering::SeqCst), 0);
}

impl UdsClient {
    fn is_closed_flag(&self) -> bool {
        self.inner.closed.load(Ordering::SeqCst)
    }
}

// ---- Helper & in-memory transport unit tests ----

struct MemWsStream {
    inbound: tokio::sync::mpsc::UnboundedReceiver<
        Result<tokio_tungstenite::tungstenite::Message, String>,
    >,
    outbound: tokio::sync::mpsc::UnboundedSender<tokio_tungstenite::tungstenite::Message>,
}

impl futures_util::Stream for MemWsStream {
    type Item = Result<tokio_tungstenite::tungstenite::Message, String>;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.inbound.poll_recv(cx)
    }
}

impl futures_util::Sink<tokio_tungstenite::tungstenite::Message> for MemWsStream {
    type Error = String;

    fn poll_ready(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), Self::Error>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn start_send(
        self: std::pin::Pin<&mut Self>,
        item: tokio_tungstenite::tungstenite::Message,
    ) -> Result<(), Self::Error> {
        self.outbound
            .send(item)
            .map_err(|_| "outbound channel closed".to_string())
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), Self::Error>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn poll_close(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), Self::Error>> {
        std::task::Poll::Ready(Ok(()))
    }
}

fn make_mem_ws_pair() -> (
    MemWsStream,
    tokio::sync::mpsc::UnboundedSender<Result<tokio_tungstenite::tungstenite::Message, String>>,
    tokio::sync::mpsc::UnboundedReceiver<tokio_tungstenite::tungstenite::Message>,
) {
    let (in_tx, in_rx) = tokio::sync::mpsc::unbounded_channel();
    let (out_tx, out_rx) = tokio::sync::mpsc::unbounded_channel();
    (
        MemWsStream {
            inbound: in_rx,
            outbound: out_tx,
        },
        in_tx,
        out_rx,
    )
}

fn make_test_ws_shared(
    url: &str,
    ca_pem: Option<Vec<u8>>,
    insecure: bool,
    heartbeat: WsHeartbeatConfig,
    on_lifecycle: LifecycleCallback,
    on_push: PushCallback,
) -> (Arc<WsShared>, tokio::sync::mpsc::UnboundedReceiver<WsCmd>) {
    let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel();
    let htu = derive_dpop_htu(url).unwrap_or_else(|| "https://example.com/ws".to_string());
    let shared = Arc::new(WsShared {
        url: url.to_string(),
        htu,
        ca_pem,
        insecure,
        heartbeat,
        token: Mutex::new("tok-initial".to_string()),
        dpop: Arc::new(DPoPKey::from_seed([11u8; 32])),
        seq: AtomicU64::new(1),
        connected: AtomicBool::new(false),
        closed: AtomicBool::new(false),
        last_error: Mutex::new(String::new()),
        scopes: Mutex::new(Vec::new()),
        cmd_tx,
        on_lifecycle,
        on_push,
    });
    (shared, cmd_rx)
}

struct MemUdsReader {
    rx: mpsc::Receiver<Vec<u8>>,
    buf: Vec<u8>,
    pos: usize,
}

impl Read for MemUdsReader {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.buf.len() {
            match self.rx.recv() {
                Ok(chunk) => {
                    self.buf = chunk;
                    self.pos = 0;
                }
                Err(_) => return Ok(0),
            }
        }
        let n = (self.buf.len() - self.pos).min(out.len());
        out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

struct MemUdsWriter {
    written: Arc<Mutex<Vec<u8>>>,
    shutdown_called: Arc<AtomicBool>,
    fail_writes: bool,
}

impl Write for MemUdsWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.fail_writes {
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "simulated write error",
            ));
        }
        self.written.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl UdsWriteStream for MemUdsWriter {
    fn shutdown(&self) -> std::io::Result<()> {
        self.shutdown_called.store(true, Ordering::SeqCst);
        Ok(())
    }
}

#[test]
fn rpc_error_from_wire_and_disconnect_helpers() {
    let full = RpcError::from_wire(&json!({
        "code": "FORBIDDEN",
        "domainCode": "AUTH_STEP_UP",
        "message": "elevated scope required",
        "reasonCode": "TOTP_REQUIRED",
        "retryable": true,
        "details": { "scope": "gate:resolve" }
    }));
    assert_eq!(full.code, "FORBIDDEN");
    assert_eq!(full.domain_code, "AUTH_STEP_UP");
    assert_eq!(full.message, "elevated scope required");
    assert_eq!(full.reason_code, "TOTP_REQUIRED");
    assert!(full.retryable);
    assert_eq!(full.details["scope"], "gate:resolve");
    assert!(!full.is_generic_disconnect());

    let minimal = RpcError::from_wire(&json!({}));
    assert_eq!(minimal.code, "REMOTE_ERROR");
    assert_eq!(minimal.message, "UNKNOWN_ERROR");
    assert!(!minimal.retryable);

    let code_only = RpcError::from_wire(&json!({ "code": "STEP_UP_REQUIRED" }));
    assert_eq!(code_only.message, "STEP_UP_REQUIRED");

    assert!(RpcError::new("BRIDGE_UNAVAILABLE", "x").is_generic_disconnect());
    assert!(RpcError::new("CLOSED", "x").is_generic_disconnect());
    assert!(RpcError::new("DISCONNECTED", "x").is_generic_disconnect());
    assert!(RpcError::new("BRIDGE_EXIT", "x").is_generic_disconnect());
}

#[test]
fn uds_dispatch_value_routes_responses_errors_and_pushes() {
    let pushes: Arc<Mutex<Vec<(String, Value)>>> = Arc::new(Mutex::new(Vec::new()));
    let pushes_cb = Arc::clone(&pushes);
    let inner = Arc::new(UdsInner {
        socket_path: "/tmp/test.sock".into(),
        writer: Mutex::new(None),
        pending: Mutex::new(HashMap::new()),
        seq: AtomicU64::new(1),
        conn_gen: AtomicU64::new(1),
        connected: AtomicBool::new(true),
        closed: AtomicBool::new(false),
        last_error: Mutex::new(String::new()),
        on_lifecycle: Arc::new(|_| {}),
        on_push: Arc::new(move |ch, data| {
            pushes_cb.lock().unwrap().push((ch, data));
        }),
    });

    let (tx1, rx1) = mpsc::sync_channel(1);
    let (tx2, rx2) = mpsc::sync_channel(1);
    inner.pending.lock().unwrap().insert("req-1".into(), tx1);
    inner.pending.lock().unwrap().insert("42".into(), tx2);

    inner.dispatch_value(json!({ "id": "req-1", "result": { "ok": true } }));
    assert_eq!(rx1.recv().unwrap().unwrap()["ok"], true);

    inner.dispatch_value(json!({
        "id": 42,
        "error": { "code": "NOT_FOUND", "message": "missing" }
    }));
    let err = rx2.recv().unwrap().unwrap_err();
    assert_eq!(err.code, "NOT_FOUND");
    assert_eq!(err.message, "missing");

    inner.dispatch_value(json!({ "channel": "events", "data": { "seq": 9 } }));
    inner.dispatch_value(json!({ "type": "push", "data": { "seq": 10 } }));
    {
        let p = pushes.lock().unwrap();
        assert_eq!(p.len(), 2);
        assert_eq!(p[0], ("events".to_string(), json!({ "seq": 9 })));
        assert_eq!(p[1], ("".to_string(), json!({ "seq": 10 })));
    }

    // Closed client ignores further dispatches.
    inner.closed.store(true, Ordering::SeqCst);
    inner.dispatch_value(json!({ "channel": "ignored", "data": {} }));
    assert_eq!(pushes.lock().unwrap().len(), 2);
}

#[test]
fn ws_validate_url_and_build_tls_connector_cover_all_branches() {
    let (url, htu) = WsClient::validate_url("wss://example.com:8443/").unwrap();
    assert_eq!(url, "wss://example.com:8443/workstation");
    assert_eq!(htu, "https://example.com:8443/workstation");

    let (url2, htu2) = WsClient::validate_url("ws://127.0.0.1:8080/custom").unwrap();
    assert_eq!(url2, "ws://127.0.0.1:8080/custom");
    assert_eq!(htu2, "http://127.0.0.1:8080/custom");

    assert_eq!(
        WsClient::validate_url("https://example.com/ws")
            .unwrap_err()
            .code,
        "INVALID_URL"
    );
    assert_eq!(
        WsClient::validate_url("wss://bad host/ws")
            .unwrap_err()
            .code,
        "INVALID_URL"
    );

    let (s_ws, _rx) = make_test_ws_shared(
        "ws://127.0.0.1:8080/ws",
        None,
        true,
        WsHeartbeatConfig::default(),
        Arc::new(|_| {}),
        Arc::new(|_, _| {}),
    );
    assert!(build_tls_connector(&s_ws).unwrap().is_none());

    let (s_default, _rx) = make_test_ws_shared(
        "wss://example.com/ws",
        None,
        false,
        WsHeartbeatConfig::default(),
        Arc::new(|_| {}),
        Arc::new(|_, _| {}),
    );
    assert!(build_tls_connector(&s_default).unwrap().is_none());

    let (s_insecure, _rx) = make_test_ws_shared(
        "wss://example.com/ws",
        None,
        true,
        WsHeartbeatConfig::default(),
        Arc::new(|_| {}),
        Arc::new(|_, _| {}),
    );
    assert!(build_tls_connector(&s_insecure).unwrap().is_some());

    let (s_bad_pem, _rx) = make_test_ws_shared(
        "wss://example.com/ws",
        Some(b"-----BEGIN CERTIFICATE-----\nINVALID!!!\n-----END CERTIFICATE-----".to_vec()),
        false,
        WsHeartbeatConfig::default(),
        Arc::new(|_| {}),
        Arc::new(|_, _| {}),
    );
    assert!(build_tls_connector(&s_bad_pem).is_err());
}

#[test]
fn ws_step_up_impl_and_relogin_with_token_update_token_and_scopes() {
    let (shared, mut cmd_rx) = make_test_ws_shared(
        "wss://example.com/workstation",
        None,
        false,
        WsHeartbeatConfig::default(),
        Arc::new(|_| {}),
        Arc::new(|_, _| {}),
    );
    let client = WsClient {
        shared: Arc::clone(&shared),
    };

    let handler = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for _ in 0..3 {
            let Some(WsCmd::Call {
                method,
                params,
                reply,
                ..
            }) = cmd_rx.blocking_recv()
            else {
                break;
            };
            seen.push((method.clone(), params.clone()));
            match method.as_str() {
                "auth.stepUp" => {
                    if params["totpCode"] == "000000" {
                        let _ = reply.send(Ok(json!({ "token": "" })));
                    } else {
                        let _ = reply.send(Ok(json!({ "token": "elevated-tok-1" })));
                    }
                }
                "auth.login" => {
                    assert_eq!(params["token"], "elevated-tok-1");
                    assert!(params["dpop"].as_str().unwrap_or("").contains('.'));
                    let _ = reply.send(Ok(json!({ "scopes": ["task:read", "gate:resolve"] })));
                }
                _ => {}
            }
        }
        seen
    });

    let empty_err = client
        .step_up_impl("000000", json!({"kty":"OKP"}))
        .unwrap_err();
    assert_eq!(empty_err.code, "STEP_UP_FAILED");

    let scopes = client
        .step_up_impl("123456", json!({"kty":"OKP"}))
        .expect("step_up should succeed");
    assert_eq!(scopes, vec!["task:read", "gate:resolve"]);
    assert_eq!(client.scopes(), vec!["task:read", "gate:resolve"]);
    assert_eq!(shared.token.lock().unwrap().as_str(), "elevated-tok-1");

    let seen = handler.join().unwrap();
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[0].0, "auth.stepUp");
    assert_eq!(seen[1].0, "auth.stepUp");
    assert_eq!(seen[2].0, "auth.login");
}

#[test]
fn handle_ws_value_routes_results_errors_and_pushes() {
    let pushes: Arc<Mutex<Vec<(String, Value)>>> = Arc::new(Mutex::new(Vec::new()));
    let pushes_cb = Arc::clone(&pushes);
    let (shared, _cmd_rx) = make_test_ws_shared(
        "wss://example.com/ws",
        None,
        false,
        WsHeartbeatConfig::default(),
        Arc::new(|_| {}),
        Arc::new(move |ch, data| {
            pushes_cb.lock().unwrap().push((ch, data));
        }),
    );

    let mut pending = HashMap::new();
    let (tx1, mut rx1) = tokio::sync::oneshot::channel();
    pending.insert(
        "w-1".to_string(),
        PendingEntry {
            tx: tx1,
            deadline: Instant::now() + Duration::from_secs(5),
            method: "ping".into(),
        },
    );
    let (tx2, mut rx2) = tokio::sync::oneshot::channel();
    pending.insert(
        "7".to_string(),
        PendingEntry {
            tx: tx2,
            deadline: Instant::now() + Duration::from_secs(5),
            method: "fail".into(),
        },
    );

    handle_ws_value(
        &shared,
        &json!({"id": "w-1", "result": "pong"}),
        &mut pending,
    );
    assert_eq!(rx1.try_recv().unwrap().unwrap(), json!("pong"));

    handle_ws_value(
        &shared,
        &json!({"id": 7, "error": {"code": "DENIED", "message": "no"}}),
        &mut pending,
    );
    let err = rx2.try_recv().unwrap().unwrap_err();
    assert_eq!(err.code, "DENIED");

    handle_ws_value(
        &shared,
        &json!({"channel": "task.events", "data": {"id": 1}}),
        &mut pending,
    );
    handle_ws_value(
        &shared,
        &json!({"type": "push", "data": {"n": 2}}),
        &mut pending,
    );
    handle_ws_value(&shared, &json!({"type": "push"}), &mut pending);
    let p = pushes.lock().unwrap();
    assert_eq!(p.len(), 3);
    assert_eq!(p[0], ("task.events".into(), json!({"id": 1})));
    assert_eq!(p[1], ("".into(), json!({"n": 2})));
    assert_eq!(p[2], ("".into(), json!({})));
}

#[test]
fn in_memory_ws_session_auth_multiplexing_push_timeout_close_and_pong_timeout() {
    use tokio_tungstenite::tungstenite::Message;

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();

    // 1) Auth success, out-of-order multiplexing, request timeout, push frame, and close frame
    rt.block_on(async {
        let events: Arc<Mutex<Vec<ConnectionEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let pushes: Arc<Mutex<Vec<(String, Value)>>> = Arc::new(Mutex::new(Vec::new()));
        let ev_cb = Arc::clone(&events);
        let push_cb = Arc::clone(&pushes);
        let (shared, mut cmd_rx) = make_test_ws_shared(
            "ws://in-memory/workstation",
            None,
            false,
            WsHeartbeatConfig {
                ping_interval: Duration::from_secs(30),
                pong_timeout: Duration::from_millis(60),
            },
            Arc::new(move |ev| ev_cb.lock().unwrap().push(ev)),
            Arc::new(move |ch, data| push_cb.lock().unwrap().push((ch, data))),
        );
        let (mem_ws, in_tx, mut out_rx) = make_mem_ws_pair();

        let shared_run = Arc::clone(&shared);
        let session_task = tokio::spawn(async move {
            run_authenticated_session(&shared_run, mem_ws, &mut cmd_rx).await
        });

        // Read initial auth.login frame and reply with scopes.
        let login_msg = out_rx.recv().await.expect("login frame");
        let Message::Text(login_txt) = login_msg else {
            panic!("expected text auth.login");
        };
        let login_val: Value = serde_json::from_str(&login_txt).unwrap();
        assert_eq!(login_val["method"], "auth.login");
        in_tx
            .send(Ok(Message::Text(
                json!({
                    "id": login_val["id"],
                    "result": { "scopes": ["task:read"] }
                })
                .to_string()
                .into(),
            )))
            .unwrap();

        // Wait for auth.login response to transition the session to Connected
        // before enqueueing RPC calls (otherwise select! in the auth loop may
        // reject calls with "WSS 鉴权中").
        let auth_wait_deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while !shared.connected.load(Ordering::SeqCst) {
            assert!(
                tokio::time::Instant::now() < auth_wait_deadline,
                "timed out waiting for WsShared::connected after auth.login response"
            );
            tokio::time::sleep(Duration::from_millis(2)).await;
        }

        // Send two multiplexed calls and a third call that will time out.
        let (r1_tx, r1_rx) = mpsc::channel();
        let (r2_tx, r2_rx) = mpsc::channel();
        let (r3_tx, r3_rx) = mpsc::channel();
        shared
            .cmd_tx
            .send(WsCmd::Call {
                id: "c1".into(),
                method: "m.one".into(),
                params: json!({"k": 1}),
                timeout: Duration::from_secs(5),
                reply: r1_tx,
            })
            .unwrap();
        shared
            .cmd_tx
            .send(WsCmd::Call {
                id: "c2".into(),
                method: "m.two".into(),
                params: json!({"k": 2}),
                timeout: Duration::from_secs(5),
                reply: r2_tx,
            })
            .unwrap();
        shared
            .cmd_tx
            .send(WsCmd::Call {
                id: "c3".into(),
                method: "m.slow".into(),
                params: json!({}),
                timeout: Duration::from_millis(25),
                reply: r3_tx,
            })
            .unwrap();

        // Receive all three outbound request frames (order may vary if flushed from a map).
        let mut seen_ids = std::collections::HashSet::new();
        for _ in 0..3 {
            let msg = out_rx.recv().await.expect("call frame");
            let Message::Text(txt) = msg else {
                panic!("expected text call frame");
            };
            let v: Value = serde_json::from_str(&txt).unwrap();
            seen_ids.insert(v["id"].as_str().unwrap().to_string());
        }
        assert_eq!(
            seen_ids,
            std::collections::HashSet::from(
                ["c1".to_string(), "c2".to_string(), "c3".to_string(),]
            )
        );

        // Reply out of order (c2 then c1) + send a push frame.
        in_tx
            .send(Ok(Message::Text(
                json!({"id": "c2", "result": {"v": 2}}).to_string().into(),
            )))
            .unwrap();
        in_tx
            .send(Ok(Message::Text(
                json!({"id": "c1", "result": {"v": 1}}).to_string().into(),
            )))
            .unwrap();
        in_tx
            .send(Ok(Message::Text(
                json!({"channel": "live", "data": {"ok": true}})
                    .to_string()
                    .into(),
            )))
            .unwrap();

        async fn recv_async<T>(rx: &mpsc::Receiver<T>) -> T {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
            loop {
                if let Ok(v) = rx.try_recv() {
                    return v;
                }
                assert!(
                    tokio::time::Instant::now() < deadline,
                    "timed out waiting for mpsc reply"
                );
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }

        assert_eq!(recv_async(&r2_rx).await.unwrap(), json!({"v": 2}));
        assert_eq!(recv_async(&r1_rx).await.unwrap(), json!({"v": 1}));
        let timeout_err = recv_async(&r3_rx).await.unwrap_err();
        assert_eq!(timeout_err.code, "TIMEOUT");

        // Send server close frame -> session ends cleanly with "WSS close frame".
        in_tx.send(Ok(Message::Close(None))).unwrap();
        let err = session_task.await.unwrap().unwrap_err();
        assert_eq!(err, "WSS close frame");
        assert_eq!(
            *events.lock().unwrap(),
            vec![ConnectionEvent::Connected {
                scopes: vec!["task:read".into()]
            }]
        );
        assert_eq!(
            *pushes.lock().unwrap(),
            vec![("live".into(), json!({"ok": true}))]
        );
    });

    // 2) Auth error
    rt.block_on(async {
        let (shared, mut cmd_rx) = make_test_ws_shared(
            "ws://in-memory/workstation",
            None,
            false,
            WsHeartbeatConfig::default(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        );
        let (mem_ws, in_tx, mut out_rx) = make_mem_ws_pair();
        let shared_run = Arc::clone(&shared);
        let task = tokio::spawn(async move {
            run_authenticated_session(&shared_run, mem_ws, &mut cmd_rx).await
        });
        let _ = out_rx.recv().await.unwrap();
        in_tx
            .send(Ok(Message::Text(
                json!({"id": "nsh-auth-initial", "error": {"code": "UNAUTHORIZED"}})
                    .to_string()
                    .into(),
            )))
            .unwrap();
        let err = task.await.unwrap().unwrap_err();
        assert!(err.contains("auth.login failed"), "unexpected err: {err}");
    });

    // 3) Auth timeout
    rt.block_on(async {
        let (shared, mut cmd_rx) = make_test_ws_shared(
            "ws://in-memory/workstation",
            None,
            false,
            WsHeartbeatConfig::default(),
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        );
        let (mem_ws, _in_tx, _out_rx) = make_mem_ws_pair();
        let err = run_authenticated_session_with_auth_timeout(
            &shared,
            mem_ws,
            &mut cmd_rx,
            Duration::from_millis(30),
        )
        .await
        .unwrap_err();
        assert_eq!(err, "WSS auth.login timeout");
    });

    // 4) Heartbeat pong timeout in memory (no TcpListener)
    rt.block_on(async {
        let (shared, mut cmd_rx) = make_test_ws_shared(
            "ws://in-memory/workstation",
            None,
            false,
            WsHeartbeatConfig {
                ping_interval: Duration::from_millis(25),
                pong_timeout: Duration::from_millis(30),
            },
            Arc::new(|_| {}),
            Arc::new(|_, _| {}),
        );
        let (mem_ws, in_tx, mut out_rx) = make_mem_ws_pair();
        let shared_run = Arc::clone(&shared);
        let task = tokio::spawn(async move {
            run_authenticated_session(&shared_run, mem_ws, &mut cmd_rx).await
        });
        let _ = out_rx.recv().await.unwrap();
        in_tx
            .send(Ok(Message::Text(
                json!({"id": "nsh-auth-initial", "result": {"scopes": []}})
                    .to_string()
                    .into(),
            )))
            .unwrap();
        // Do not send Pong in response to Ping; session must fail with pong timeout.
        let err = task.await.unwrap().unwrap_err();
        assert_eq!(err, "WSS heartbeat pong timeout");
    });
}

#[test]
fn in_memory_uds_framing_line_limit_and_disconnect_cleanup() {
    let pushes: Arc<Mutex<Vec<(String, Value)>>> = Arc::new(Mutex::new(Vec::new()));
    let lifecycle: Arc<Mutex<Vec<ConnectionEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let pushes_cb = Arc::clone(&pushes);
    let lc_cb = Arc::clone(&lifecycle);
    let inner = Arc::new(UdsInner {
        socket_path: "/tmp/in-memory.sock".into(),
        writer: Mutex::new(None),
        pending: Mutex::new(HashMap::new()),
        seq: AtomicU64::new(1),
        conn_gen: AtomicU64::new(0),
        connected: AtomicBool::new(false),
        closed: AtomicBool::new(false),
        last_error: Mutex::new(String::new()),
        on_lifecycle: Arc::new(move |ev| lc_cb.lock().unwrap().push(ev)),
        on_push: Arc::new(move |ch, data| pushes_cb.lock().unwrap().push((ch, data))),
    });

    let (in_tx, in_rx) = mpsc::channel::<Vec<u8>>();
    let written = Arc::new(Mutex::new(Vec::new()));
    let shutdown_called = Arc::new(AtomicBool::new(false));
    let reader = MemUdsReader {
        rx: in_rx,
        buf: Vec::new(),
        pos: 0,
    };
    let writer = Box::new(MemUdsWriter {
        written: Arc::clone(&written),
        shutdown_called: Arc::clone(&shutdown_called),
        fail_writes: false,
    });
    inner.attach_io_with_limit(reader, writer, 256);
    assert!(inner.connected.load(Ordering::SeqCst));

    // Framing: blank lines, invalid JSON, leading whitespace, and valid push.
    in_tx
        .send(b"\n   \nnot-json\n   {\"channel\":\"c1\",\"data\":{\"x\":1}}\n".to_vec())
        .unwrap();

    // Register a pending call and trigger line-limit overflow -> must disconnect & fail pending.
    let (ptx, prx) = mpsc::sync_channel(1);
    inner.pending.lock().unwrap().insert("nsh-99".into(), ptx);
    let oversize = format!("{}\n", "x".repeat(300));
    in_tx.send(oversize.into_bytes()).unwrap();

    let err = prx
        .recv_timeout(Duration::from_secs(1))
        .expect("pending failed on line-limit disconnect")
        .unwrap_err();
    assert_eq!(err.code, "BRIDGE_EXIT");
    assert!(shutdown_called.load(Ordering::SeqCst));
    assert!(!inner.connected.load(Ordering::SeqCst));
    assert_eq!(
        *pushes.lock().unwrap(),
        vec![("c1".into(), json!({"x": 1}))]
    );
    assert!(
        lifecycle
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, ConnectionEvent::Disconnected { .. }))
    );
}
