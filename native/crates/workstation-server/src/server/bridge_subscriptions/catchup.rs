use super::{
    BridgeSubscriptionCoordinator, SubMembership, event_envelope_to_json, send_cancellable,
};
use crate::AppState;
use crate::server::security::event_visible_to_auth;
use crate::server::transport::EventSubState;
use crate::types::{RpcError, RpcResult};
use parking_lot::Mutex as StdMutex;
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::{mpsc, watch};

impl BridgeSubscriptionCoordinator {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::server) async fn run_events_catchup_loop(
        state: &Arc<AppState>,
        membership: Option<SubMembership<'_>>,
        task_filter: &Option<String>,
        ev_state: &Arc<StdMutex<EventSubState>>,
        channel: &str,
        out_tx: &mpsc::Sender<Value>,
        stop_rx: &mut watch::Receiver<bool>,
        include_gates: bool,
        include_evidence: bool,
    ) -> RpcResult<()> {
        loop {
            if *stop_rx.borrow() {
                return Err(RpcError::internal("session stopped during catchup"));
            }
            if let Some((subs, sub_key)) = membership
                && !subs.lock().contains_key(sub_key)
            {
                return Err(RpcError::internal("subscription removed during catchup"));
            }
            {
                let mut guard = ev_state.lock();
                guard.needs_catchup = false;
            }
            Self::replay_events_catchup(
                state,
                membership,
                task_filter,
                ev_state,
                channel,
                out_tx,
                stop_rx,
                include_gates,
                include_evidence,
            )
            .await?;
            let activated = Self::drain_pending_and_activate_live(
                membership, ev_state, channel, out_tx, stop_rx,
            )
            .await?;
            if activated {
                return Ok(());
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::server) async fn replay_events_catchup(
        state: &Arc<AppState>,
        membership: Option<SubMembership<'_>>,
        task_filter: &Option<String>,
        ev_state: &Arc<StdMutex<EventSubState>>,
        channel: &str,
        out_tx: &mpsc::Sender<Value>,
        stop_rx: &mut watch::Receiver<bool>,
        include_gates: bool,
        include_evidence: bool,
    ) -> RpcResult<()> {
        loop {
            if *stop_rx.borrow() {
                return Err(RpcError::internal("session stopped during replay"));
            }
            if let Some((subs, sub_key)) = membership
                && !subs.lock().contains_key(sub_key)
            {
                return Err(RpcError::internal("subscription removed during replay"));
            }
            let from_seq = ev_state.lock().last_seq;
            let batch = crate::app_runtime::RequestPorts::new(state)
                .task_gate()
                .events_after(task_filter.clone(), from_seq, 500)
                .await
                .map_err(RpcError::from)?;
            let batch_len = batch.len();
            for ev in batch {
                let should_send = ev.seq > ev_state.lock().last_seq;
                if should_send {
                    if event_visible_to_auth(&ev.kind, include_gates, include_evidence) {
                        let frame = event_envelope_to_json(&ev);
                        if !send_cancellable(
                            out_tx,
                            crate::ndjson::notification(channel, frame),
                            stop_rx,
                        )
                        .await
                        {
                            return Err(RpcError::internal("client channel closed during replay"));
                        }
                    }
                    let mut guard = ev_state.lock();
                    if ev.seq > guard.last_seq {
                        guard.last_seq = ev.seq;
                    }
                }
            }
            if batch_len < 500 {
                break;
            }
        }
        Ok(())
    }

    /// Drains buffered live events and attempts to transition the subscription to
    /// live mode. Returns `Ok(true)` if live mode was activated, or `Ok(false)` if
    /// `needs_catchup` was set during draining and another SQLite pass is required.
    pub(in crate::server) async fn drain_pending_and_activate_live(
        membership: Option<SubMembership<'_>>,
        ev_state: &Arc<StdMutex<EventSubState>>,
        channel: &str,
        out_tx: &mpsc::Sender<Value>,
        stop_rx: &mut watch::Receiver<bool>,
    ) -> RpcResult<bool> {
        loop {
            if *stop_rx.borrow() {
                return Err(RpcError::internal("session stopped during live handoff"));
            }
            if let Some((subs, sub_key)) = membership
                && !subs.lock().contains_key(sub_key)
            {
                return Err(RpcError::internal(
                    "subscription removed during live handoff",
                ));
            }
            let mut drained = {
                let mut guard = ev_state.lock();
                if guard.needs_catchup {
                    if let Some(buf) = guard.pending.as_mut() {
                        buf.clear();
                    }
                    return Ok(false);
                }
                match guard.pending.as_mut() {
                    Some(buf) if !buf.is_empty() => std::mem::take(buf),
                    Some(_) => {
                        guard.pending = None;
                        guard.catchup_running = false;
                        return Ok(true);
                    }
                    None => {
                        guard.catchup_running = false;
                        return Ok(true);
                    }
                }
            };
            drained.sort_by_key(|(seq, _)| *seq);
            for (seq, data) in drained {
                let should_send = seq > ev_state.lock().last_seq;
                if should_send {
                    if !send_cancellable(
                        out_tx,
                        crate::ndjson::notification(channel, data),
                        stop_rx,
                    )
                    .await
                    {
                        return Err(RpcError::internal(
                            "client channel closed during live handoff",
                        ));
                    }
                    let mut guard = ev_state.lock();
                    if seq > guard.last_seq {
                        guard.last_seq = seq;
                    }
                }
            }
        }
    }
}
