use super::*;

impl Store {
    pub(in crate::state) fn reconcile_mobile_selection(&self, from_all: bool, runs: &[MobileRun]) {
        let (sel_run_sig, sel_shot_sig, shot_uri_sig, req_lock, req_slot) = if from_all {
            (
                self.mobile.mobile_all_sel_run,
                self.mobile.mobile_all_sel_shot,
                self.mobile.mobile_all_shot_uri,
                &self.infra.screenshots.last_all_request,
                &self.infra.reqs.all_shot,
            )
        } else {
            (
                self.mobile.mobile_sel_run,
                self.mobile.mobile_sel_shot,
                self.mobile.mobile_shot_uri,
                &self.infra.screenshots.last_request,
                &self.infra.reqs.shot,
            )
        };

        if runs.is_empty() {
            if sel_run_sig.get_untracked() != 0 {
                sel_run_sig.set(0);
            }
            if sel_shot_sig.get_untracked() != 0 {
                sel_shot_sig.set(0);
            }
            if !shot_uri_sig.get_untracked().is_empty() {
                shot_uri_sig.set(String::new());
            }
            req_slot.invalidate();
            req_lock.lock().unwrap().clear();
            return;
        }

        let cur_run = sel_run_sig.get_untracked();
        let cur_shot = sel_shot_sig.get_untracked();
        let cur_uri = shot_uri_sig.get_untracked();

        if let Some(r) = runs.get(cur_run)
            && let Some(path) = r.screenshots.get(cur_shot)
        {
            let last_req = req_lock.lock().unwrap().clone();
            if cur_uri.is_empty() || (!last_req.is_empty() && last_req != *path) {
                self.select_mobile_shot_at_scoped(from_all, cur_shot, path);
            }
            return;
        }

        for (run_idx, r) in runs.iter().enumerate() {
            if let Some(path) = r.screenshots.first() {
                if sel_run_sig.get_untracked() != run_idx {
                    sel_run_sig.set(run_idx);
                }
                self.select_mobile_shot_at_scoped(from_all, 0, path);
                return;
            }
        }

        let clamped_run = cur_run.min(runs.len().saturating_sub(1));
        if sel_run_sig.get_untracked() != clamped_run {
            sel_run_sig.set(clamped_run);
        }
        if sel_shot_sig.get_untracked() != 0 {
            sel_shot_sig.set(0);
        }
        if !cur_uri.is_empty() {
            shot_uri_sig.set(String::new());
        }
        req_slot.invalidate();
        req_lock.lock().unwrap().clear();
    }

    pub fn select_mobile_run(&self, idx: usize, from_all: bool) {
        let runs = if from_all {
            self.mobile.mobile_all_runs.get()
        } else {
            self.mobile.mobile_runs.get()
        };
        let (sel_run_sig, sel_shot_sig, shot_uri_sig, req_lock, req_slot) = if from_all {
            (
                self.mobile.mobile_all_sel_run,
                self.mobile.mobile_all_sel_shot,
                self.mobile.mobile_all_shot_uri,
                &self.infra.screenshots.last_all_request,
                &self.infra.reqs.all_shot,
            )
        } else {
            (
                self.mobile.mobile_sel_run,
                self.mobile.mobile_sel_shot,
                self.mobile.mobile_shot_uri,
                &self.infra.screenshots.last_request,
                &self.infra.reqs.shot,
            )
        };
        if let Some(r) = runs.get(idx) {
            sel_run_sig.set(idx);
            if let Some(path) = r.screenshots.first() {
                self.select_mobile_shot_at_scoped(from_all, 0, path);
            } else {
                req_slot.invalidate();
                sel_shot_sig.set(0);
                shot_uri_sig.set(String::new());
                req_lock.lock().unwrap().clear();
            }
        }
    }

    pub fn select_mobile_shot_at(&self, shot_idx: usize, path: &str) {
        self.select_mobile_shot_at_scoped(false, shot_idx, path);
    }

    pub fn select_mobile_shot_at_scoped(&self, from_all: bool, shot_idx: usize, path: &str) {
        if from_all {
            self.mobile.mobile_all_sel_shot.set(shot_idx);
        } else {
            self.mobile.mobile_sel_shot.set(shot_idx);
        }
        self.select_mobile_shot_scoped(from_all, path);
    }

    pub fn select_mobile_shot(&self, path: &str) {
        self.select_mobile_shot_scoped(false, path);
    }

    pub fn select_mobile_shot_scoped(&self, from_all: bool, path: &str) {
        const MAX_SHOT_CACHE_ENTRIES: usize = 128;
        let p = path.to_string();
        let req_ticket = if from_all {
            let ticket = self.infra.reqs.all_shot.begin(p.clone());
            *self.infra.screenshots.last_all_request.lock().unwrap() = p.clone();
            ticket
        } else {
            let ticket = self.infra.reqs.shot.begin(p.clone());
            *self.infra.screenshots.last_request.lock().unwrap() = p.clone();
            ticket
        };
        let cached = self
            .infra
            .screenshots
            .paths
            .lock()
            .unwrap()
            .get(&p)
            .cloned();
        let tr = self.transport();
        let st = self.clone();
        let p_cache = p.clone();
        rpc_spawn(async move {
            let join = blocking(move || {
                let dir = std::env::temp_dir().join("workstation-nsh-shots");
                resolve_mobile_shot_blocking(&p, tr.as_ref(), cached, &dir)
            })
            .await;
            let is_current = if from_all {
                st.infra.reqs.all_shot.is_current(&req_ticket)
            } else {
                st.infra.reqs.shot.is_current(&req_ticket)
            };
            if !is_current {
                return;
            }
            match join {
                Ok(Ok(file)) => {
                    {
                        let mut cache = st.infra.screenshots.paths.lock().unwrap();
                        if cache.len() >= MAX_SHOT_CACHE_ENTRIES
                            && !cache.contains_key(&p_cache)
                            && let Some(evict_key) = cache.keys().next().cloned()
                        {
                            cache.remove(&evict_key);
                        }
                        cache.insert(p_cache, file.clone());
                    }
                    let uri = format!("file://{}", file.to_string_lossy());
                    if from_all {
                        st.mobile.mobile_all_shot_uri.set(uri);
                    } else {
                        st.mobile.mobile_shot_uri.set(uri);
                    }
                }
                Ok(Err(ShotLoadError::Base64Decode)) => {
                    st.set_notice("截图 base64 解码失败", "bad");
                }
                Ok(Err(ShotLoadError::Rpc(e))) => {
                    st.set_notice(format!("加载截图失败: {e}"), "bad");
                }
                Ok(Err(ShotLoadError::Io)) => {}
                Err(e) => {
                    st.set_notice(
                        format!(
                            "加载截图失败: {}",
                            RpcError::new("JOIN_ERROR", e.to_string())
                        ),
                        "bad",
                    );
                }
            }
        });
    }

    pub fn run_mobile_for_task(&self) {
        if self.mobile.mobile_busy.get() {
            return;
        }
        let tid = self.nav.selected_id.get();
        if tid.is_empty() {
            self.set_notice("请先选择任务", "warn");
            return;
        }
        let pf = self.mobile.mobile_platform_filter.get();
        let plat = if pf == "android" { "android" } else { "ios" };
        let p = json!({
            "taskId": tid,
            "background": true,
            "spec": {
                "platform": plat,
                "skipBuild": false,
                "steps": [{"action": "screenshot", "label": "launched_screen"}]
            }
        });
        self.mobile.mobile_busy.set(true);
        self.rpc_silent::<Value, _>("mobile.verify", p, 35, |st, res| {
            st.mobile.mobile_busy.set(false);
            match res {
                Ok(_) => {
                    st.set_notice("已在后台启动移动构建、安装、启动与截图流程", "ok");
                    st.schedule_mobile_refresh();
                }
                Err(e) => st.set_notice(format!("操作失败: {e}"), "bad"),
            }
        });
    }

    pub(in crate::state) fn schedule_mobile_refresh(&self) {
        let st = self.clone();
        rpc_spawn(async move {
            for _ in 0..4 {
                timer(Duration::from_secs(4)).await;
                st.load_mobile_runs_task();
                st.load_recent_mobile_runs();
            }
        });
    }
}
