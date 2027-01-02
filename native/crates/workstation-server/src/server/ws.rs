use super::*;

pub(super) fn split_origin_and_path(normalized_uri: &str) -> Option<(&str, &str)> {
    let pos = normalized_uri.find("://")?;
    let after = &normalized_uri[pos + 3..];
    let slash = after.find('/')?;
    let split_idx = pos + 3 + slash;
    Some((&normalized_uri[..split_idx], &normalized_uri[split_idx..]))
}

pub(super) fn derive_expected_htu(
    public_base_url: Option<&str>,
    is_tls: bool,
    host_header: Option<&str>,
    bound_addr: &str,
    req_path: &str,
) -> Option<String> {
    let clean_path = req_path
        .split(['?', '#'])
        .next()
        .filter(|p| !p.is_empty() && p.starts_with('/'))
        .unwrap_or("/");

    if let Some(base) = public_base_url.map(str::trim).filter(|s| !s.is_empty()) {
        let norm_base = crate::auth::normalize_htu(base)?;
        if let Some((scheme_host, base_path)) = split_origin_and_path(&norm_base) {
            if base_path == "/" {
                return crate::auth::normalize_htu(&format!("{scheme_host}{clean_path}"));
            }
            return Some(norm_base);
        }
        return Some(norm_base);
    }

    let scheme = if is_tls { "https" } else { "http" };
    let host = host_header
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(bound_addr);
    if host.is_empty() {
        return None;
    }
    crate::auth::normalize_htu(&format!("{scheme}://{host}{clean_path}"))
}

pub(super) async fn handle_ws_auth_login(
    state: &Arc<AppState>,
    peer: &str,
    params: &Value,
    expected_htu: Option<&str>,
) -> Result<(Vec<String>, String), (&'static str, &'static str, &'static str)> {
    let token = params.get("token").and_then(Value::as_str).unwrap_or("");
    let proof = params.get("dpop").and_then(Value::as_str).unwrap_or("");
    let rate_key = peer.strip_prefix("ws:").unwrap_or(peer);
    if state.auth.is_ip_locked(rate_key) {
        return Err(("RATE_LIMITED", "too many failed auth attempts", "locked"));
    }
    let Some(expected_htu) = expected_htu else {
        state.auth.record_auth_failure(rate_key);
        return Err((
            "UNAUTHENTICATED",
            "invalid token or DPoP proof",
            "bad_credentials",
        ));
    };
    if let Some((sc, pid, Some(expected_jkt))) = state.auth.verify_token(token).await
        && !proof.is_empty()
        && let Ok(jwk) = state.auth.dpop_verify(proof, "WS", expected_htu).await
        && crate::auth::constant_time_eq(
            crate::auth::jwk_thumbprint(&jwk).as_bytes(),
            expected_jkt.as_bytes(),
        )
    {
        state.auth.record_auth_success(rate_key);
        return Ok((sc, pid));
    }
    state.auth.record_auth_failure(rate_key);
    Err((
        "UNAUTHENTICATED",
        "invalid token or DPoP proof",
        "bad_credentials",
    ))
}

pub(super) async fn handle_ws_tcp(
    state: Arc<AppState>,
    tcp: TcpStream,
    acceptor: Option<tokio_rustls::TlsAcceptor>,
    peer: SocketAddr,
    bound_addr: String,
) {
    let peer_ip = peer.ip().to_string();
    if state.auth.is_ip_locked(&peer_ip) {
        return;
    }
    let is_tls = acceptor.is_some();
    let bio = if let Some(acc) = acceptor {
        match acc.accept(tcp).await {
            Ok(tls) => BoxedIo::Tls(Box::new(tls)),
            Err(_) => return,
        }
    } else {
        BoxedIo::Plain(tcp)
    };

    let state2 = state.clone();
    let captured_host: Arc<StdMutex<Option<String>>> = Arc::new(StdMutex::new(None));
    let captured_path: Arc<StdMutex<String>> = Arc::new(StdMutex::new("/".to_string()));
    let host_slot = captured_host.clone();
    let path_slot = captured_path.clone();
    let res = tokio::time::timeout(
        Duration::from_secs(10),
        tokio_tungstenite::accept_hdr_async(
            bio,
            move |req: &tokio_tungstenite::tungstenite::handshake::server::Request,
                  resp: tokio_tungstenite::tungstenite::handshake::server::Response| {
                if let Some(h) = req
                    .headers()
                    .get("host")
                    .and_then(|v| v.to_str().ok())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    *host_slot.lock() = Some(h.to_string());
                }
                let p = req.uri().path();
                if !p.is_empty() {
                    *path_slot.lock() = p.to_string();
                }
                Ok(resp)
            },
        ),
    )
    .await;

    let Ok(Ok(ws)) = res else { return };

    let host_hdr = captured_host.lock().clone();
    let req_path = captured_path.lock().clone();
    let expected_htu = derive_expected_htu(
        state2.config.public_base_url.as_deref(),
        is_tls,
        host_hdr.as_deref(),
        &bound_addr,
        &req_path,
    );

    // Authenticate after HTTP upgrade via first message (keeps single universal ACP/WS wire) OR header pre-check:
    // For stronger security we require headers OR immediate first-message auth within 5s; run session with unauthenticated until auth RPC:
    let (w, r) = ws.split();
    run_session_with_mode(
        state2,
        WsR { r },
        WsW { w },
        vec![],
        false,
        "pending-auth".into(),
        format!("ws:{}", peer_ip),
        true,
        expected_htu,
    )
    .await;
}
