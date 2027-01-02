use super::{BridgeSubscriptionCoordinator, SubMap, send_cancellable};
use crate::AppState;
use crate::server::security::event_visibility_flags;
use crate::server::transport::{EventSubState, SubSpec};
use crate::server::{ConnAuth, actor_from_auth, invoke_method, need_scope};
use crate::types::{RpcError, RpcResult, new_id};
use parking_lot::Mutex as StdMutex;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::{mpsc, watch};

struct EventSubActivation<'a> {
    sub_key: &'a str,
    channel: &'a str,
    task_filter: &'a Option<String>,
    ev_state: &'a Arc<StdMutex<EventSubState>>,
    out_tx: &'a mpsc::Sender<Value>,
    include_gates: bool,
    include_evidence: bool,
}

impl BridgeSubscriptionCoordinator {
    pub(super) async fn subscribe(
        state: &Arc<AppState>,
        subs: &SubMap,
        out_tx: &mpsc::Sender<Value>,
        stop_rx: &mut watch::Receiver<bool>,
        params: Value,
        auth: &ConnAuth,
    ) -> RpcResult<Value> {
        let channel = params
            .get("channel")
            .and_then(Value::as_str)
            .map(|s| s.to_string())
            .unwrap_or_else(|| new_id("sub"));
        let core_method = params
            .get("method")
            .or_else(|| params.get("subscribeMethod"))
            .and_then(Value::as_str)
            .unwrap_or("events.subscribe");
        if core_method.starts_with("bridge.") {
            return Err(RpcError::invalid("cannot subscribe to bridge-local method"));
        }
        if core_method.ends_with(".subscribe") && core_method != "events.subscribe" {
            return Err(RpcError::forbidden(
                "bridge.subscribe cannot wrap another .subscribe method",
            ));
        }
        let base_params = params
            .get("params")
            .or_else(|| params.get("subscribeParams"))
            .cloned()
            .unwrap_or_else(|| json!({}));
        let sub_key = params
            .get("subscriptionId")
            .and_then(Value::as_str)
            .map(|s| s.to_string())
            .unwrap_or_else(|| channel.clone());
        let after_seq = params
            .get("afterSeq")
            .and_then(Value::as_i64)
            .unwrap_or_else(|| {
                base_params
                    .get("afterSeq")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
            });

        // Authorize core_method before running snapshotMethod or registering any subscription (fail-closed).
        let topic_f = if core_method == "events.subscribe" {
            need_scope(auth, "task:read")?;
            None
        } else {
            need_scope(auth, "local:read")?;
            let topic = base_params
                .get("topic")
                .and_then(Value::as_str)
                .unwrap_or(&channel)
                .to_string();
            if !auth.full {
                if topic == "*" {
                    return Err(RpcError::forbidden(
                        "wildcard topic subscription is not allowed on remote bridge.subscribe",
                    )
                    .with_reason("local_only"));
                }
                return Err(RpcError::forbidden(
                    "custom topic bridge.subscribe is only allowed on local UDS",
                )
                .with_reason("local_only"));
            }
            Some(topic)
        };

        let snap_method = params
            .get("snapshotMethod")
            .and_then(Value::as_str)
            .map(|s| s.to_string());
        let snap_params = params
            .get("snapshotParams")
            .cloned()
            .unwrap_or_else(|| json!({}));
        if let Some(sm) = snap_method {
            if sm.starts_with("bridge.") {
                return Err(RpcError::invalid(
                    "snapshotMethod cannot be a bridge-local method",
                ));
            }
            // Invoke with the caller's real identity/scopes; failures are fail-closed (never leak cross-scope snapshots).
            let snap = invoke_method(state, &sm, snap_params, auth).await?;
            let wrapped = json!({ "kind": "snapshot", "afterSeq": after_seq, "snapshot": snap });
            let _ = send_cancellable(
                out_tx,
                crate::ndjson::notification(&channel, wrapped),
                stop_rx,
            )
            .await;
        }

        let (include_gates, include_evidence) = event_visibility_flags(auth);
        let ev_state = EventSubState::new_buffering(after_seq);
        if core_method == "events.subscribe" {
            let task_filter = base_params
                .get("taskId")
                .and_then(Value::as_str)
                .map(|s| s.to_string());
            Self::activate_event_subscription(
                state,
                subs,
                EventSubActivation {
                    sub_key: &sub_key,
                    channel: &channel,
                    task_filter: &task_filter,
                    ev_state: &ev_state,
                    out_tx,
                    include_gates,
                    include_evidence,
                },
                stop_rx,
            )
            .await?;
            Ok(
                json!({ "ok": true, "subscriptionId": sub_key, "channel": channel, "subscribed": true }),
            )
        } else {
            let topic_f = topic_f.unwrap_or_else(|| channel.clone());
            let ack = invoke_method(state, core_method, base_params, auth).await?;
            subs.lock().insert(
                sub_key.clone(),
                SubSpec {
                    channel: channel.clone(),
                    kind: "topic".into(),
                    topic: topic_f,
                    task_id: None,
                    ev_state: EventSubState::new_inactive(),
                    include_gates,
                    include_evidence,
                },
            );
            Ok(json!({ "ok": true, "subscriptionId": sub_key, "channel": channel, "handle": ack }))
        }
    }

    pub(super) fn unsubscribe(subs: &SubMap, params: &Value) -> Value {
        let target = params
            .get("subscriptionId")
            .or_else(|| params.get("channel"))
            .or_else(|| params.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let mut map = subs.lock();
        let key_opt = if map.contains_key(target) {
            Some(target.to_string())
        } else {
            map.iter()
                .find(|(_, s)| s.channel == target)
                .map(|(k, _)| k.clone())
        };
        if let Some(k) = key_opt {
            map.remove(&k);
            json!({ "ok": true, "unsubscribed": true, "subscriptionId": target })
        } else {
            json!({ "ok": true, "unsubscribed": false })
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::server) async fn handle_generic_subscribe(
        state: &Arc<AppState>,
        subs: &SubMap,
        _req_id: &Value,
        method: &str,
        mut params: Value,
        out_tx: &mpsc::Sender<Value>,
        stop_rx: &mut watch::Receiver<bool>,
        auth: &ConnAuth,
    ) -> RpcResult<Value> {
        need_scope(auth, "task:read")?;
        let (include_gates, include_evidence) = event_visibility_flags(auth);
        if method == "live.subscribe" || method == "overview.subscribe" {
            let channel = params
                .get("channel")
                .and_then(Value::as_str)
                .unwrap_or("overview")
                .to_string();
            let topic = if method == "overview.subscribe" {
                "overview".to_string()
            } else {
                params
                    .get("topic")
                    .and_then(Value::as_str)
                    .unwrap_or("overview")
                    .to_string()
            };
            let sub_id = new_id("sub");
            subs.lock().insert(
                sub_id.clone(),
                SubSpec {
                    channel: channel.clone(),
                    kind: "topic".into(),
                    topic: topic.clone(),
                    task_id: None,
                    ev_state: EventSubState::new_inactive(),
                    include_gates,
                    include_evidence,
                },
            );
            if topic == "overview" {
                let actor = actor_from_auth(auth);
                let snap = crate::app_runtime::RequestPorts::new(state)
                    .system()
                    .overview(100, json!({}), &actor)
                    .await
                    .map_err(RpcError::from)?;
                let _ =
                    send_cancellable(out_tx, crate::ndjson::notification(&channel, snap), stop_rx)
                        .await;
            }
            return Ok(json!({ "subscriptionId": sub_id, "subscribed": true, "channel": channel }));
        }
        if params.get("channel").is_none() {
            params
                .as_object_mut()
                .map(|m| m.insert("channel".into(), Value::String("events".into())));
        }
        let sub_id = params
            .get("subscriptionId")
            .and_then(Value::as_str)
            .map(|s| s.to_string())
            .unwrap_or_else(|| new_id("sub"));
        let channel = params
            .get("channel")
            .and_then(Value::as_str)
            .unwrap_or("events")
            .to_string();
        let task_id = params
            .get("taskId")
            .and_then(Value::as_str)
            .map(|s| s.to_string());
        let after = params.get("afterSeq").and_then(Value::as_i64).unwrap_or(0);
        let ev_state = EventSubState::new_buffering(after);
        Self::activate_event_subscription(
            state,
            subs,
            EventSubActivation {
                sub_key: &sub_id,
                channel: &channel,
                task_filter: &task_id,
                ev_state: &ev_state,
                out_tx,
                include_gates,
                include_evidence,
            },
            stop_rx,
        )
        .await?;
        Ok(json!({ "subscriptionId": sub_id, "subscribed": true }))
    }

    async fn activate_event_subscription(
        state: &Arc<AppState>,
        subs: &SubMap,
        act: EventSubActivation<'_>,
        stop_rx: &mut watch::Receiver<bool>,
    ) -> RpcResult<()> {
        // 1) Catch up bulk historical backlog before registering in `subs`.
        Self::replay_events_catchup(
            state,
            None,
            act.task_filter,
            act.ev_state,
            act.channel,
            act.out_tx,
            stop_rx,
            act.include_gates,
            act.include_evidence,
        )
        .await?;
        // 2) Register subscription in buffering mode so the live forwarder captures newly
        //    broadcast events without advancing `last_seq` past un-replayed DB rows.
        subs.lock().insert(
            act.sub_key.to_string(),
            SubSpec {
                channel: act.channel.to_string(),
                kind: "events".into(),
                topic: "events".into(),
                task_id: act.task_filter.clone(),
                ev_state: act.ev_state.clone(),
                include_gates: act.include_gates,
                include_evidence: act.include_evidence,
            },
        );
        // 3) Replay any events committed between steps 1 and 2, then drain buffered live events and switch to live mode.
        let handoff_res = Self::run_events_catchup_loop(
            state,
            Some((subs, act.sub_key)),
            act.task_filter,
            act.ev_state,
            act.channel,
            act.out_tx,
            stop_rx,
            act.include_gates,
            act.include_evidence,
        )
        .await;
        if let Err(e) = handoff_res {
            subs.lock().remove(act.sub_key);
            return Err(e);
        }
        Ok(())
    }
}
