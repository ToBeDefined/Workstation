use super::*;

mod selection;
#[derive(Debug)]
pub(crate) enum ShotLoadError {
    Rpc(RpcError),
    Base64Decode,
    Io,
}

pub(crate) fn resolve_mobile_shot_blocking(
    path: &str,
    tr: Option<&Arc<dyn RpcTransport>>,
    cached: Option<std::path::PathBuf>,
    shots_dir: &std::path::Path,
) -> Result<std::path::PathBuf, ShotLoadError> {
    if let Some(cached_path) = cached
        && cached_path.exists()
    {
        return Ok(cached_path);
    }
    let tr = tr.ok_or_else(|| ShotLoadError::Rpc(RpcError::new("BRIDGE_UNAVAILABLE", "未连接")))?;
    let v = tr
        .call(
            "mobile.artifact",
            json!({"path": path}),
            Duration::from_secs(20),
        )
        .map_err(ShotLoadError::Rpc)?;
    let b64 = v.get("base64").and_then(Value::as_str).unwrap_or("");
    let bytes = STANDARD
        .decode(b64)
        .map_err(|_| ShotLoadError::Base64Decode)?;
    let h = Sha256::digest(&bytes);
    let hash_hex = hex::encode(&h[..8]);
    std::fs::create_dir_all(shots_dir).map_err(|_| ShotLoadError::Io)?;
    let file = shots_dir.join(format!("shot-{hash_hex}.png"));
    if !file.exists() {
        static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
        let tmp_id = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_file = shots_dir.join(format!(
            ".shot-{hash_hex}-{}-{tmp_id}.tmp",
            std::process::id()
        ));
        std::fs::write(&tmp_file, &bytes).map_err(|_| ShotLoadError::Io)?;
        if std::fs::rename(&tmp_file, &file).is_err() {
            let _ = std::fs::remove_file(&tmp_file);
            if !file.exists() {
                return Err(ShotLoadError::Io);
            }
        }
    }
    Ok(file)
}

impl Store {
    pub fn set_mobile_sel_from_all(&self, from_all: bool) {
        self.mobile.mobile_sel_from_all.set(from_all);
    }

    pub fn refresh_resources(&self) {
        let cur = self.pool.resources.get();
        if cur.pool_slots.is_empty()
            && cur.worktrees.is_empty()
            && !self.pool.resources_state.get().is_loading()
        {
            self.pool.resources_state.set(LoadState::Loading);
        }
        self.rpc_silent::<Resources, _>(
            "workstation.resources",
            json!({}),
            15,
            |st, res| match res {
                Ok(r) => {
                    let is_empty =
                        r.pool_slots.is_empty() && r.devices.is_empty() && r.worktrees.is_empty();
                    st.pool.resources.set(r);
                    st.pool.resources_state.set(if is_empty {
                        LoadState::Empty
                    } else {
                        LoadState::Ready(())
                    });
                }
                Err(e) => {
                    st.pool.resources_state.set(LoadState::Error(e.to_string()));
                }
            },
        );
    }

    pub fn open_path_in_finder(&self, path: &str) {
        let target = path.trim().to_string();
        if target.is_empty() {
            self.set_notice("工作区路径为空，无法打开", "warn");
            return;
        }
        let target_clone = target.clone();
        std::thread::spawn(move || {
            #[cfg(target_os = "macos")]
            let _ = std::process::Command::new("open")
                .arg(&target_clone)
                .spawn();
            #[cfg(not(target_os = "macos"))]
            let _ = std::process::Command::new("xdg-open")
                .arg(&target_clone)
                .spawn();
        });
        self.set_notice(format!("已在 Finder 打开：{target}"), "info");
    }

    pub fn remove_worktree(&self, path: &str, task_id: Option<&str>, force: bool) {
        let mut params = json!({ "force": force });
        if let Some(tid) = task_id.filter(|s| !s.trim().is_empty()) {
            params["taskId"] = json!(tid);
        } else if !path.trim().is_empty() {
            params["path"] = json!(path.trim());
        } else {
            self.set_notice("缺少 Worktree 路径或任务 ID", "warn");
            return;
        }
        self.rpc_silent::<Value, _>("worktree.remove", params, 30, move |st, res| match res {
            Ok(_) => {
                st.set_notice(
                    if force {
                        "已强制移除 Worktree 并清理 Git 元数据"
                    } else {
                        "已移除干净 Worktree 并清理 Git 元数据"
                    },
                    "ok",
                );
                st.refresh_resources();
                st.refresh_overview();
                st.refresh_ledger();
            }
            Err(e) => {
                let msg = e.to_string();
                if msg.contains("WORKTREE_DIRTY") {
                    st.set_notice(
                        "Worktree 存在未提交或未合并改动，请先提交/清理或点击「强制移除」",
                        "warn",
                    );
                } else {
                    st.set_notice(format!("移除 Worktree 失败: {msg}"), "bad");
                }
            }
        });
    }

    pub fn prune_worktrees(&self) {
        self.rpc_do::<Value, _>("worktree.prune", json!({}), 30, |st, res| {
            let repos = res
                .get("prunedRepos")
                .and_then(Value::as_array)
                .map(|a| a.len())
                .unwrap_or(0);
            st.set_notice(
                format!("已执行 git worktree prune（涉及 {repos} 个仓库）"),
                "ok",
            );
            st.refresh_resources();
            st.refresh_overview();
            st.refresh_ledger();
        });
    }

    pub fn import_pool(&self) {
        let p = self.pool.pool_path.get().trim().to_string();
        if p.is_empty() {
            self.set_notice(crate::ui_copy::POOL_IMPORT_EMPTY_NOTICE, "warn");
            return;
        }
        self.rpc_do::<Value, _>("pool.import", json!({"paths": [p]}), 20, |st, _| {
            st.pool.pool_path.set(String::new());
            st.set_notice("已导入目录池槽位", "ok");
            st.refresh_resources();
        });
    }

    pub fn load_mobile_devices(&self) {
        if self.mobile.mobile_devices.get_untracked().is_empty()
            && !self
                .mobile
                .mobile_devices_state
                .get_untracked()
                .is_loading()
        {
            self.mobile.mobile_devices_state.set(LoadState::Loading);
        }
        let pf = self.mobile.mobile_platform_filter.get();
        let p = if pf == "all" || pf.is_empty() {
            json!({})
        } else {
            json!({"platform": pf})
        };
        self.rpc_silent::<MobileDevicesResponse, _>("mobile.devices", p, 20, |st, res| match res {
            Ok(r) => {
                let is_empty = r.devices.is_empty();
                st.mobile.mobile_devices.set(r.devices);
                st.mobile.mobile_devices_state.set(if is_empty {
                    LoadState::Empty
                } else {
                    LoadState::Ready(())
                });
            }
            Err(e) => {
                let msg = e.to_string();
                if !st.mobile.mobile_devices.get_untracked().is_empty() {
                    st.set_notice(format!("刷新移动设备失败：{msg}"), "warn");
                }
                st.mobile.mobile_devices_state.set(LoadState::Error(msg));
            }
        });
    }

    pub fn set_mobile_platform_filter(&self, pf: &str) {
        self.mobile.mobile_platform_filter.set(pf.to_string());
        self.load_mobile_devices();
    }

    pub fn mobile_device_busy_action(&self, key: &str) -> Option<&'static str> {
        if key.is_empty() {
            return None;
        }
        self.mobile.mobile_device_busy.get().get(key).copied()
    }

    pub(crate) fn try_begin_mobile_device_action(&self, key: &str, action: &'static str) -> bool {
        if key.trim().is_empty()
            || self
                .mobile
                .mobile_device_busy
                .get_untracked()
                .contains_key(key)
        {
            return false;
        }
        let mut acquired = false;
        self.mobile.mobile_device_busy.update(|map| {
            if !map.contains_key(key) {
                map.insert(key.to_string(), action);
                acquired = true;
            }
        });
        acquired
    }

    pub(crate) fn finish_mobile_device_action(&self, key: &str) {
        if key.trim().is_empty() {
            return;
        }
        self.mobile.mobile_device_busy.update(|map| {
            map.remove(key);
        });
    }

    pub fn boot_mobile(&self, key: &str) {
        if !self.try_begin_mobile_device_action(key, "boot") {
            return;
        }
        let k = key.to_string();
        let k_done = k.clone();
        self.rpc_silent::<Value, _>(
            "mobile.boot",
            json!({"deviceKey": k}),
            60,
            move |st, res| {
                st.finish_mobile_device_action(&k_done);
                match res {
                    Ok(_) => {
                        st.set_notice("模拟器已启动（无头模式，不弹 Simulator 窗口）", "ok");
                        st.load_mobile_devices();
                    }
                    Err(e) => st.set_notice(format!("启动模拟器失败: {e}"), "bad"),
                }
            },
        );
    }

    pub fn shutdown_mobile(&self, key: &str) {
        if !self.try_begin_mobile_device_action(key, "shutdown") {
            return;
        }
        let k = key.to_string();
        let k_done = k.clone();
        self.rpc_silent::<Value, _>(
            "mobile.shutdown",
            json!({"deviceKey": k}),
            60,
            move |st, res| {
                st.finish_mobile_device_action(&k_done);
                match res {
                    Ok(_) => {
                        st.set_notice("模拟器已关闭", "ok");
                        st.load_mobile_devices();
                    }
                    Err(e) => st.set_notice(format!("关闭模拟器失败: {e}"), "bad"),
                }
            },
        );
    }

    pub fn load_mobile_runs_task(&self) {
        let tid = self.nav.selected_id.get();
        if tid.is_empty() {
            return;
        }
        if self.mobile.mobile_runs.get_untracked().is_empty()
            && !self.mobile.mobile_runs_state.get_untracked().is_loading()
        {
            self.mobile.mobile_runs_state.set(LoadState::Loading);
        }
        let tid_check = tid.clone();
        self.rpc_silent::<MobileRunsResponse, _>(
            "mobile.runs",
            json!({"taskId": tid, "limit": 20}),
            15,
            move |st, res| {
                if st.nav.selected_id.get() != tid_check {
                    return;
                }
                match res {
                    Ok(r) => {
                        let is_empty = r.runs.is_empty();
                        st.mobile.mobile_runs.set(r.runs.clone());
                        st.reconcile_mobile_selection(false, &r.runs);
                        st.mobile.mobile_runs_state.set(if is_empty {
                            LoadState::Empty
                        } else {
                            LoadState::Ready(())
                        });
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        if !st.mobile.mobile_runs.get_untracked().is_empty() {
                            st.set_notice(format!("刷新验证记录失败：{msg}"), "warn");
                        }
                        st.mobile.mobile_runs_state.set(LoadState::Error(msg));
                    }
                }
            },
        );
    }

    pub fn load_recent_mobile_runs(&self) {
        if self.mobile.mobile_all_runs.get_untracked().is_empty()
            && !self
                .mobile
                .mobile_all_runs_state
                .get_untracked()
                .is_loading()
        {
            self.mobile.mobile_all_runs_state.set(LoadState::Loading);
        }
        self.rpc_silent::<MobileRunsResponse, _>(
            "mobile.runs",
            json!({"limit": 30}),
            15,
            |st, res| match res {
                Ok(r) => {
                    let is_empty = r.runs.is_empty();
                    st.mobile.mobile_all_runs.set(r.runs.clone());
                    st.reconcile_mobile_selection(true, &r.runs);
                    st.mobile.mobile_all_runs_state.set(if is_empty {
                        LoadState::Empty
                    } else {
                        LoadState::Ready(())
                    });
                }
                Err(e) => {
                    let msg = e.to_string();
                    if !st.mobile.mobile_all_runs.get_untracked().is_empty() {
                        st.set_notice(format!("刷新验证记录失败：{msg}"), "warn");
                    }
                    st.mobile.mobile_all_runs_state.set(LoadState::Error(msg));
                }
            },
        );
    }
}
