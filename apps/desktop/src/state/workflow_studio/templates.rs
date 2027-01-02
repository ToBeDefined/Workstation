use super::{
    parse_spec_nodes_from_spec_json, parse_tags_text, spec_max_parallel_str, spec_name_from_value,
    spec_nodes_from_value,
};
use crate::state::*;
use crate::studio_model as m;
mod versions;
use crate::timeline::format_time_hms;
use workstation_desktop_core::{ModalKind, StudioEvent, StudioIntent};

impl Store {
    pub fn refresh_studio_templates(&self) {
        self.wf_studio.tpl_list_loading.set(true);
        let my_seq = self.infra.studio.tpl_seq.fetch_add(1, Ordering::SeqCst) + 1;
        let category = self.wf_studio.tpl_category.get();
        let query = self.wf_studio.tpl_search.get();
        self.rpc_silent::<TemplateListResp, _>(
            "workflow.listTemplates",
            json!({ "category": category, "query": query, "includeArchived": false, "limit": 100 }),
            15,
            move |st, res| {
                if st.infra.studio.tpl_seq.load(Ordering::SeqCst) != my_seq { return; }
                st.wf_studio.tpl_list_loading.set(false);
                match res {
                    Ok(r) => {
                        st.wf_studio.templates.set(r.templates);
                        st.wf_studio.tpl_total.set(r.total);
                    }
                    Err(e) => {
                        if e.code == "METHOD_NOT_FOUND" || e.message.to_lowercase().contains("method not found") {
                            st.studio_set_banner_info("当前常驻后台 workstation-server 版本较旧，不支持模板库 RPC；请运行 make install-local 重启后台后使用完整模板保存/版本能力（本地画布编辑与实例图仍可预览）。".into());
                        }
                    }
                }
            },
        );
    }

    pub fn studio_set_tpl_category(&self, cat: &str) {
        self.wf_studio.tpl_category.set(cat.to_string());
        self.refresh_studio_templates();
    }

    pub fn studio_set_tpl_search(&self, q: &str) {
        self.wf_studio.tpl_search.set(q.to_string());
        self.refresh_studio_templates();
    }

    pub fn load_studio_template(&self, tpl_id: &str) {
        let req_ticket = self.infra.reqs.studio.begin(format!("template:{tpl_id}"));
        self.wf_studio.busy.set(true);
        self.rpc_silent::<TemplateDetailResp, _>(
            "workflow.getTemplate",
            json!({ "id": tpl_id }),
            20,
            move |st, res| {
                if !st.infra.reqs.studio.is_current(&req_ticket) {
                    return;
                }
                st.wf_studio.busy.set(false);
                match res {
                    Ok(d) => st.apply_template_detail_to_canvas(d),
                    Err(e) => {
                        st.set_notice(format!("加载模板失败: {} {}", e.code, e.message), "bad")
                    }
                }
            },
        );
    }

    pub(super) fn apply_template_detail_to_canvas(&self, d: TemplateDetailResp) {
        let t = d.template;
        let s = &self.wf_studio;
        s.mode.set("template".into());
        s.current_tpl_id.set(t.id.clone());
        s.current_tpl_name.set(t.name.clone());
        s.current_tpl_desc.set(t.description.clone());
        s.current_tpl_category.set(if t.category.is_empty() {
            "custom".into()
        } else {
            t.category.clone()
        });
        s.current_tpl_tags.set(t.tags.join(","));
        s.current_tpl_builtin.set(t.builtin);
        s.current_tpl_head_version.set(t.head_version);
        s.current_tpl_updated_at.set(t.updated_at);
        s.published_spec.set(t.published_spec.clone());
        let loaded_versions_len = d.versions.len() as i64;
        s.versions.set(d.versions);

        let draft_v = t.draft.clone().filter(|dv| dv.get("spec").is_some());
        if let Some(dv) = draft_v {
            let (nodes, _n, mp) =
                parse_spec_nodes_from_spec_json(dv.get("spec").unwrap_or(&Value::Null));
            let layout = dv.get("layout").cloned().unwrap_or_else(|| json!({}));
            let name = dv
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or(&t.name)
                .to_string();
            self.load_doc_into_canvas(nodes, &layout, name, mp, true);
            s.loaded_from_draft.set(true);
            s.draft_dirty.set(false);
            s.autosave_status
                .set(format!("已恢复未发布草稿（基于 v{}）", t.head_version));
        } else {
            let nodes = spec_nodes_from_value(&t.published_spec);
            let name = spec_name_from_value(&t.published_spec, &t.name);
            let mp = spec_max_parallel_str(&t.published_spec, "3");
            let layout = if t.layout.is_object() {
                t.layout.clone()
            } else {
                json!({})
            };
            self.load_doc_into_canvas(nodes, &layout, name, mp, true);
            s.loaded_from_draft.set(false);
            s.autosave_status.set(if t.builtin {
                "内置模板只读基准 · 修改后可另存为我的模板".into()
            } else if t.head_version == 0 {
                "尚未发布版本（草稿模板）".into()
            } else {
                String::new()
            });
        }
        if t.head_version > loaded_versions_len {
            self.studio_refresh_versions();
        }
    }

    pub fn studio_use_published_instead_of_draft(&self) {
        let s = &self.wf_studio;
        let pub_spec = s.published_spec.get();
        let Some(ps) = pub_spec else { return };
        let (nodes, name, mp) = parse_spec_nodes_from_spec_json(&ps);
        self.load_doc_into_canvas(nodes, &json!({}), name, mp, true);
        s.loaded_from_draft.set(false);
        s.autosave_status
            .set("已切换到最新已发布版本视图（未改动线上模板）".into());
    }

    pub(super) fn build_studio_spec_value(&self) -> Value {
        let s = &self.wf_studio;
        workstation_desktop_core::build_studio_spec_value(
            &s.nodes.get(),
            &s.graph_name.get(),
            &s.current_tpl_name.get(),
            &s.max_parallel.get(),
        )
    }

    pub(super) fn build_studio_layout_value(&self) -> Value {
        let s = &self.wf_studio;
        let vp = s.viewport.get();
        workstation_desktop_core::build_studio_layout_value(
            &s.positions.get(),
            &s.nodes.get(),
            vp.pan_x,
            vp.pan_y,
            vp.zoom,
        )
    }

    pub fn studio_request_save_draft_or_save_as(&self) {
        let s = &self.wf_studio;
        if s.current_tpl_id.get().is_empty() || s.current_tpl_builtin.get() {
            self.studio_open_save_as_modal();
            return;
        }
        self.save_studio_draft_now(false);
    }

    pub fn studio_force_save_draft(&self) {
        self.save_studio_draft_with_force(true);
    }

    pub fn save_studio_draft_now(&self, silent: bool) {
        self.save_studio_draft_with_force_and_silent(false, silent);
    }

    pub(super) fn save_studio_draft_with_force(&self, force: bool) {
        self.save_studio_draft_with_force_and_silent(force, false);
    }

    pub(super) fn save_studio_draft_with_force_and_silent(&self, force: bool, silent: bool) {
        self.flush_studio_local_validation_if_pending();
        let s = &self.wf_studio;
        let id = s.current_tpl_id.get();
        if id.is_empty() || s.current_tpl_builtin.get() {
            if !silent {
                self.studio_open_save_as_modal();
            }
            return;
        }
        if !self.wf_studio.validation.get().errors.is_empty() {
            let structural_bad = self.wf_studio.validation.get().errors.iter().any(|e| {
                matches!(
                    e.code.as_str(),
                    "empty_graph"
                        | "duplicate_node_id"
                        | "invalid_node_id"
                        | "invalid_kind"
                        | "self_dependency"
                        | "dangling_dependency"
                        | "cycle_dependency"
                )
            });
            if structural_bad {
                if !silent {
                    self.set_notice("画布存在结构性拓扑错误，请先修复后再保存草稿", "warn");
                }
                return;
            }
        }
        let win = self.studio_window_hint();
        self.studio_dispatch(
            StudioEvent::Intent(StudioIntent::SaveDraft { force, silent }),
            &win,
        );
    }

    pub fn studio_reload_current_template_force(&self) {
        let id = self.wf_studio.current_tpl_id.get();
        if !id.is_empty() {
            self.wf_studio.graph_dirty.set(false);
            self.wf_studio.draft_dirty.set(false);
            self.load_studio_template(&id);
        }
    }

    pub fn studio_open_save_as_modal(&self) {
        let s = &self.wf_studio;
        let base_name = {
            let cur = s.current_tpl_name.get();
            let gn = s.graph_name.get();
            if s.current_tpl_builtin.get() {
                if cur.trim().is_empty() {
                    format!("{} 副本", gn)
                } else {
                    format!("{} 我的版本", cur)
                }
            } else if gn.trim().is_empty() {
                cur
            } else {
                gn
            }
        };
        s.save_as_name.set(base_name);
        s.save_as_desc.set(s.current_tpl_desc.get());
        s.save_as_cat.set(s.current_tpl_category.get());
        s.save_as_tags.set(s.current_tpl_tags.get());
        s.save_as_publish.set(true);
        s.busy.set(false);
        self.studio_open_modal_core(ModalKind::SaveAs);
    }

    pub fn studio_confirm_save_as(&self) {
        self.flush_studio_local_validation_if_pending();
        let s = &self.wf_studio;
        if s.busy.get() {
            return;
        }
        let name = s.save_as_name.get().trim().to_string();
        if name.is_empty() {
            self.set_notice("请填写模板名称", "warn");
            return;
        }
        let spec = self.build_studio_spec_value();
        if s.save_as_publish.get() {
            let local_v = s.validation.get();
            if !local_v.ok {
                self.studio_close_modal_core(ModalKind::SaveAs);
                self.studio_select_right_tab("check");
                self.set_notice(
                    "画布存在预检错误，请先修复后再发布模板（或取消勾选「立即发布 v1」先存草稿）",
                    "warn",
                );
                return;
            }
        }
        s.busy.set(true);
        let params = json!({
            "name": name, "description": s.save_as_desc.get(), "category": s.save_as_cat.get(),
            "tags": parse_tags_text(&s.save_as_tags.get()), "spec": spec,
            "layout": self.build_studio_layout_value(), "publish": s.save_as_publish.get(),
            "note": "从编排工坊保存",
        });
        self.rpc_silent::<TemplateDetailResp, _>(
            "workflow.createTemplate",
            params,
            25,
            move |st, res| {
                st.wf_studio.busy.set(false);
                match res {
                    Ok(d) => {
                        st.studio_close_modal_core(ModalKind::SaveAs);
                        st.apply_template_detail_to_canvas(d);
                        st.wf_studio.graph_dirty.set(false);
                        st.wf_studio.draft_dirty.set(false);
                        st.set_notice(
                            if st.wf_studio.current_tpl_head_version.get() > 0 {
                                format!(
                                    "已保存为我的模板并发布 v1（{}）",
                                    st.wf_studio.current_tpl_name.get()
                                )
                            } else {
                                format!(
                                    "已保存模板草稿「{}」（尚未发布）",
                                    st.wf_studio.current_tpl_name.get()
                                )
                            },
                            "ok",
                        );
                        st.refresh_studio_templates();
                    }
                    Err(e) => st.set_notice(format!("保存模板失败: {}", e.message), "bad"),
                }
            },
        );
    }

    pub fn studio_duplicate_current_template(&self) {
        let s = &self.wf_studio;
        let id = s.current_tpl_id.get();
        if id.is_empty() {
            self.studio_open_save_as_modal();
            return;
        }
        if s.busy.get() {
            return;
        }
        s.busy.set(true);
        self.rpc_silent::<TemplateDetailResp, _>(
            "workflow.duplicateTemplate",
            json!({ "id": id, "name": format!("{} 副本", s.current_tpl_name.get()) }),
            20,
            move |st, res| {
                st.wf_studio.busy.set(false);
                match res {
                    Ok(d) => {
                        st.apply_template_detail_to_canvas(d);
                        st.set_notice("已另存为可编辑的用户模板副本", "ok");
                        st.refresh_studio_templates();
                    }
                    Err(e) => st.set_notice(format!("另存副本失败: {}", e.message), "bad"),
                }
            },
        );
    }

    pub fn studio_archive_template(&self, tpl_id: &str) {
        let tid = tpl_id.to_string();
        self.rpc_silent::<Value, _>(
            "workflow.archiveTemplate",
            json!({ "id": tpl_id, "archived": true }),
            15,
            move |st, res| match res {
                Ok(_) => {
                    if st.wf_studio.current_tpl_id.get() == tid {
                        st.studio_new_template_now();
                    }
                    st.set_notice("模板已归档（不再出现在默认列表）", "ok");
                    st.refresh_studio_templates();
                }
                Err(e) => st.set_notice(format!("归档失败: {}", e.message), "bad"),
            },
        );
    }
}
