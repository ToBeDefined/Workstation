use super::super::app_err_from_rpc;
use crate::AppState;
use std::sync::Arc;
use workstation_application::{BoxFuture, GateInfo, GateResolveInput};
use workstation_protocol::{GateRecord, GateResolveRequest};

pub(super) fn get_gate(
    state: &Arc<AppState>,
    gate_id: &str,
) -> BoxFuture<'static, Option<GateInfo>> {
    let state = state.clone();
    let gid = gate_id.to_string();
    Box::pin(async move {
        let g = state.store.get_gate(&gid).await.map_err(app_err_from_rpc)?;
        Ok(g.map(|g| GateInfo {
            id: g.id,
            kind: g.kind,
            status: g.status,
            risk_class: g.risk_class,
            is_secret: g.is_secret,
            prefill: g.prefill,
        }))
    })
}

pub(super) fn resolve_gate_with_transition(
    state: &Arc<AppState>,
    req: &GateResolveInput,
) -> BoxFuture<'static, (GateRecord, bool)> {
    let state = state.clone();
    let rpc_req = GateResolveRequest {
        gate_id: req.gate_id.clone(),
        choice: req.choice.clone(),
        note: req.note.clone(),
        expected_revision: req.expected_revision,
        idempotency_key: req.idempotency_key.clone(),
        action_digest: req.action_digest.clone(),
    };
    Box::pin(async move {
        state
            .store
            .resolve_gate_with_transition(&rpc_req)
            .await
            .map_err(app_err_from_rpc)
    })
}

pub(super) fn handle_gate_resolved_followup(
    state: &Arc<AppState>,
    gate: GateRecord,
    transitioned: bool,
) -> BoxFuture<'static, ()> {
    let state = state.clone();
    Box::pin(async move {
        if transitioned {
            state
                .supervisor
                .handle_gate_resolved_followup(&state, &gate)
                .await;
        } else {
            state.supervisor.notify_gate_resolved(gate);
        }
        Ok(())
    })
}
