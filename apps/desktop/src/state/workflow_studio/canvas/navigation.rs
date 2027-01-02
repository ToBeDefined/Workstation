use super::*;

impl Store {
    pub fn studio_zoom_step(&self, factor: f64) {
        let s = &self.wf_studio;
        let vp = s.viewport.get();
        let (px, py, z) = m::zoom_at(
            vp.pan_x,
            vp.pan_y,
            vp.zoom,
            factor,
            s.viewport_w.get() * 0.5,
            s.viewport_h.get() * 0.5,
        );
        self.studio_set_viewport_canonical(px, py, z);
    }

    pub fn studio_zoom_reset(&self) {
        let s = &self.wf_studio;
        let z = s.viewport.get().zoom;
        if z.abs() < 1e-6 {
            return;
        }
        self.studio_zoom_step(1.0 / z);
    }

    pub fn studio_zoom_to(&self, target: f64) {
        let s = &self.wf_studio;
        let z = s.viewport.get().zoom.max(0.05);
        self.studio_zoom_step(target / z);
    }

    pub fn studio_wheel(&self, dx: f32, dy: f32, is_zoom: bool, local_x: f64, local_y: f64) {
        let s = &self.wf_studio;
        let vp = s.viewport.get();
        if is_zoom {
            let factor = (-(dy as f64) * 0.004).exp().clamp(0.82, 1.22);
            let (px, py, z) = m::zoom_at(vp.pan_x, vp.pan_y, vp.zoom, factor, local_x, local_y);
            self.studio_set_viewport_canonical(px, py, z);
        } else if dx != 0.0 || dy != 0.0 {
            self.studio_set_viewport_canonical(vp.pan_x - dx as f64, vp.pan_y - dy as f64, vp.zoom);
        }
    }

    pub fn studio_begin_node_drag(&self, id: &str, page_x: f64, page_y: f64) {
        let s = &self.wf_studio;
        let vp = s.viewport.get();
        let (ox, oy) = s.positions.get().get(id).copied().unwrap_or((0.0, 0.0));
        *self.infra.studio.drag.lock().unwrap() = Some(StudioDragState {
            node_id: id.to_string(),
            is_pan: false,
            start_px: page_x,
            start_py: page_y,
            last_px: page_x,
            last_py: page_y,
            orig_x: ox,
            orig_y: oy,
            orig_pan_x: vp.pan_x,
            orig_pan_y: vp.pan_y,
            moved: false,
            pushed_undo: false,
        });
    }

    pub fn studio_begin_canvas_pan(&self, page_x: f64, page_y: f64) {
        let s = &self.wf_studio;
        let vp = s.viewport.get();
        *self.infra.studio.drag.lock().unwrap() = Some(StudioDragState {
            node_id: String::new(),
            is_pan: true,
            start_px: page_x,
            start_py: page_y,
            last_px: page_x,
            last_py: page_y,
            orig_x: 0.0,
            orig_y: 0.0,
            orig_pan_x: vp.pan_x,
            orig_pan_y: vp.pan_y,
            moved: false,
            pushed_undo: false,
        });
    }

    pub fn studio_mouse_move(
        &self,
        page_x: f64,
        page_y: f64,
        local_x: f64,
        local_y: f64,
        shift: bool,
    ) {
        let s = &self.wf_studio;
        let vp = s.viewport.get();
        let pan_x = vp.pan_x;
        let pan_y = vp.pan_y;
        let z = vp.zoom.max(0.2);
        if !s.connect_from.get().is_empty() {
            s.cursor_g
                .set(((local_x - pan_x) / z, (local_y - pan_y) / z));
        }
        let mut drag_opt = self.infra.studio.drag.lock().unwrap();
        let Some(d) = drag_opt.as_mut() else { return };
        d.last_px = page_x;
        d.last_py = page_y;
        if d.is_pan {
            let nx = d.orig_pan_x + (page_x - d.start_px);
            let ny = d.orig_pan_y + (page_y - d.start_py);
            if (nx - d.orig_pan_x).abs() + (ny - d.orig_pan_y).abs() > 3.0 {
                d.moved = true;
            }
            if (nx - pan_x).abs() > 1e-6 || (ny - pan_y).abs() > 1e-6 {
                self.studio_set_viewport_canonical(nx, ny, vp.zoom);
            }
        } else if !d.node_id.is_empty() {
            let dx = page_x - d.start_px;
            let dy = page_y - d.start_py;
            if dx.abs() + dy.abs() < 2.5 {
                return;
            }
            let gx = if shift {
                d.orig_x + dx / z
            } else {
                m::snap_grid(d.orig_x + dx / z)
            };
            let gy = if shift {
                d.orig_y + dy / z
            } else {
                m::snap_grid(d.orig_y + dy / z)
            };
            let unchanged = s
                .positions
                .get()
                .get(&d.node_id)
                .map(|&(cx, cy)| (cx - gx).abs() < 1e-6 && (cy - gy).abs() < 1e-6)
                .unwrap_or(false);
            if unchanged {
                return;
            }
            d.moved = true;
            if !d.pushed_undo {
                d.pushed_undo = true;
                self.push_studio_undo("");
            }
            let nid = d.node_id.clone();
            s.positions.update(|map| {
                map.insert(nid, (gx, gy));
            });
            if s.mode.get() == "instance" {
                if !s.layout_dirty.get() {
                    s.layout_dirty.set(true);
                }
            } else if !s.draft_dirty.get() {
                s.draft_dirty.set(true);
            }
        }
    }

    pub fn studio_drag_end(&self) {
        let had = self.infra.studio.drag.lock().unwrap().take();
        if let Some(d) = had
            && d.moved
        {
            let s = &self.wf_studio;
            s.undo_epoch.update(|n| *n += 1);
            if !d.is_pan && !d.node_id.is_empty() {
                if s.selected_node.get() == d.node_id {
                    self.sync_selected_pos_inputs();
                }
                if s.mode.get() == "instance" {
                    if !s.layout_dirty.get() {
                        s.layout_dirty.set(true);
                    }
                    self.schedule_studio_layout_save();
                } else {
                    self.studio_on_local_doc_edited(true);
                    if !s.current_tpl_builtin.get() && !s.current_tpl_id.get().is_empty() {
                        self.infra
                            .studio
                            .autosave_due_ms
                            .store(now_ms() + 1200, Ordering::SeqCst);
                    }
                }
            }
        }
    }

    pub fn studio_pan_by(&self, dx: f64, dy: f64) {
        if !dx.is_finite() || !dy.is_finite() || (dx.abs() < 1e-6 && dy.abs() < 1e-6) {
            return;
        }
        let s = &self.wf_studio;
        let vp = s.viewport.get();
        let nx = (vp.pan_x + dx).clamp(-100_000.0, 100_000.0);
        let ny = (vp.pan_y + dy).clamp(-100_000.0, 100_000.0);
        if (nx - vp.pan_x).abs() < 1e-6 && (ny - vp.pan_y).abs() < 1e-6 {
            return;
        }
        self.studio_set_viewport_canonical(nx, ny, vp.zoom);
    }

    pub(in crate::state::workflow_studio) fn commit_selected_node_pos(
        &self,
        nx: f64,
        ny: f64,
        undo_tag: &str,
        sync_inputs: bool,
    ) {
        if !nx.is_finite() || !ny.is_finite() {
            return;
        }
        let s = &self.wf_studio;
        let id = s.selected_node.get();
        if id.is_empty() || !m::node_exists(&s.nodes.get(), &id) {
            return;
        }
        let nx = nx.clamp(-100_000.0, 100_000.0);
        let ny = ny.clamp(-100_000.0, 100_000.0);
        let unchanged = s
            .positions
            .get()
            .get(&id)
            .map(|&(cx, cy)| (cx - nx).abs() < 1e-6 && (cy - ny).abs() < 1e-6)
            .unwrap_or(false);
        if unchanged {
            if sync_inputs {
                self.sync_selected_pos_inputs();
            }
            return;
        }
        self.push_studio_undo(undo_tag);
        let nid = id.clone();
        s.positions.update(|map| {
            map.insert(nid, (nx, ny));
        });
        if s.mode.get() == "instance" {
            if !s.layout_dirty.get() {
                s.layout_dirty.set(true);
            }
            self.schedule_studio_layout_save();
        } else {
            if !s.draft_dirty.get() {
                s.draft_dirty.set(true);
            }
            if !s.layout_dirty.get() {
                s.layout_dirty.set(true);
            }
            self.studio_on_local_doc_edited(true);
            if !s.current_tpl_builtin.get() && !s.current_tpl_id.get().is_empty() {
                self.infra
                    .studio
                    .autosave_due_ms
                    .store(now_ms() + 1200, Ordering::SeqCst);
            }
        }
        if sync_inputs {
            self.sync_selected_pos_inputs();
        }
    }

    pub fn studio_nudge_selected_node(&self, dx: f64, dy: f64, snap: bool) {
        if !dx.is_finite() || !dy.is_finite() {
            return;
        }
        let s = &self.wf_studio;
        let id = s.selected_node.get();
        if id.is_empty() || !m::node_exists(&s.nodes.get(), &id) {
            return;
        }
        let (cx, cy) = s.positions.get().get(&id).copied().unwrap_or((40.0, 40.0));
        let nx = if snap { m::snap_grid(cx + dx) } else { cx + dx };
        let ny = if snap { m::snap_grid(cy + dy) } else { cy + dy };
        self.commit_selected_node_pos(nx, ny, "", true);
    }

    pub fn studio_set_selected_node_pos(&self, x: f64, y: f64) {
        self.commit_selected_node_pos(x, y, "", true);
    }

    pub fn studio_all_edges(&self) -> Vec<(String, String)> {
        let mut edges = Vec::new();
        for n in self.wf_studio.nodes.get() {
            for dep in n.depends_on {
                edges.push((dep, n.id.clone()));
            }
        }
        edges
    }

    pub fn studio_select_edge(&self, from: &str, to: &str) {
        let s = &self.wf_studio;
        let exists = s
            .nodes
            .get()
            .iter()
            .any(|n| n.id == to && n.depends_on.iter().any(|d| d == from));
        if !exists {
            return;
        }
        self.studio_mutate_ui(|c| {
            c.connect_from.clear();
            c.selected_node.clear();
            c.selected_edge = Some((from.to_string(), to.to_string()));
            c.right_tab = "props".into();
        });
        self.sync_selected_form();
    }

    pub fn studio_cycle_edge(&self, delta: isize) {
        let s = &self.wf_studio;
        let edges = self.studio_all_edges();
        if edges.is_empty() {
            self.studio_mutate_ui(|c| c.selected_edge = None);
            return;
        }
        let len = edges.len() as isize;
        let next_idx = match s.selected_edge.get() {
            Some(cur) => {
                if let Some(pos) = edges.iter().position(|e| *e == cur) {
                    (pos as isize + delta).rem_euclid(len) as usize
                } else if delta < 0 {
                    edges.len() - 1
                } else {
                    0
                }
            }
            None => {
                if delta < 0 {
                    edges.len() - 1
                } else {
                    0
                }
            }
        };
        let (from, to) = &edges[next_idx];
        self.studio_select_edge(from, to);
    }

    pub fn studio_cycle_node(&self, delta: isize) {
        let s = &self.wf_studio;
        let nodes = s.nodes.get();
        if nodes.is_empty() {
            return;
        }
        let len = nodes.len() as isize;
        let cur_id = s.selected_node.get();
        let next_idx = if cur_id.is_empty() {
            if delta < 0 { nodes.len() - 1 } else { 0 }
        } else if let Some(pos) = nodes.iter().position(|n| n.id == cur_id) {
            (pos as isize + delta).rem_euclid(len) as usize
        } else if delta < 0 {
            nodes.len() - 1
        } else {
            0
        };
        self.studio_mutate_ui(|c| c.connect_from.clear());
        let next_id = nodes[next_idx].id.clone();
        self.studio_focus_node_on_canvas(&next_id);
    }

    pub fn studio_focus_node_on_canvas(&self, id: &str) {
        let s = &self.wf_studio;
        if let Some(&(x, y)) = s.positions.get().get(id) {
            let vp = s.viewport.get();
            let (px, py) = m::focus_pan(x, y, s.viewport_w.get(), s.viewport_h.get(), vp.zoom);
            self.studio_set_viewport_canonical(px, py, vp.zoom);
        }
        self.studio_select_node_silent(id);
    }

    pub fn studio_locate_issue(&self, node_id: &str) {
        if node_id.is_empty() {
            return;
        }
        let s = &self.wf_studio;
        let focus = s.positions.get().get(node_id).copied().map(|(x, y)| {
            let vp = s.viewport.get();
            let (px, py) = m::focus_pan(x, y, s.viewport_w.get(), s.viewport_h.get(), vp.zoom);
            (px, py, vp.zoom)
        });
        self.studio_mutate_ui(|c| {
            c.selected_node = node_id.to_string();
            c.selected_edge = None;
            if let Some((px, py, z)) = focus {
                c.pan_x = px;
                c.pan_y = py;
                c.zoom = z;
            }
        });
        self.sync_selected_form();
    }
}
