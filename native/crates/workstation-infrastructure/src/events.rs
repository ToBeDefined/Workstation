mod fts;
mod queries;
mod repo;
mod search;

pub use fts::{
    backfill_events_fts_conn, extract_searchable_event_text, index_event_fts_tx,
    sanitize_fts5_query,
};
pub use queries::{
    event_from_row, events_after_page_conn, last_agent_message_conn, recent_events_page_conn,
};
pub use repo::SqliteEventRepo;
pub use search::{clamp_search_limit, search_tasks_and_events_conn};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::outbox::emit_event_tx;
    use serde_json::json;

    #[tokio::test]
    async fn event_pagination_and_last_agent_message_work() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("events.db")).await.unwrap();
        db.run(|conn| {
            conn.execute(
                "INSERT INTO tasks(id, title, objective, status, mode, driver_kind, cwd, effective_cwd, workspace_mode, isolation_mode, autonomy_profile, created_at, updated_at) \
                 VALUES ('t1', 't', 'obj', 'running', 'autonomy', 'omp-rpc', '/tmp', '/tmp', 'shared', 'none', 'A2', 100, 100)",
                [],
            )?;
            let tx = conn.transaction()?;
            for i in 1..=5 {
                emit_event_tx(
                    &tx,
                    Some("t1"),
                    None,
                    "agent_message",
                    json!({ "text": format!("m{i}") }),
                )?;
            }
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();

        let (page, has_more, last) = db
            .read(|conn| {
                let (p, more) = recent_events_page_conn(conn, Some("t1"), None, 3)?;
                let last = last_agent_message_conn(conn, "t1")?;
                Ok((p, more, last))
            })
            .await
            .unwrap();
        assert_eq!(page.len(), 3);
        assert!(has_more);
        assert_eq!(page[0].payload["text"], "m3");
        assert_eq!(page[2].payload["text"], "m5");
        assert_eq!(last.as_deref(), Some("m5"));
    }

    #[tokio::test]
    async fn events_fts_after_delete_trigger_removes_deleted_event() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("fts_delete.db")).await.unwrap();
        let seq_to_delete = db
            .run(|conn| {
                conn.execute(
                    "INSERT INTO tasks(id, title, objective, status, mode, driver_kind, cwd, effective_cwd, workspace_mode, isolation_mode, autonomy_profile, created_at, updated_at) \
                     VALUES ('t_del', 'Delete FTS task', 'obj', 'running', 'autonomy', 'omp-rpc', '/tmp', '/tmp', 'shared', 'none', 'A2', 100, 100)",
                    [],
                )?;
                let tx = conn.transaction()?;
                let ev = emit_event_tx(
                    &tx,
                    Some("t_del"),
                    None,
                    "agent_message",
                    json!({ "text": "ECONNREFUSED unique delete trigger needle" }),
                )?;
                tx.commit()?;
                Ok(ev.seq)
            })
            .await
            .unwrap();

        let before = db
            .read(|conn| {
                Ok(search_tasks_and_events_conn(
                    conn,
                    "ECONNREFUSED",
                    Some(20),
                    true,
                    true,
                )?)
            })
            .await
            .unwrap();
        assert_eq!(before.events.len(), 1);
        assert_eq!(before.events[0].seq, seq_to_delete);

        db.run(move |conn| {
            conn.execute("DELETE FROM events WHERE seq = ?1", [seq_to_delete])?;
            Ok(())
        })
        .await
        .unwrap();

        let after = db
            .read(|conn| {
                Ok(search_tasks_and_events_conn(
                    conn,
                    "ECONNREFUSED",
                    Some(20),
                    true,
                    true,
                )?)
            })
            .await
            .unwrap();
        assert!(
            after.events.is_empty(),
            "AFTER DELETE trigger must remove deleted event from events_fts"
        );
    }
}
