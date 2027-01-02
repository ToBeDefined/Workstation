use super::super::app_err_from_rpc;
use crate::AppState;
use crate::types::*;
use std::sync::Arc;
use workstation_application::BoxFuture;

pub(super) fn recent_events_page<'a>(
    state: &'a Arc<AppState>,
    task_id: Option<String>,
    before: Option<i64>,
    limit: i64,
) -> BoxFuture<'a, (Vec<EventEnvelope>, bool)> {
    Box::pin(async move { Ok(state.store.recent_events_page(task_id, before, limit).await) })
}

pub(super) fn events_after_page<'a>(
    state: &'a Arc<AppState>,
    task_id: Option<String>,
    after: i64,
    limit: i64,
) -> BoxFuture<'a, (Vec<EventEnvelope>, bool)> {
    Box::pin(async move {
        state
            .store
            .events_after_page(task_id, after, limit)
            .await
            .map_err(app_err_from_rpc)
    })
}

pub(super) fn events_after<'a>(
    state: &'a Arc<AppState>,
    task_id: Option<String>,
    after: i64,
    limit: i64,
) -> BoxFuture<'a, Vec<EventEnvelope>> {
    Box::pin(async move {
        state
            .store
            .events_after(task_id, after, limit)
            .await
            .map_err(app_err_from_rpc)
    })
}
