use super::Store;
use crate::types::*;

impl Store {
    pub async fn insert_checkpoint(&self, cp: &CheckpointRecord) -> RpcResult<CheckpointRecord> {
        self.repos
            .checkpoints
            .insert_checkpoint(cp.clone())
            .await
            .map_err(RpcError::from)
    }

    pub async fn list_checkpoints(
        &self,
        task_id: &str,
        limit: i64,
    ) -> RpcResult<Vec<CheckpointRecord>> {
        self.repos
            .checkpoints
            .list_checkpoints(task_id, limit)
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn get_checkpoint(
        &self,
        checkpoint_id: &str,
    ) -> RpcResult<Option<CheckpointRecord>> {
        self.repos
            .checkpoints
            .get_checkpoint(checkpoint_id)
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn prune_old_checkpoints(
        &self,
        task_id: &str,
        keep: usize,
    ) -> RpcResult<Vec<CheckpointRecord>> {
        self.repos
            .checkpoints
            .prune_old_checkpoints(task_id, keep)
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn delete_task_checkpoints(
        &self,
        task_id: &str,
    ) -> RpcResult<Vec<CheckpointRecord>> {
        self.repos
            .checkpoints
            .delete_task_checkpoints(task_id)
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn record_workspace_rewound(
        &self,
        task_id: &str,
        cp: &CheckpointRecord,
        restored_tree_hash: &str,
        removed_files: &[String],
    ) -> RpcResult<TaskRecord> {
        self.repos
            .checkpoints
            .record_workspace_rewound(
                task_id,
                cp.clone(),
                restored_tree_hash,
                removed_files.to_vec(),
            )
            .await
            .map_err(RpcError::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{test_launch_req, test_store};
    use serde_json::json;

    fn make_cp(id: &str, task_id: &str, attempt: i64, created_at: i64) -> CheckpointRecord {
        CheckpointRecord {
            id: id.into(),
            task_id: task_id.into(),
            run_id: format!("run-{attempt}"),
            attempt,
            tree_oid: format!("oid-{id}"),
            tree_hash: format!("hash-{id}"),
            ref_name: format!("refs/workstation/{id}"),
            created_at,
        }
    }

    #[tokio::test]
    async fn checkpoint_crud_prune_delete_and_rewind_update_task() {
        let (dir, store) = test_store().await;
        let (task, _) = store
            .create_task(&test_launch_req("cp test", dir.path()), "autonomy")
            .await
            .unwrap();
        store
            .transition_task_status_with_patch(
                &task.id,
                workstation_domain::TaskStatus::Stagnated,
                json!({ "repeatFailCount": 3, "failureSig": "sig-1" }),
                None,
            )
            .await
            .unwrap();

        let cp1 = make_cp("cp-1", &task.id, 1, 1000);
        let cp2 = make_cp("cp-2", &task.id, 2, 2000);
        let cp3 = make_cp("cp-3", &task.id, 3, 3000);
        store.insert_checkpoint(&cp1).await.unwrap();
        store.insert_checkpoint(&cp2).await.unwrap();
        store.insert_checkpoint(&cp3).await.unwrap();

        let fetched = store.get_checkpoint("cp-2").await.unwrap().unwrap();
        assert_eq!(fetched.tree_oid, "oid-cp-2");

        let listed = store.list_checkpoints(&task.id, 10).await.unwrap();
        assert_eq!(
            listed.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            vec!["cp-3", "cp-2", "cp-1"]
        );

        let pruned = store.prune_old_checkpoints(&task.id, 2).await.unwrap();
        assert_eq!(pruned.len(), 1);
        assert_eq!(pruned[0].id, "cp-1");
        assert!(store.get_checkpoint("cp-1").await.unwrap().is_none());

        let rewound = store
            .record_workspace_rewound(&task.id, &cp2, "restored-hash", &["extra.txt".into()])
            .await
            .unwrap();
        assert_eq!(rewound.status, "ready");
        assert_eq!(rewound.repeat_fail_count, 0);
        assert!(rewound.failure_sig.is_empty());

        let deleted = store.delete_task_checkpoints(&task.id).await.unwrap();
        assert_eq!(deleted.len(), 2);
        assert!(
            store
                .list_checkpoints(&task.id, 10)
                .await
                .unwrap()
                .is_empty()
        );
    }
}
