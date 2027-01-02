use super::*;

pub(super) async fn run_session<R: WireRead + 'static, W: WireWrite + 'static>(
    state: Arc<AppState>,
    r: R,
    w: W,
    scopes: Vec<String>,
    full: bool,
    principal: String,
    peer: String,
) {
    run_session_with_mode(state, r, w, scopes, full, principal, peer, false, None).await;
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_session_with_mode<R: WireRead + 'static, W: WireWrite + 'static>(
    state: Arc<AppState>,
    mut r: R,
    mut w: W,
    mut scopes: Vec<String>,
    mut full: bool,
    mut principal: String,
    peer: String,
    require_auth_first: bool,
    expected_htu: Option<String>,
) {
    if *state.shutdown_tx.borrow() {
        return;
    }

    let (rpc_tx, mut rpc_rx) = mpsc::channel::<Value>(SESSION_RPC_QUEUE_CAP);
    let (push_tx, mut push_rx) = mpsc::channel::<Value>(SESSION_PUSH_QUEUE_CAP);
    let mut writer_task = tokio::spawn(async move {
        let mut rpc_closed = false;
        let mut push_closed = false;
        loop {
            let frame = if !rpc_closed && !push_closed {
                tokio::select! {
                    biased;
                    v = rpc_rx.recv() => match v {
                        Some(v) => v,
                        None => {
                            rpc_closed = true;
                            continue;
                        }
                    },
                    v = push_rx.recv() => match v {
                        Some(v) => v,
                        None => {
                            push_closed = true;
                            continue;
                        }
                    },
                }
            } else if !rpc_closed {
                match rpc_rx.recv().await {
                    Some(v) => v,
                    None => break,
                }
            } else if !push_closed {
                match push_rx.recv().await {
                    Some(v) => v,
                    None => break,
                }
            } else {
                break;
            };
            if w.send_value(frame).await.is_err() {
                break;
            }
        }
    });

    let client_id = state.hub.register(
        rpc_tx.clone(),
        scopes.clone(),
        principal.clone(),
        peer.clone(),
        full,
    );
    let subs: Arc<StdMutex<HashMap<String, SubSpec>>> = Arc::new(StdMutex::new(HashMap::new()));
    let (stop_tx, stop_rx) = watch::channel(false);

    // Subscription forwarder: filter-first before JSON allocation, non-blocking push_tx,
    // and coalesced SQLite catch-up when ev_rx lags or push_tx overflows.
    {
        let state_c = state.clone();
        let subs_c = subs.clone();
        let push_out = push_tx.clone();
        let mut ev_rx = state.hub.event_tx.subscribe();
        let mut hub_push_rx = state.hub.push_tx.subscribe();
        let mut stop_c = stop_rx.clone();
        tokio::spawn(async move {
            'fwd: loop {
                tokio::select! {
                    _ = crate::wait_for_true(&mut stop_c) => { break; }
                    ev_res = ev_rx.recv() => {
                        match ev_res {
                            Ok(ev) => {
                                let targets: Vec<(EventSubTarget, bool)> = {
                                    let map = subs_c.lock();
                                    map.iter()
                                        .filter(|(_, s)| {
                                            s.kind == "events"
                                                && s.task_id
                                                    .as_deref()
                                                    .map(|t| ev.task_id.as_deref() == Some(t))
                                                    .unwrap_or(true)
                                        })
                                        .map(|(k, s)| {
                                            let visible = event_visible_to_auth(
                                                &ev.kind,
                                                s.include_gates,
                                                s.include_evidence,
                                            );
                                            (
                                                EventSubTarget {
                                                    sub_key: k.clone(),
                                                    channel: s.channel.clone(),
                                                    task_filter: s.task_id.clone(),
                                                    ev_state: s.ev_state.clone(),
                                                    include_gates: s.include_gates,
                                                    include_evidence: s.include_evidence,
                                                },
                                                visible,
                                            )
                                        })
                                        .collect()
                                };
                                if targets.is_empty() {
                                    continue;
                                }
                                let data = if targets.iter().any(|(_, visible)| *visible) {
                                    Some(event_envelope_to_json(&ev))
                                } else {
                                    None
                                };
                                for (target, visible) in targets {
                                    let mut trigger_catchup = false;
                                    {
                                        let mut guard = target.ev_state.lock();
                                        let last = guard.last_seq;
                                        if !visible {
                                            if guard.pending.is_none() && ev.seq > last {
                                                guard.last_seq = ev.seq;
                                            }
                                            continue;
                                        }
                                        let ev_json = data
                                            .as_ref()
                                            .expect("visible target ensures serialized event");
                                        if let Some(ref mut pending) = guard.pending {
                                            if ev.seq > last {
                                                if pending.len() < MAX_PENDING_EVENTS_BUFFER {
                                                    pending.push((ev.seq, ev_json.clone()));
                                                } else {
                                                    pending.clear();
                                                    guard.needs_catchup = true;
                                                }
                                            }
                                        } else if ev.seq > last {
                                            let frame = crate::ndjson::notification(
                                                &target.channel,
                                                ev_json.clone(),
                                            );
                                            match push_out.try_send(frame) {
                                                Ok(()) => {
                                                    guard.last_seq = ev.seq;
                                                }
                                                Err(TrySendError::Full(_)) => {
                                                    guard.pending = Some(Vec::new());
                                                    guard.needs_catchup = true;
                                                    if !guard.catchup_running {
                                                        guard.catchup_running = true;
                                                        trigger_catchup = true;
                                                    }
                                                }
                                                Err(TrySendError::Closed(_)) => {
                                                    break 'fwd;
                                                }
                                            }
                                        }
                                    }
                                    if trigger_catchup {
                                        spawn_events_catchup(
                                            state_c.clone(),
                                            subs_c.clone(),
                                            target,
                                            push_out.clone(),
                                            stop_c.clone(),
                                        );
                                    }
                                }
                            }
                            Err(RecvError::Lagged(_)) => {
                                let event_subs: Vec<EventSubTarget> = {
                                    let map = subs_c.lock();
                                    map.iter()
                                        .filter(|(_, s)| s.kind == "events")
                                        .map(|(k, s)| EventSubTarget {
                                            sub_key: k.clone(),
                                            channel: s.channel.clone(),
                                            task_filter: s.task_id.clone(),
                                            ev_state: s.ev_state.clone(),
                                            include_gates: s.include_gates,
                                            include_evidence: s.include_evidence,
                                        })
                                        .collect()
                                };
                                for target in event_subs {
                                    let trigger_catchup = {
                                        let mut guard = target.ev_state.lock();
                                        if guard.pending.is_none() {
                                            guard.pending = Some(Vec::new());
                                        }
                                        guard.needs_catchup = true;
                                        if !guard.catchup_running {
                                            guard.catchup_running = true;
                                            true
                                        } else {
                                            false
                                        }
                                    };
                                    if trigger_catchup {
                                        spawn_events_catchup(
                                            state_c.clone(),
                                            subs_c.clone(),
                                            target,
                                            push_out.clone(),
                                            stop_c.clone(),
                                        );
                                    }
                                }
                            }
                            Err(RecvError::Closed) => break 'fwd,
                        }
                    }
                    push_res = hub_push_rx.recv() => {
                        match push_res {
                            Ok(push_item) => {
                                let (topic, raw_data) = push_item.as_ref();
                                let channels: Vec<String> = {
                                    let map = subs_c.lock();
                                    map.values()
                                        .filter(|s| {
                                            s.kind == "topic"
                                                && (s.topic == *topic || s.topic == "*")
                                        })
                                        .map(|s| s.channel.clone())
                                        .collect()
                                };
                                if channels.is_empty() {
                                    continue;
                                }
                                let mut data = raw_data.clone();
                                if let Some(obj) = data.as_object_mut() {
                                    obj.entry("_topic".to_string())
                                        .or_insert_with(|| Value::String(topic.clone()));
                                }
                                for ch in channels {
                                    if let Err(TrySendError::Closed(_)) =
                                        push_out.try_send(crate::ndjson::notification(&ch, data.clone()))
                                    {
                                        break 'fwd;
                                    }
                                }
                            }
                            Err(RecvError::Lagged(_)) => continue,
                            Err(RecvError::Closed) => break 'fwd,
                        }
                    }
                }
            }
        });
    }

    let mut authed_ok = !require_auth_first;
    if !require_auth_first {
        authed_ok = true;
    }

    loop {
        tokio::select! {
            _ = stop_rx_changed_or_shutdown(&state) => {
                break;
            }
            incoming = r.recv_value() => {
                let Ok(Some(val)) = incoming else { break };
                let id = val.get("id").cloned().unwrap_or(Value::Null);
                let method = val.get("method").or_else(|| val.get("cmd")).and_then(Value::as_str).unwrap_or("").to_string();
                let params = val.get("params").or_else(|| val.get("data")).cloned().unwrap_or_else(|| json!({}));

                if method == "auth.login" || method == "auth.dpopLogin" {
                    // Header-less first-message token login over WS: server-derived expected_htu and JWK-bound DPoP proof required
                    match handle_ws_auth_login(&state, &peer, &params, expected_htu.as_deref()).await
                    {
                        Ok((sc, pid)) => {
                            scopes = sc;
                            full = false;
                            principal = pid;
                            authed_ok = true;
                            let _ = rpc_tx
                                .send(response_ok(
                                    &id,
                                    json!({ "ok": true, "principalId": principal, "scopes": scopes }),
                                ))
                                .await;
                        }
                        Err((code, msg, reason)) => {
                            let _ = rpc_tx
                                .send(response_err(&id, code, msg, Some(reason), false))
                                .await;
                        }
                    }
                    continue;
                }

                if require_auth_first && !authed_ok {
                    let _ = rpc_tx.send(response_err(&id, "UNAUTHENTICATED", "authenticate via auth.login first", Some("login_required"), false)).await;
                    continue;
                }

                // Bridge-local methods handled natively (always scoped by caller's real ConnAuth).
                // Spawn bridge.subscribe onto a background task so snapshots and SQLite replay
                // never block subsequent RPCs on this connection.
                if method == "bridge.subscribe" {
                    let st_c = state.clone();
                    let subs_c = subs.clone();
                    let rpc_c = rpc_tx.clone();
                    let push_c = push_tx.clone();
                    let mut stop_c = stop_rx.clone();
                    let caller_auth = ConnAuth {
                        scopes: scopes.clone(),
                        full,
                        principal: principal.clone(),
                        peer: peer.clone(),
                    };
                    tokio::spawn(async move {
                        let res = BridgeSubscriptionCoordinator::handle_bridge_local(
                            &st_c,
                            &subs_c,
                            &push_c,
                            &mut stop_c,
                            &method,
                            params,
                            &caller_auth,
                        )
                        .await;
                        let frame = match res {
                            Ok(v) => response_ok(&id, v),
                            Err(e) => response_err_rpc(&id, &e),
                        };
                        let _ = send_cancellable(&rpc_c, frame, &mut stop_c).await;
                    });
                    continue;
                }

                if method.starts_with("bridge.") || method == "subscription.unsubscribe" || method == "rpc.unsubscribe" || method == "unsubscribe" {
                    let caller_auth = ConnAuth { scopes: scopes.clone(), full, principal: principal.clone(), peer: peer.clone() };
                    let mut stop_c = stop_rx.clone();
                    let res = BridgeSubscriptionCoordinator::handle_bridge_local(&state, &subs, &push_tx, &mut stop_c, &method, params, &caller_auth).await;
                    match res {
                        Ok(v) => { let _ = rpc_tx.send(response_ok(&id, v)).await; }
                        Err(e) => { let _ = rpc_tx.send(response_err_rpc(&id, &e)).await; }
                    }
                    continue;
                }

                if method.ends_with(".subscribe") && method != "events.subscribe" {
                    // Generic topic or RPC subscription handled natively in a background task
                    // so initial snapshot / SQLite replay never stalls the receive loop.
                    let st_c = state.clone();
                    let subs_c = subs.clone();
                    let rpc_c = rpc_tx.clone();
                    let push_c = push_tx.clone();
                    let mut stop_c = stop_rx.clone();
                    let caller_auth = ConnAuth {
                        scopes: scopes.clone(),
                        full,
                        principal: principal.clone(),
                        peer: peer.clone(),
                    };
                    tokio::spawn(async move {
                        let res = BridgeSubscriptionCoordinator::handle_generic_subscribe(
                            &st_c,
                            &subs_c,
                            &id,
                            method.as_str(),
                            params,
                            &push_c,
                            &mut stop_c,
                            &caller_auth,
                        )
                        .await;
                        let frame = match res {
                            Ok(v) => response_ok(&id, v),
                            Err(e) => response_err_rpc(&id, &e),
                        };
                        let _ = send_cancellable(&rpc_c, frame, &mut stop_c).await;
                    });
                    continue;
                }

                let st_c = state.clone();
                let rpc_c = rpc_tx.clone();
                let scopes_c = scopes.clone();
                let principal_c = principal.clone();
                let peer_c = peer.clone();
                tokio::spawn(async move {
                    let auth = ConnAuth { scopes: scopes_c, full, principal: principal_c, peer: peer_c };
                    match invoke_method(&st_c, &method, params, &auth).await {
                        Ok(v) => { let _ = rpc_c.send(response_ok(&id, v)).await; }
                        Err(e) => { let _ = rpc_c.send(response_err_rpc(&id, &e)).await; }
                    }
                });
            }
        }
    }

    let _ = stop_tx.send(true);
    state.hub.unregister(client_id);
    drop(rpc_tx);
    drop(push_tx);
    let _ = tokio::time::timeout(Duration::from_secs(2), &mut writer_task).await;
    writer_task.abort();
}

async fn stop_rx_changed_or_shutdown(state: &Arc<AppState>) {
    let mut rx = state.shutdown_tx.subscribe();
    let _ = rx.wait_for(|&v| v).await;
}

struct EventSubTarget {
    sub_key: String,
    channel: String,
    task_filter: Option<String>,
    ev_state: Arc<StdMutex<EventSubState>>,
    include_gates: bool,
    include_evidence: bool,
}

fn spawn_events_catchup(
    state: Arc<AppState>,
    subs: Arc<StdMutex<HashMap<String, SubSpec>>>,
    target: EventSubTarget,
    push_tx: mpsc::Sender<Value>,
    mut stop_rx: watch::Receiver<bool>,
) {
    tokio::spawn(async move {
        let res = BridgeSubscriptionCoordinator::run_events_catchup_loop(
            &state,
            Some((&subs, &target.sub_key)),
            &target.task_filter,
            &target.ev_state,
            &target.channel,
            &push_tx,
            &mut stop_rx,
            target.include_gates,
            target.include_evidence,
        )
        .await;
        if res.is_err() {
            let mut guard = target.ev_state.lock();
            guard.catchup_running = false;
            guard.needs_catchup = false;
        }
    });
}
