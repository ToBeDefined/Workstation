use super::*;

impl Store {
    pub fn studio_request_publish(&self) {
        self.flush_studio_local_validation_if_pending();
        let s = &self.wf_studio;
        if s.current_tpl_id.get().is_empty() || s.current_tpl_builtin.get() {
            self.studio_open_save_as_modal();
            return;
        }
        let v = s.validation.get();
        if !v.ok {
            self.studio_select_right_tab("check");
            self.set_notice(
                format!("预检发现 {} 个错误，请先修复后再发布版本", v.errors.len()),
                "warn",
            );
            return;
        }
        let base_nodes = s
            .published_spec
            .get()
            .as_ref()
            .map(|_| spec_nodes_from_value(&s.published_spec.get()))
            .unwrap_or_default();
        let diff = m::compute_local_diff(&base_nodes, &s.nodes.get());
        let suggested = if diff.is_empty() {
            s.publish_note.get()
        } else {
            diff.summary_text()
        };
        s.publish_note.set(suggested);
        self.studio_open_modal_core(ModalKind::Publish);
    }

    pub fn studio_confirm_publish(&self) {
        self.flush_studio_local_validation_if_pending();
        let s = &self.wf_studio;
        let id = s.current_tpl_id.get();
        if id.is_empty() || s.busy.get() {
            return;
        }
        if !s.validation.get().ok {
            self.studio_close_modal_core(ModalKind::Publish);
            self.studio_select_right_tab("check");
            self.set_notice("预检未通过，请修复错误后重试", "warn");
            return;
        }
        s.busy.set(true);
        let params = json!({
            "id": id, "spec": self.build_studio_spec_value(), "layout": self.build_studio_layout_value(),
            "note": s.publish_note.get(), "name": s.current_tpl_name.get(), "description": s.current_tpl_desc.get(),
            "category": s.current_tpl_category.get(), "tags": parse_tags_text(&s.current_tpl_tags.get()),
            "expectedHeadVersion": s.current_tpl_head_version.get(),
        });
        self.rpc_silent::<Value, _>("workflow.publishTemplate", params, 25, move |st, res| {
            st.wf_studio.busy.set(false);
            match res {
                Ok(v) => {
                    let ver = v.get("version").and_then(Value::as_i64).unwrap_or(0);
                    let saved_at = v.get("savedAt").and_then(Value::as_i64).unwrap_or_else(|| now_ms() as i64);
                    st.studio_close_modal_core(ModalKind::Publish);
                    st.wf_studio.current_tpl_head_version.set(ver);
                    st.wf_studio.current_tpl_updated_at.set(saved_at);
                    st.wf_studio.published_spec.set(Some(v.get("spec").cloned().unwrap_or(Value::Null)));
                    st.wf_studio.baseline_nodes.set(st.wf_studio.nodes.get());
                    st.wf_studio.baseline_name.set(st.wf_studio.graph_name.get());
                    st.wf_studio.baseline_max_parallel.set(st.wf_studio.max_parallel.get());
                    st.wf_studio.graph_dirty.set(false);
                    st.wf_studio.draft_dirty.set(false);
                    st.wf_studio.loaded_from_draft.set(false);
                    st.studio_note_published_baseline();
                    st.wf_studio.autosave_status.set(format!("已发布 v{} · {}", ver, format_time_hms(saved_at)));
                    st.infra.studio.autosave_due_ms.store(0, Ordering::SeqCst);
                    st.set_notice(format!("已发布模板版本 v{}（不可变快照已入库）", ver), "ok");
                    st.studio_refresh_versions();
                    st.refresh_studio_templates();
                }
                Err(e) => {
                    if e.code == "VERSION_CONFLICT" {
                        st.studio_close_modal_core(ModalKind::Publish);
                        let (exp_h, act_h) = (
                            e.details.get("expected").and_then(Value::as_i64).unwrap_or(0),
                            e.details.get("actual").and_then(Value::as_i64).unwrap_or(0),
                        );
                        st.studio_set_banner_typed(workstation_desktop_core::BannerKind::TemplateHeadConflict { expected: exp_h, actual: act_h }, format!("模板已在其他窗口发布了新版本（headVersion 冲突：期望 v{}，线上 v{}）。你的画布未丢失，请点击横幅「同步版本号」后再次发布。", exp_h, act_h));
                    } else {
                        st.set_notice(format!("发布失败: {}", e.message), "bad");
                    }
                }
            }
        });
    }

    pub fn studio_refresh_head_version_only(&self) {
        let id = self.wf_studio.current_tpl_id.get();
        if id.is_empty() {
            return;
        }
        let prev_id = id.clone();
        self.rpc_silent::<TemplateDetailResp, _>(
            "workflow.getTemplate",
            json!({ "id": id }),
            15,
            move |st, res| {
                if let Ok(d) = res {
                    if st.wf_studio.current_tpl_id.get() != prev_id {
                        return;
                    }
                    st.wf_studio
                        .current_tpl_head_version
                        .set(d.template.head_version);
                    st.wf_studio
                        .current_tpl_updated_at
                        .set(d.template.updated_at);
                    st.wf_studio.published_spec.set(d.template.published_spec);
                    let loaded_versions_len = d.versions.len() as i64;
                    st.wf_studio.versions.set(d.versions);
                    st.studio_clear_core_banner_only();
                    st.set_notice(
                        format!(
                            "已同步最新版本号 headVersion=v{}（本地画布修改已保留）",
                            d.template.head_version
                        ),
                        "ok",
                    );
                    if d.template.head_version > loaded_versions_len {
                        st.studio_refresh_versions();
                    }
                }
            },
        );
    }

    pub fn studio_refresh_versions(&self) {
        let id = self.wf_studio.current_tpl_id.get();
        if id.is_empty() {
            return;
        }
        self.rpc_silent::<TemplateVersionsResp, _>(
            "workflow.listTemplateVersions",
            json!({ "templateId": id, "limit": 50, "offset": 0 }),
            15,
            move |st, res| {
                if let Ok(r) = res
                    && !st.wf_studio.current_tpl_id.get().is_empty()
                {
                    st.wf_studio.versions.set(r.versions);
                }
            },
        );
    }

    pub fn studio_load_version_to_canvas(&self, version: i64) {
        let id = self.wf_studio.current_tpl_id.get();
        if id.is_empty() {
            return;
        }
        self.rpc_silent::<Value, _>(
            "workflow.getTemplateVersion",
            json!({ "templateId": id, "version": version }),
            15,
            move |st, res| match res {
                Ok(v) => {
                    let spec = v.get("spec").cloned().unwrap_or(Value::Null);
                    let layout = v.get("layout").cloned().unwrap_or_else(|| json!({}));
                    let (nodes, name, mp) = parse_spec_nodes_from_spec_json(&spec);
                    st.load_doc_into_canvas(nodes, &layout, name, mp, false);
                    // Keep baseline as latest published so graph_dirty reflects rollback diff.
                    let s = &st.wf_studio;
                    s.loaded_from_draft.set(false);
                    st.recompute_studio_dirty();
                    st.set_notice(
                        format!(
                            "已将历史版本 v{} 载入画布预览；确认后点「发布版本」即可生成新版本",
                            version
                        ),
                        "info",
                    );
                }
                Err(e) => st.set_notice(format!("读取历史版本失败: {}", e.message), "bad"),
            },
        );
    }

    pub fn studio_compare_template_version(&self, version: i64) {
        let id = self.wf_studio.current_tpl_id.get();
        if id.is_empty() {
            return;
        }
        self.rpc_silent::<Value, _>(
            "workflow.getTemplateVersion",
            json!({ "templateId": id, "version": version }),
            15,
            move |st, res| match res {
                Ok(v) => {
                    let spec = v.get("spec").cloned().unwrap_or(Value::Null);
                    let hist_nodes = spec_nodes_from_value(&Some(spec));
                    let diff = m::compute_local_diff(&hist_nodes, &st.wf_studio.nodes.get());
                    st.wf_studio.history_diff_title.set(format!(
                        "v{} → 当前画布差异（{}）",
                        version,
                        diff.summary_text()
                    ));
                    st.wf_studio.history_diff_lines.set(diff.detail_lines());
                }
                Err(e) => st.set_notice(format!("版本对比失败: {}", e.message), "bad"),
            },
        );
    }

    pub fn studio_rollback_template_version(&self, version: i64) {
        let id = self.wf_studio.current_tpl_id.get();
        if id.is_empty() || self.wf_studio.current_tpl_builtin.get() || self.wf_studio.busy.get() {
            return;
        }
        self.wf_studio.busy.set(true);
        self.rpc_silent::<Value, _>(
            "workflow.rollbackTemplate",
            json!({ "templateId": id, "version": version, "expectedHeadVersion": self.wf_studio.current_tpl_head_version.get() }),
            20,
            move |st, res| {
                st.wf_studio.busy.set(false);
                match res {
                    Ok(v) => {
                        let ver = v.get("version").and_then(Value::as_i64).unwrap_or(0);
                        let hv = v.get("headVersion").and_then(Value::as_i64).unwrap_or(ver);
                        st.wf_studio.current_tpl_head_version.set(hv);
                        st.wf_studio.current_tpl_updated_at.set(v.get("savedAt").and_then(Value::as_i64).unwrap_or_else(|| now_ms() as i64));
                        st.wf_studio.published_spec.set(v.get("spec").cloned());
                        let (nodes, name, mp) = v.get("spec").cloned().map(|s| parse_spec_nodes_from_spec_json(&s)).unwrap_or_default();
                        let layout = v.get("layout").cloned().unwrap_or_else(|| json!({}));
                        st.load_doc_into_canvas(nodes, &layout, name, mp, true);
                        st.wf_studio.current_tpl_name.set(st.wf_studio.graph_name.get());
                        st.set_notice(format!("已回滚：基于历史 v{} 发布了新版本 v{}", version, ver), "ok");
                        st.studio_refresh_versions();
                        st.refresh_studio_templates();
                    }
                    Err(e) => st.set_notice(format!("回滚发布失败: {}", e.message), "bad"),
                }
            },
        );
    }
}
