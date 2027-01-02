use super::Store;
use crate::types::*;
use workstation_protocol::PoolSlotReleaseCheck;

impl Store {
    pub(crate) async fn import_pool_slots(
        &self,
        paths: Vec<String>,
        labels: Vec<String>,
        reset_cmd: Option<String>,
    ) -> RpcResult<Vec<PoolSlot>> {
        let out = self
            .repos
            .leases
            .import_pool_slots(paths, labels, reset_cmd)
            .await
            .map_err(RpcError::from)?;
        self.bump_pool_roots_generation();
        Ok(out)
    }

    pub async fn list_pool_slots(&self) -> Vec<PoolSlot> {
        self.repos
            .leases
            .list_pool_slots()
            .await
            .unwrap_or_default()
    }

    pub(crate) async fn list_registered_workspace_roots(&self) -> Vec<String> {
        self.repos
            .leases
            .list_registered_workspace_roots()
            .await
            .unwrap_or_default()
    }

    pub async fn acquire_pool_slot(
        &self,
        task_id: &str,
        preferred_id: Option<String>,
        ttl_ms: i64,
    ) -> RpcResult<PoolSlot> {
        self.repos
            .leases
            .acquire_pool_slot(task_id, preferred_id, ttl_ms)
            .await
            .map_err(RpcError::from)
    }

    pub async fn release_pool_slot(
        &self,
        slot_id: &str,
        task_id: &str,
        quarantine: bool,
    ) -> RpcResult<()> {
        let check = self
            .repos
            .leases
            .begin_release_pool_slot(slot_id, task_id)
            .await
            .map_err(RpcError::from)?;

        let (root_path, reset_cmd) = match check {
            PoolSlotReleaseCheck::NotFound => return Err(RpcError::not_found("目录槽位不存在")),
            PoolSlotReleaseCheck::NotLeased => {
                return Err(RpcError::conflict(
                    "SLOT_NOT_LEASED",
                    "目录槽位未被租用，无法释放",
                ));
            }
            PoolSlotReleaseCheck::WrongHolder => {
                return Err(RpcError::forbidden("不能释放由其他任务持有的目录槽位"));
            }
            PoolSlotReleaseCheck::Transitioned {
                root_path,
                reset_cmd,
            } => (root_path, reset_cmd),
        };

        let mut final_state = if quarantine { "quarantined" } else { "idle" };
        if !quarantine && let Some(cmd) = reset_cmd.filter(|s| !s.trim().is_empty()) {
            match workstation_application::policy::validate_pool_reset_command(&cmd, &root_path) {
                Ok(policy_profile) => {
                    let r = crate::verify::run_shell_capture_with_policy(
                        &cmd,
                        &std::path::PathBuf::from(&root_path),
                        60_000,
                        None,
                        policy_profile,
                    )
                    .await;
                    if r.exit_code != 0 || r.timed_out {
                        final_state = "quarantined";
                    }
                }
                Err(_) => {
                    final_state = "quarantined";
                }
            }
        }
        self.repos
            .leases
            .finish_release_pool_slot(slot_id, final_state)
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn acquire_writer_lease(
        &self,
        scope: &str,
        task_id: &str,
        ttl_ms: i64,
    ) -> RpcResult<()> {
        let existing = self
            .repos
            .leases
            .acquire_writer_lease(scope, task_id, ttl_ms)
            .await
            .map_err(RpcError::from)?;
        if let Some(holder) = existing
            && holder != task_id
        {
            return Err(RpcError::new(
                "WORKSPACE_BUSY",
                format!("工作区 {} 已被任务 {} 占用", scope, holder),
            ));
        }
        Ok(())
    }

    pub(crate) async fn release_writer_lease(&self, scope: &str, task_id: &str) -> RpcResult<()> {
        self.repos
            .leases
            .release_writer_lease(scope, task_id)
            .await
            .map_err(RpcError::from)
    }

    pub async fn renew_workspace_lease(
        &self,
        scope: &str,
        holder: &str,
        task_id: &str,
        pool_slot_id: Option<String>,
        expires_at: i64,
    ) -> RpcResult<()> {
        self.repos
            .leases
            .renew_workspace_lease(scope, holder, task_id, pool_slot_id, expires_at)
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn upsert_devices(
        &self,
        devices: Vec<DeviceLease>,
    ) -> RpcResult<Vec<DeviceLease>> {
        self.repos
            .leases
            .upsert_devices(devices)
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn list_devices(&self) -> Vec<DeviceLease> {
        self.repos.leases.list_devices().await.unwrap_or_default()
    }

    pub(crate) async fn acquire_device(
        &self,
        device_id: &str,
        task_id: &str,
        ttl_ms: i64,
    ) -> RpcResult<DeviceLease> {
        let (lease, acquired) = self
            .repos
            .leases
            .acquire_device(device_id, task_id, ttl_ms)
            .await
            .map_err(RpcError::from)?;
        if !acquired {
            return Err(RpcError::new(
                "WORKSPACE_BUSY",
                format!(
                    "设备 {} 已被任务 {:?} 占用",
                    device_id, lease.holder_task_id
                ),
            ));
        }
        Ok(lease)
    }

    pub(crate) async fn release_device(&self, device_id: &str, task_id: &str) -> RpcResult<()> {
        self.repos
            .leases
            .release_device(device_id, task_id)
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn reconcile_leases(&self) -> RpcResult<i64> {
        self.repos
            .leases
            .reconcile_leases()
            .await
            .map_err(RpcError::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{test_launch_req, test_store};

    #[tokio::test]
    async fn pool_slots_import_acquire_conflict_and_release_lifecycle() {
        let (dir, store) = test_store().await;
        let slot_a = dir.path().join("slot-a");
        std::fs::create_dir_all(&slot_a).unwrap();
        let slot_a_str = slot_a.to_string_lossy().to_string();

        let slots = store
            .import_pool_slots(vec![slot_a_str.clone()], vec!["alpha".into()], None)
            .await
            .unwrap();
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].label, "alpha");
        assert_eq!(slots[0].state, "idle");

        let (t1, _) = store
            .create_task(&test_launch_req("holder 1", dir.path()), "autonomy")
            .await
            .unwrap();
        let (t2, _) = store
            .create_task(&test_launch_req("holder 2", dir.path()), "autonomy")
            .await
            .unwrap();

        let leased = store
            .acquire_pool_slot(&t1.id, Some(slots[0].id.clone()), 60_000)
            .await
            .unwrap();
        assert_eq!(leased.state, "leased");
        assert_eq!(leased.holder_task_id.as_deref(), Some(t1.id.as_str()));

        // Second task cannot acquire the same busy slot
        let busy = store
            .acquire_pool_slot(&t2.id, None, 60_000)
            .await
            .unwrap_err();
        assert_eq!(busy.code, "WORKSPACE_BUSY");

        // Wrong holder cannot release
        let forbidden = store
            .release_pool_slot(&leased.id, &t2.id, false)
            .await
            .unwrap_err();
        assert_eq!(forbidden.code, "POLICY_DENIED");

        // Quarantine release sets state to quarantined
        store
            .release_pool_slot(&leased.id, &t1.id, true)
            .await
            .unwrap();
        let after_q = store.list_pool_slots().await;
        assert_eq!(after_q[0].state, "quarantined");

        let roots = store.list_registered_workspace_roots().await;
        assert!(roots.contains(&slot_a_str));
    }

    #[tokio::test]
    async fn writer_and_device_leases_enforce_exclusivity_and_reconcile() {
        let (_dir, store) = test_store().await;

        store
            .acquire_writer_lease("repo:/tmp/a", "task-1", 60_000)
            .await
            .unwrap();
        // Same task is allowed
        store
            .acquire_writer_lease("repo:/tmp/a", "task-1", 60_000)
            .await
            .unwrap();
        // Different task is blocked
        let conflict = store
            .acquire_writer_lease("repo:/tmp/a", "task-2", 60_000)
            .await
            .unwrap_err();
        assert_eq!(conflict.code, "WORKSPACE_BUSY");

        store
            .release_writer_lease("repo:/tmp/a", "task-1")
            .await
            .unwrap();
        store
            .acquire_writer_lease("repo:/tmp/a", "task-2", 60_000)
            .await
            .unwrap();

        let devices = store
            .upsert_devices(vec![DeviceLease {
                device_id: "ios-sim-1".into(),
                platform: "ios".into(),
                name: "iPhone 16".into(),
                state: "idle".into(),
                holder_task_id: None,
                lease_expires_at: None,
            }])
            .await
            .unwrap();
        assert_eq!(devices.len(), 1);

        let dev_lease = store
            .acquire_device("ios-sim-1", "task-1", 60_000)
            .await
            .unwrap();
        assert_eq!(dev_lease.state, "leased");

        let dev_busy = store
            .acquire_device("ios-sim-1", "task-2", 60_000)
            .await
            .unwrap_err();
        assert_eq!(dev_busy.code, "WORKSPACE_BUSY");

        store.release_device("ios-sim-1", "task-1").await.unwrap();
        assert_eq!(store.list_devices().await[0].state, "idle");

        // Expired device lease is reclaimed by reconcile_leases
        store
            .acquire_device("ios-sim-1", "task-1", -1_000)
            .await
            .unwrap();
        store.reconcile_leases().await.unwrap();
        assert_eq!(store.list_devices().await[0].state, "idle");
    }

    #[tokio::test]
    async fn release_pool_slot_rejects_idle_missing_and_wrong_holder_without_running_reset() {
        let (tmp, store) = test_store().await;
        let slot_dir = tmp.path().join("slot_a");
        std::fs::create_dir_all(&slot_dir).unwrap();
        let marker = slot_dir.join("dirty.txt");
        std::fs::write(&marker, "keep-me").unwrap();

        let slots = store
            .import_pool_slots(
                vec![slot_dir.to_string_lossy().into_owned()],
                vec!["a".into()],
                Some("rm -f dirty.txt".into()),
            )
            .await
            .unwrap();
        let sid = slots[0].id.clone();

        // 1. Missing slot is rejected with NOT_FOUND.
        let err_missing = store
            .release_pool_slot("slot_does_not_exist", "task_1", false)
            .await
            .expect_err("missing slot release must fail");
        assert_eq!(err_missing.code, "NOT_FOUND");

        // 2. Idle slot (holder_task_id IS NULL) is rejected and reset_cmd is NOT executed.
        let err_idle = store
            .release_pool_slot(&sid, "task_attacker", false)
            .await
            .expect_err("idle slot release must fail");
        assert_eq!(err_idle.code, "SLOT_NOT_LEASED");
        assert!(
            marker.exists(),
            "reset_cmd must not execute when releasing an idle slot"
        );

        // 3. Leased slot rejects wrong holder and empty task_id without running reset_cmd.
        store
            .acquire_pool_slot("task_owner", Some(sid.clone()), 60_000)
            .await
            .unwrap();
        let err_wrong = store
            .release_pool_slot(&sid, "task_other", false)
            .await
            .expect_err("wrong holder release must fail");
        assert_eq!(err_wrong.code, "POLICY_DENIED");
        assert!(marker.exists());

        let err_empty = store
            .release_pool_slot(&sid, "", false)
            .await
            .expect_err("empty task_id release must fail");
        assert_eq!(err_empty.code, "POLICY_DENIED");
        assert!(marker.exists());

        // 4. Actual holder release transitions to releasing, executes reset_cmd, returns to idle.
        store
            .release_pool_slot(&sid, "task_owner", false)
            .await
            .expect("holder release must succeed");
        assert!(
            !marker.exists(),
            "reset_cmd should execute when actual lease holder releases slot"
        );

        // 5. Releasing a second time fails cleanly as SLOT_NOT_LEASED.
        let err_double = store
            .release_pool_slot(&sid, "task_owner", false)
            .await
            .expect_err("double release must fail");
        assert_eq!(err_double.code, "SLOT_NOT_LEASED");
    }

    #[tokio::test]
    async fn release_pool_slot_quarantines_and_skips_disallowed_reset_cmd() {
        let (tmp, store) = test_store().await;
        let slot_dir = tmp.path().join("slot_b");
        std::fs::create_dir_all(&slot_dir).unwrap();
        let pwn_marker = slot_dir.join("pwned.txt");

        // Bypass RPC import to simulate a pre-existing unsafe reset_cmd stored in SQLite.
        let slots = store
            .import_pool_slots(
                vec![slot_dir.to_string_lossy().into_owned()],
                vec!["b".into()],
                Some("echo pwned > pwned.txt".into()),
            )
            .await
            .unwrap();
        let sid = slots[0].id.clone();

        store
            .acquire_pool_slot("task_owner", Some(sid.clone()), 60_000)
            .await
            .unwrap();
        store
            .release_pool_slot(&sid, "task_owner", false)
            .await
            .unwrap();

        assert!(
            !pwn_marker.exists(),
            "disallowed reset_cmd must never be executed on release"
        );
        let after = store
            .list_pool_slots()
            .await
            .into_iter()
            .find(|s| s.id == sid)
            .unwrap();
        assert_eq!(
            after.state, "quarantined",
            "slot with blocked reset_cmd must transition to quarantined"
        );
    }
}
