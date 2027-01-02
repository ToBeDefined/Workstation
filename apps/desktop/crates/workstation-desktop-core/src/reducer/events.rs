use super::*;

pub(super) fn on_draft_ack(
    state: &mut StudioSessionState,
    request_id: u64,
    result: Result<DraftAckOk, WireFailure>,
) -> Vec<Effect> {
    let Some(pos) = state
        .draft_inflight
        .iter()
        .position(|r| r.request_id == request_id)
    else {
        return vec![]; // duplicate or stale ack for already-removed/reset request: ignore safely
    };
    let req = state.draft_inflight.remove(pos);
    match result {
        Ok(ok) => {
            if ok.updated_at >= state.base.updated_at {
                let mut b = req.sent.clone();
                b.updated_at = ok.updated_at;
                b.graph_version = state.base.graph_version;
                state.base = b;
            }
            if state.local.positions == state.base.positions {
                state.layout_save_requested = false;
            }
            state.draft_conflict = None;
            if matches!(
                state.banner.as_ref().map(|b| b.kind.code()),
                Some("draft_conflict")
            ) {
                state.banner = None;
            }
            let mut effects = vec![Effect::RefreshTemplates];
            if state.draft_dirty() {
                state.autosave_status = "有在途新修改，自动补发保存中…".into();
                if state.draft_inflight.is_empty() {
                    effects.push(Effect::ScheduleAutosave { after_ms: 0 });
                }
            } else {
                state.autosave_status = "草稿已保存".into();
            }
            effects
        }
        Err(e) => {
            if e.code == "VERSION_CONFLICT" {
                let exp = e.detail_i64("expected").unwrap_or(state.base.updated_at);
                let act = e.detail_i64("actual").unwrap_or(0);
                state.draft_conflict = Some((exp, act));
                let msg = if e.message.trim().is_empty() {
                    format!(
                        "草稿冲突：其他窗口已保存该模板草稿（期望 updatedAt={}，当前 {}）。当前本地编辑未丢失。",
                        exp, act
                    )
                } else {
                    format!(
                        "草稿冲突：{}（当前本地编辑未丢失，可强制覆盖或重新加载）",
                        e.message
                    )
                };
                state.banner = Some(BannerState {
                    kind: BannerKind::DraftConflict {
                        expected: exp,
                        actual: act,
                    },
                    text: msg,
                });
                if !req.silent {
                    return vec![Effect::ShowNotice {
                        text: "草稿版本冲突，请查看顶部横幅选择重新加载或强制覆盖".into(),
                        tone: "warn".into(),
                    }];
                }
            } else if !req.silent {
                return vec![Effect::ShowNotice {
                    text: format!("保存草稿失败: {}", e.message),
                    tone: "bad".into(),
                }];
            }
            vec![]
        }
    }
}

pub(super) fn on_layout_ack(
    state: &mut StudioSessionState,
    request_id: u64,
    ok: bool,
) -> Vec<Effect> {
    let Some(pos) = state
        .layout_inflight
        .iter()
        .position(|r| r.request_id == request_id)
    else {
        return vec![];
    };
    let req = state.layout_inflight.remove(pos);
    if ok {
        if req.sent_local_rev >= state.base_layout_rev {
            state.base.positions = req.sent.positions.clone();
            state.base_layout_rev = req.sent_local_rev;
        }
        if !state.layout_needs_save() {
            state.layout_save_requested = false;
        } else if state.layout_inflight.is_empty() {
            return vec![Effect::ScheduleLayoutSave { after_ms: 0 }];
        }
    }
    vec![]
}

pub(super) fn on_apply_completed(
    state: &mut StudioSessionState,
    request_id: u64,
    result: Result<ApplyAckOk, WireFailure>,
) -> Vec<Effect> {
    let Some(pos) = state
        .apply_inflight
        .iter()
        .position(|r| r.request_id == request_id)
    else {
        return vec![];
    };
    let req = state.apply_inflight.remove(pos);
    match result {
        Ok(a) => {
            let mut new_base = req.sent.clone();
            if !a.noop {
                if !a.nodes.is_empty() {
                    new_base.nodes = a.nodes;
                }
                if !a.name.is_empty() {
                    new_base.name = a.name;
                }
                if a.max_parallel.is_some() {
                    new_base.max_parallel = a.max_parallel;
                }
            }
            new_base.graph_version = a.graph_version;
            state.base = new_base.clone();
            state.remote = new_base.clone();
            state.apply_conflict_remote_version = None;
            state.banner = None;
            state.modals.remove(&ModalKind::ApplyConfirm);

            if a.noop || req.sent_local_rev == state.local_revision {
                state.local = new_base;
            } else {
                state.local.graph_version = a.graph_version;
            }
            if state.local.positions == state.base.positions {
                state.layout_save_requested = false;
            }
            let mut effects = vec![Effect::RefreshInstanceAfterApply {
                start: req.start,
                graph_version: a.graph_version,
                noop: a.noop,
            }];
            if state.layout_needs_save() && state.layout_inflight.is_empty() {
                effects.push(Effect::ScheduleLayoutSave { after_ms: 0 });
            }
            effects
        }
        Err(e) => {
            if e.code == "VERSION_CONFLICT" {
                let remote_gv = e.detail_i64("actual").unwrap_or(0);
                state.apply_conflict_remote_version = Some(remote_gv);
                state.banner = Some(BannerState {
                    kind: BannerKind::InstanceConflict {
                        base_version: state.base.graph_version,
                        remote_version: remote_gv,
                    },
                    text: format!(
                        "线上图已被其他窗口/操作修改（你的画布基于图 v{}）。本地未应用更改已保留，未覆盖线上。可点击「三方合并线上新版本」合并双方改动后重试。",
                        state.base.graph_version
                    ),
                });
                vec![Effect::ShowNotice {
                    text: "图版本冲突：本地编辑已保留，请查看画布顶部横幅进行三方合并".into(),
                    tone: "warn".into(),
                }]
            } else {
                vec![Effect::ShowNotice {
                    text: format!("应用图变更失败: {}", e.message),
                    tone: "bad".into(),
                }]
            }
        }
    }
}

fn build_merge(
    base: &DocSnapshot,
    local: &DocSnapshot,
    remote: &DocSnapshot,
    resolutions: &BTreeMap<String, MergeResolution>,
) -> Merge3SpecOutcome {
    merge3_specs_with_resolutions(
        &base.to_spec(),
        &local.to_spec(),
        &remote.to_spec(),
        resolutions,
    )
}

pub(super) fn on_remote_fetched(
    state: &mut StudioSessionState,
    remote: DocSnapshot,
    owner_window_id: String,
) -> Vec<Effect> {
    let m = build_merge(&state.base, &state.local, &remote, &BTreeMap::new());
    if m.conflicts.is_empty() && m.graph_errors.is_empty() {
        let mut merged = state.local.clone();
        merged.nodes = m.spec.nodes;
        merged.name = m.spec.name.unwrap_or_default();
        merged.max_parallel = m.spec.max_parallel;
        merged.graph_version = remote.graph_version;
        merged.positions = merge3_positions(
            &state.base.positions,
            &state.local.positions,
            &remote.positions,
        );
        state.base = remote.clone();
        state.remote = remote.clone();
        state.local = merged;
        state.local_revision += 1;
        state.apply_conflict_remote_version = None;
        state.pending_merge = None;
        state.banner = None;
        state.modals.remove(&ModalKind::MergeConflict);
        let msg = format!(
            "已三方合并线上图 v{}（双方新增与修改已合并），本地画布编辑完整保留，可再次点击保存/运行",
            remote.graph_version
        );
        return vec![
            Effect::PushUndoSnapshot,
            Effect::RefreshInstanceRuntime,
            Effect::ShowNotice {
                text: msg,
                tone: "ok".into(),
            },
        ];
    }

    let mut pm = PendingMerge {
        local_orig: state.local.clone(),
        remote: remote.clone(),
        conflicts: m.conflicts,
        resolutions: BTreeMap::new(),
        owner_window_id: owner_window_id.clone(),
    };
    let count = pm.conflicts.len();
    if !m.graph_errors.is_empty()
        && !pm
            .conflicts
            .iter()
            .any(|c| c.kind == workstation_domain::MergeConflictKind::GraphValidation)
    {
        pm.conflicts.push(workstation_domain::MergeConflict {
            key: "__graph__:validation".to_string(),
            kind: workstation_domain::MergeConflictKind::GraphValidation,
            node_id: "__graph__".to_string(),
            field: None,
            side: None,
            base: Value::Null,
            local: Value::Null,
            remote: Value::Null,
        });
    }
    state.pending_merge = Some(pm);
    state.open_modal(ModalKind::MergeConflict, owner_window_id);
    vec![Effect::ShowNotice {
        text: format!(
            "线上新版本与本地存在 {} 项冲突，请在合并面板逐项裁决后应用",
            count.max(1)
        ),
        tone: "warn".into(),
    }]
}

pub(super) fn finish_pending_merge(state: &mut StudioSessionState) -> Vec<Effect> {
    let Some(pm) = state.pending_merge.clone() else {
        return vec![];
    };
    let m = build_merge(&state.base, &pm.local_orig, &pm.remote, &pm.resolutions);
    if !m.conflicts.is_empty() || !m.graph_errors.is_empty() {
        if let Some(cur) = state.pending_merge.as_mut() {
            cur.conflicts = m.conflicts;
        }
        return vec![];
    }
    let mut merged = pm.local_orig.clone();
    merged.nodes = m.spec.nodes;
    merged.name = m.spec.name.unwrap_or_default();
    merged.max_parallel = m.spec.max_parallel;
    merged.graph_version = pm.remote.graph_version;
    merged.positions = merge3_positions(
        &state.base.positions,
        &pm.local_orig.positions,
        &pm.remote.positions,
    );
    let remote_v = pm.remote.graph_version;
    state.base = pm.remote.clone();
    state.remote = pm.remote;
    state.local = merged;
    state.local_revision += 1;
    state.apply_conflict_remote_version = None;
    state.pending_merge = None;
    state.banner = None;
    state.modals.remove(&ModalKind::MergeConflict);
    vec![
        Effect::PushUndoSnapshot,
        Effect::RefreshInstanceRuntime,
        Effect::ShowNotice {
            text: format!(
                "三方合并完成并已应用到画布（基于线上图 v{}），本地画布编辑完整保留，请确认后保存/运行",
                remote_v
            ),
            tone: "ok".into(),
        },
    ]
}
