use crate::state::*;
use crate::studio_model as m;

impl Store {
    // ---------- Inspector field setters ----------

    fn studio_edit_selected_with_scope<F: FnOnce(&mut m::StudioNodeSpec)>(
        &self,
        tag: &str,
        affects_canvas_card: bool,
        f: F,
    ) {
        let s = &self.wf_studio;
        let id = s.selected_node.get_untracked();
        if id.is_empty() {
            return;
        }
        let exists = s.nodes.with_untracked(|list| m::node_exists(list, &id));
        if !exists {
            return;
        }
        self.push_studio_undo(tag);
        s.nodes.update(|list| {
            if let Some(n) = list.iter_mut().find(|x| x.id == id) {
                f(n);
            }
        });
        self.after_studio_field_edit(true, affects_canvas_card);
    }

    fn studio_edit_selected_canvas_field<F: FnOnce(&mut m::StudioNodeSpec)>(
        &self,
        tag: &str,
        f: F,
    ) {
        self.studio_edit_selected_with_scope(tag, true, f);
    }

    fn studio_edit_selected_inspector_only<F: FnOnce(&mut m::StudioNodeSpec)>(
        &self,
        tag: &str,
        f: F,
    ) {
        self.studio_edit_selected_with_scope(tag, false, f);
    }

    pub fn studio_set_graph_name(&self, name: &str) {
        let s = &self.wf_studio;
        s.graph_name.set(name.to_string());
        if s.mode.get() == "template" {
            s.current_tpl_name.set(name.to_string());
        }
        self.recompute_studio_dirty();
        if s.mode.get() == "template"
            && !s.current_tpl_builtin.get()
            && !s.current_tpl_id.get().is_empty()
        {
            self.studio_on_local_doc_edited(true);
            self.infra
                .studio
                .autosave_due_ms
                .store(now_ms() + 1200, Ordering::SeqCst);
        }
    }

    pub fn studio_set_max_parallel(&self, mp: &str) {
        let Some(normalized) = workstation_desktop_core::normalize_max_parallel_input(mp) else {
            return;
        };
        self.wf_studio.max_parallel.set(normalized);
        self.after_studio_doc_change(true);
    }

    pub fn studio_toggle_inspector_advanced(&self) {
        let next = !self.wf_studio.inspector_advanced_open.get();
        self.wf_studio.inspector_advanced_open.set(next);
    }

    pub fn studio_set_sel_title(&self, v: &str) {
        self.wf_studio.sel_title.set(v.to_string());
        self.studio_edit_selected_canvas_field("field:title", |n| n.title = v.to_string());
    }

    pub fn studio_set_sel_pos_x_input(&self, v: &str) {
        let s = &self.wf_studio;
        s.sel_pos_x.set(v.to_string());
        let id = s.selected_node.get();
        if id.is_empty() {
            return;
        }
        if let Ok(x) = v.trim().parse::<f64>()
            && x.is_finite()
        {
            let cur_y = s.positions.get().get(&id).map(|p| p.1).unwrap_or(40.0);
            self.commit_selected_node_pos(x, cur_y, "field:pos_x", false);
        }
    }

    pub fn studio_set_sel_pos_y_input(&self, v: &str) {
        let s = &self.wf_studio;
        s.sel_pos_y.set(v.to_string());
        let id = s.selected_node.get();
        if id.is_empty() {
            return;
        }
        if let Ok(y) = v.trim().parse::<f64>()
            && y.is_finite()
        {
            let cur_x = s.positions.get().get(&id).map(|p| p.0).unwrap_or(40.0);
            self.commit_selected_node_pos(cur_x, y, "field:pos_y", false);
        }
    }

    pub fn studio_set_sel_kind(&self, kind: &str) {
        if !m::valid_node_kind(kind) {
            return;
        }
        self.studio_edit_selected_canvas_field("kind", |n| {
            n.kind = kind.to_string();
            if kind == "gate" {
                n.auto_retry = Some(0);
            }
            if kind == "mobile" && n.mobile.is_none() {
                n.mobile = Some(serde_json::json!({"platform":"ios","steps":[]}));
            }
        });
        self.sync_selected_form();
    }

    pub fn studio_set_sel_goal(&self, v: &str) {
        self.wf_studio.sel_goal.set(v.to_string());
        let normalized = workstation_desktop_core::normalize_optional_text(v);
        self.studio_edit_selected_canvas_field("field:goal", move |n| n.goal = normalized);
    }

    pub fn studio_insert_goal_placeholder(&self) {
        let next =
            workstation_desktop_core::insert_goal_placeholder(&self.wf_studio.sel_goal.get());
        self.studio_set_sel_goal(&next);
    }

    pub fn studio_set_sel_notes(&self, v: &str) {
        self.wf_studio.sel_notes.set(v.to_string());
        let normalized = workstation_desktop_core::normalize_optional_text(v);
        self.studio_edit_selected_inspector_only("field:notes", move |n| n.notes = normalized);
    }

    pub fn studio_set_sel_command(&self, v: &str) {
        self.wf_studio.sel_command.set(v.to_string());
        let normalized = workstation_desktop_core::normalize_optional_text(v);
        self.studio_edit_selected_canvas_field("field:command", move |n| n.command = normalized);
    }

    pub fn studio_set_sel_verify(&self, v: &str) {
        self.wf_studio.sel_verify.set(v.to_string());
        let owned = v.to_string();
        self.studio_edit_selected_canvas_field("field:verify", move |n| {
            n.verify_commands = m::split_commands_text(&owned)
        });
    }

    pub fn studio_set_sel_driver(&self, v: &str) {
        self.wf_studio.sel_driver_kind.set(v.to_string());
        let normalized = workstation_desktop_core::normalize_optional_text(v);
        self.studio_edit_selected_inspector_only("field:driver", move |n| {
            n.driver_kind = normalized
        });
    }

    pub fn studio_set_sel_autonomy(&self, v: &str) {
        self.wf_studio.sel_autonomy.set(v.to_string());
        let normalized = workstation_desktop_core::normalize_optional_text(v);
        self.studio_edit_selected_inspector_only("field:autonomy", move |n| {
            n.autonomy_profile = normalized
        });
    }

    pub fn studio_set_sel_cwd(&self, v: &str) {
        self.wf_studio.sel_cwd.set(v.to_string());
        let normalized = workstation_desktop_core::normalize_optional_text(v);
        self.studio_edit_selected_inspector_only("field:cwd", move |n| n.cwd = normalized);
    }

    pub fn studio_set_sel_timeout(&self, v: &str) {
        self.wf_studio.sel_timeout.set(v.to_string());
        if v.trim().is_empty() {
            self.studio_edit_selected_canvas_field("field:timeout", move |n| n.timeout_sec = None);
        } else if let Ok(t) = v.trim().parse::<u64>() {
            self.studio_edit_selected_canvas_field("field:timeout", move |n| {
                n.timeout_sec = Some(t)
            });
        }
    }

    pub fn timeout_input_invalid(text: &str) -> bool {
        workstation_desktop_core::is_timeout_input_invalid(text)
    }

    pub fn studio_set_sel_protected(&self, v: &str) {
        self.wf_studio.sel_protected.set(v.to_string());
        let owned = v.to_string();
        self.studio_edit_selected_inspector_only("field:protected", move |n| {
            n.protected_paths = m::split_commands_text(&owned)
        });
    }

    pub fn studio_set_sel_optional(&self, on: bool) {
        self.wf_studio.sel_optional.set(on);
        self.studio_edit_selected_canvas_field("optional", move |n| {
            n.optional = if on { Some(true) } else { Some(false) }
        });
        self.sync_selected_form();
    }

    pub fn studio_set_sel_locked(&self, on: bool) {
        self.wf_studio.sel_locked.set(on);
        self.studio_edit_selected_canvas_field("locked", move |n| n.locked = Some(on));
    }

    pub fn studio_set_sel_auto_retry(&self, val: &str) {
        self.wf_studio.sel_auto_retry.set(val.to_string());
        if let Some(clamped) = workstation_desktop_core::clamp_auto_retry_input(val) {
            self.studio_edit_selected_canvas_field("autoRetry", move |n| {
                n.auto_retry = Some(clamped)
            });
        }
    }

    pub fn studio_set_sel_on_failure(&self, val: &str) {
        if !workstation_desktop_core::is_valid_on_failure(val) {
            return;
        }
        self.wf_studio.sel_on_failure.set(val.to_string());
        self.studio_edit_selected_inspector_only("onFailure", move |n| {
            n.on_failure = Some(val.to_string())
        });
    }

    pub fn studio_set_sel_mobile_platform(&self, val: &str) {
        if !matches!(val, "ios" | "android") {
            return;
        }
        self.wf_studio.sel_mobile_platform.set(val.to_string());
        self.studio_edit_selected_canvas_field("mplat", move |n| {
            n.mobile = Some(m::mobile_with_str(&n.mobile, "platform", val))
        });
        self.sync_selected_form();
    }

    pub fn studio_set_sel_mobile_scheme(&self, val: &str) {
        self.wf_studio.sel_mobile_scheme.set(val.to_string());
        self.studio_edit_selected_inspector_only("field:mscheme", move |n| {
            n.mobile = Some(m::mobile_with_str(&n.mobile, "scheme", val))
        });
    }

    pub fn studio_set_sel_mobile_id(&self, val: &str) {
        self.wf_studio.sel_mobile_id.set(val.to_string());
        self.studio_edit_selected_inspector_only("field:mid", move |n| {
            let key = if n
                .mobile
                .as_ref()
                .and_then(|x| x.get("platform"))
                .and_then(Value::as_str)
                == Some("android")
            {
                "packageName"
            } else {
                "bundleId"
            };
            n.mobile = Some(m::mobile_with_str(&n.mobile, key, val));
        });
    }

    pub fn studio_set_sel_mobile_build(&self, val: &str) {
        self.wf_studio.sel_mobile_build.set(val.to_string());
        self.studio_edit_selected_inspector_only("field:mbuild", move |n| {
            n.mobile = Some(m::mobile_with_str(&n.mobile, "buildCommand", val))
        });
    }

    pub fn studio_set_sel_mobile_steps(&self, val: &str) {
        self.wf_studio.sel_mobile_steps.set(val.to_string());
        let steps = m::mobile_steps_from_text(val);
        self.studio_edit_selected_canvas_field("field:msteps", move |n| {
            n.mobile = Some(m::mobile_with_steps(&n.mobile, steps))
        });
    }

    pub fn studio_toggle_selected_dep(&self, dep_id: &str) {
        let s = &self.wf_studio;
        let id = s.selected_node.get();
        if id.is_empty() || id == dep_id {
            if id == dep_id {
                self.set_notice("节点不能依赖自身", "warn");
            }
            return;
        }
        let nodes = s.nodes.get();
        if let Some(n) = nodes.iter().find(|x| x.id == id)
            && n.depends_on.iter().any(|d| d == dep_id)
        {
            self.studio_remove_edge(dep_id, &id);
            return;
        }
        self.studio_connect_nodes_action(dep_id, &id);
    }

    pub fn studio_deps_preset(&self, preset: &str) {
        let s = &self.wf_studio;
        let id = s.selected_node.get();
        if id.is_empty() {
            return;
        }
        let cur_nodes = s.nodes.get();
        let mut next_nodes = cur_nodes.clone();
        if preset == "root" {
            self.push_studio_undo("");
            if let Some(n) = next_nodes.iter_mut().find(|x| x.id == id) {
                n.depends_on.clear();
            }
            s.nodes.set(next_nodes);
            self.after_studio_doc_change(true);
            return;
        }
        // tail: connect leaves that do not create a cycle with selected node
        let leaves = m::leaf_ids(&cur_nodes);
        let mut test = cur_nodes.clone();
        let mut new_deps: Vec<String> = Vec::new();
        for l in leaves {
            if l == id {
                continue;
            }
            let mut cand = test.clone();
            if m::connect_nodes(&mut cand, &l, &id).is_ok() {
                new_deps.push(l.clone());
                test = cand;
            }
        }
        if !new_deps.is_empty()
            || cur_nodes
                .iter()
                .find(|x| x.id == id)
                .map(|n| !n.depends_on.is_empty())
                .unwrap_or(false)
        {
            self.push_studio_undo("");
            if let Some(n) = next_nodes.iter_mut().find(|x| x.id == id) {
                n.depends_on = new_deps;
            }
            s.nodes.set(next_nodes);
            self.after_studio_doc_change(true);
        }
    }

    pub fn studio_commit_selected_rename(&self) {
        let s = &self.wf_studio;
        let old_id = s.selected_node.get();
        let new_id = s.sel_id_draft.get().trim().to_string();
        if old_id.is_empty() || new_id == old_id {
            return;
        }
        let mut nodes = s.nodes.get();
        if let Err(e) = m::rename_node(&mut nodes, &old_id, &new_id) {
            self.set_notice(e, "warn");
            return;
        }
        self.push_studio_undo("");
        s.nodes.set(nodes);
        s.positions.update(|p| {
            if let Some(pos) = p.remove(&old_id) {
                p.insert(new_id.clone(), pos);
            }
        });
        self.studio_mutate_ui(|c| {
            c.selected_node = new_id.clone();
            if c.connect_from == old_id {
                c.connect_from = new_id.clone();
            }
            if let Some((f, t)) = c.selected_edge.take() {
                c.selected_edge = Some((
                    if f == old_id { new_id.clone() } else { f },
                    if t == old_id { new_id.clone() } else { t },
                ));
            }
        });
        self.after_studio_doc_change(true);
        self.sync_selected_form();
        self.set_notice("节点 ID 已重命名，所有依赖引用同步更新", "ok");
    }
}
