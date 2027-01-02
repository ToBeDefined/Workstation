mod queries;
mod repo;
mod specs;

pub use queries::{
    WorkflowTaskSpecsRow, child_runtime_map_conn, get_workflow_graph_version_conn,
    get_workflow_spec_conn, get_workflow_task_specs_conn, list_child_open_gates_conn,
    list_mobile_runs_conn, list_wfn_conn,
};
pub use repo::SqliteWorkflowRepo;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::tasks::SqliteTaskRepo;
    use rusqlite::{OptionalExtension, params};
    use serde_json::json;
    use std::sync::Arc;
    use std::sync::Mutex;
    use workstation_application::TaskRepository;
    use workstation_application::{EventBroadcaster, WorkflowRepository};
    use workstation_protocol::{EventEnvelope, LaunchRequest};

    #[derive(Default)]
    struct CaptureBus(Mutex<Vec<EventEnvelope>>);

    impl EventBroadcaster for CaptureBus {
        fn broadcast(&self, event: &EventEnvelope) {
            self.0.lock().unwrap().push(event.clone());
        }
    }

    #[tokio::test]
    async fn complete_workflow_node_ok_prunes_hypotheses_to_200_and_emits_two_events() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("wf.db")).await.unwrap();
        let bus = Arc::new(CaptureBus::default());
        let tasks = SqliteTaskRepo::new(db.clone(), bus.clone());
        let workflows = SqliteWorkflowRepo::new(db.clone(), bus.clone());

        let req: LaunchRequest = serde_json::from_value(json!({
            "goal": "wf complete",
            "cwd": dir.path().to_string_lossy().to_string(),
        }))
        .unwrap();
        let (parent, _) = tasks.create_task(req, "workflow".into()).await.unwrap();

        workflows
            .upsert_workflow_node(
                &parent.id,
                "node_build",
                "Build",
                "agent",
                "running",
                Some("child_123".into()),
                "in progress",
                Some(2),
            )
            .await
            .unwrap();

        // Seed 205 hypotheses so completing the node triggers the 200-row pruning query.
        let pid_seed = parent.id.clone();
        db.run(move |conn| -> anyhow::Result<()> {
            for i in 0..205i64 {
                conn.execute(
                    "INSERT INTO hypotheses(id,task_id,statement,status,evidence,created_at,updated_at) VALUES (?,?,?,?,?,?,?)",
                    params![
                        format!("h_old_{:03}", i),
                        pid_seed,
                        format!("stmt {}", i),
                        "supported",
                        "ev",
                        1_000 + i,
                        1_000 + i
                    ],
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();

        bus.0.lock().unwrap().clear();
        let rows = workflows
            .complete_workflow_node_ok(
                &parent.id,
                "node_build",
                "Build",
                "agent",
                None,
                "all checks passed",
                2,
            )
            .await
            .unwrap();

        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["nodeId"], "node_build");
        assert_eq!(rows[0]["status"], "done");
        assert_eq!(rows[0]["summary"], "all checks passed");
        assert_eq!(rows[0]["childTaskId"], "child_123");

        let pid_check = parent.id.clone();
        let (hyp_count, wf_hyp_status): (i64, Option<String>) = db
            .read(move |conn| -> anyhow::Result<(i64, Option<String>)> {
                let cnt: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM hypotheses WHERE task_id = ?1",
                    params![pid_check],
                    |r| r.get(0),
                )?;
                let st: Option<String> = conn
                    .query_row(
                        "SELECT status FROM hypotheses WHERE task_id = ?1 AND id = 'wf_node_build'",
                        params![pid_check],
                        |r| r.get(0),
                    )
                    .optional()?;
                Ok((cnt, st))
            })
            .await
            .unwrap();
        assert_eq!(hyp_count, 200);
        assert_eq!(wf_hyp_status.as_deref(), Some("supported"));

        let events = bus.0.lock().unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].kind, "hypothesis_recorded");
        assert_eq!(events[0].payload["id"], "wf_node_build");
        assert_eq!(events[1].kind, "workflow_node_done");
        assert_eq!(events[1].payload["nodeId"], "node_build");
    }
}
