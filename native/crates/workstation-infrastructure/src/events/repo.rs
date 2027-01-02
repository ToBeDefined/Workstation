use super::queries::{events_after_page_conn, last_agent_message_conn, recent_events_page_conn};
use super::search::search_tasks_and_events_conn;
use crate::db::Db;
use crate::util::map_repo_anyhow;
use std::sync::Arc;
use workstation_application::{BoxFuture, EventBroadcaster, EventRepository, OutboxEvent};
use workstation_protocol::{EventEnvelope, TaskSearchResponse};

pub struct SqliteEventRepo {
    pub db: Db,
    uow: Arc<crate::SqliteUnitOfWork>,
}

impl SqliteEventRepo {
    pub fn new(db: Db, bus: Arc<dyn EventBroadcaster>) -> Arc<Self> {
        Self::with_uow(crate::SqliteUnitOfWork::new(db, bus))
    }

    pub(crate) fn with_uow(uow: Arc<crate::SqliteUnitOfWork>) -> Arc<Self> {
        Arc::new(Self {
            db: uow.db.clone(),
            uow,
        })
    }
}

impl EventRepository for SqliteEventRepo {
    fn append_events_batch(
        &self,
        events: Vec<OutboxEvent>,
        broadcast: bool,
    ) -> BoxFuture<'_, Vec<EventEnvelope>> {
        if events.is_empty() {
            return Box::pin(async { Ok(Vec::new()) });
        }
        let commit = self.uow.commit_outbox(broadcast, move |_, outbox| {
            *outbox = events;
            Ok(())
        });
        Box::pin(async move {
            commit
                .await
                .map(|(_, envelopes)| envelopes)
                .map_err(map_repo_anyhow)
        })
    }

    fn events_after_page(
        &self,
        task_id: Option<String>,
        after_seq: i64,
        limit: i64,
    ) -> BoxFuture<'_, (Vec<EventEnvelope>, bool)> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| {
                Ok(events_after_page_conn(
                    conn,
                    task_id.as_deref(),
                    after_seq,
                    limit,
                )?)
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn recent_events_page(
        &self,
        task_id: Option<String>,
        before_seq: Option<i64>,
        limit: i64,
    ) -> BoxFuture<'_, (Vec<EventEnvelope>, bool)> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| {
                Ok(recent_events_page_conn(
                    conn,
                    task_id.as_deref(),
                    before_seq,
                    limit,
                )?)
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn last_agent_message(&self, task_id: &str) -> BoxFuture<'_, Option<String>> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            db.read(move |conn| Ok(last_agent_message_conn(conn, &tid)?))
                .await
                .map_err(map_repo_anyhow)
        })
    }

    fn search_tasks_and_events(
        &self,
        query: String,
        limit: Option<i64>,
        include_gates: bool,
        include_evidence: bool,
    ) -> BoxFuture<'_, TaskSearchResponse> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| {
                Ok(search_tasks_and_events_conn(
                    conn,
                    &query,
                    limit,
                    include_gates,
                    include_evidence,
                )?)
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }
}
