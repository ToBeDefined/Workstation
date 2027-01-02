use crate::state::Store;
use crate::studio_model as m;
use crate::theme as t;
use nsh_core::prelude::*;

fn edge_color_for_node(pal: &t::Palette, from_status: &str, is_selected: bool) -> Hsla {
    if is_selected {
        return t::hsla(pal.accent);
    }
    match from_status {
        "done" => t::hsla_op(pal.ok, 0.78),
        "waiting_gate" => t::hsla_op(pal.warn, 0.85),
        "failed" => t::hsla_op(pal.bad, 0.85),
        _ => t::hsla_op(pal.accent, 0.52),
    }
}

fn paint_one_edge(
    pal: &t::Palette,
    p_in: Painter,
    from: (f64, f64),
    to: (f64, f64),
    is_sel: bool,
    from_status: &str,
) -> Painter {
    let (x1, y1) = from;
    let (x2, y2) = to;
    let mut p = p_in;
    let sx = (x1 + m::NODE_W) as f32;
    let sy = (y1 + m::NODE_H * 0.5) as f32;
    let tx = x2 as f32;
    let ty = (y2 + m::NODE_H * 0.5) as f32;
    let (c1, c2) = m::bezier_controls(
        x1 + m::NODE_W,
        y1 + m::NODE_H * 0.5,
        x2,
        y2 + m::NODE_H * 0.5,
    );
    let col = edge_color_for_node(pal, from_status, is_sel);

    if is_sel {
        p = p
            .begin_path()
            .move_to(sx, sy)
            .bezier_curve_to(
                point(px(c1.0 as f32), px(c1.1 as f32)),
                point(px(c2.0 as f32), px(c2.1 as f32)),
                point(px(tx), px(ty)),
            )
            .stroke_color(t::hsla_op(pal.accent, 0.2))
            .line_width(10.0)
            .stroke();
    }

    let dashed = from_status == "waiting_gate";
    p = p.begin_path().move_to(sx, sy).bezier_curve_to(
        point(px(c1.0 as f32), px(c1.1 as f32)),
        point(px(c2.0 as f32), px(c2.1 as f32)),
        point(px(tx), px(ty)),
    );
    if dashed {
        p = p.line_dash(&[px(7.0), px(5.0)]);
    }
    p = p
        .stroke_color(col)
        .line_width(if is_sel { 2.8 } else { 1.9 })
        .stroke();
    if dashed {
        p = p.line_dash(&[]);
    }

    let dx = (tx - c2.0 as f32).max(1.0);
    let dy = ty - c2.1 as f32;
    let len = (dx * dx + dy * dy).sqrt().max(1.0);
    let ux = dx / len;
    let uy = dy / len;
    let tip_x = tx - ux * 2.0;
    let tip_y = ty - uy * 2.0;
    let base_x = tip_x - ux * 9.5;
    let base_y = tip_y - uy * 9.5;
    let left_x = base_x - uy * 4.6;
    let left_y = base_y + ux * 4.6;
    let right_x = base_x + uy * 4.6;
    let right_y = base_y - ux * 4.6;
    p.begin_path()
        .move_to(tip_x, tip_y)
        .line_to(left_x, left_y)
        .line_to(right_x, right_y)
        .close_path()
        .fill_color(col)
        .fill()
}

pub(super) fn studio_grid_painter(st: Store) -> Painter {
    let s = st.wf_studio.clone();
    let pal = t::current();
    let vp = s.viewport.get();
    let pan_x = vp.pan_x;
    let pan_y = vp.pan_y;
    let z = vp.zoom.max(0.2) as f32;
    let vw = s.viewport_w.get() as f32;
    let vh = s.viewport_h.get() as f32;

    let mut step = 28.0 * z;
    while step < 18.0 {
        step *= 2.0;
    }
    let ox = (pan_x as f32).rem_euclid(step);
    let oy = (pan_y as f32).rem_euclid(step);

    let mut p = Painter::new()
        .stroke_color(t::hsla_op(
            pal.border,
            if pal.is_light { 0.85 } else { 0.9 },
        ))
        .line_width(2.0)
        .line_dash(&[px(2.0), px(step - 2.0)]);

    if ox < vw {
        let mut gy = oy;
        while gy < vh {
            let y = gy + 1.0;
            p = p.begin_path().move_to(ox, y).line_to(vw, y).stroke();
            gy += step;
        }
    }
    p
}

pub(super) fn studio_edges_painter(st: Store) -> Painter {
    let s = st.wf_studio.clone();
    let pal = t::current();
    let vp = s.viewport.get();
    let pan_x = vp.pan_x;
    let pan_y = vp.pan_y;
    let z = vp.zoom.max(0.2) as f32;
    let positions = s.positions.get();
    let _ = s.topology_epoch.get();
    let nodes = s.nodes.get_untracked();
    let selected_edge = s.selected_edge.get();
    let connect_from = s.connect_from.get();
    let cursor_g = s.cursor_g.get();
    let is_instance = s.mode.get() == "instance";
    let rt = s.runtime_map.get();

    let mut p = Painter::new()
        .save()
        .translate(pan_x as f32, pan_y as f32)
        .scale(z, z);

    for n in &nodes {
        for d in &n.depends_on {
            let Some(&(x1, y1)) = positions.get(d.as_str()) else {
                continue;
            };
            let Some(&(x2, y2)) = positions.get(&n.id) else {
                continue;
            };
            let is_sel = selected_edge
                .as_ref()
                .map(|(a, b)| a == d && b == &n.id)
                .unwrap_or(false);
            let from_st = if is_instance {
                rt.get(d.as_str()).map(|r| r.status.as_str()).unwrap_or("")
            } else {
                ""
            };
            p = paint_one_edge(&pal, p, (x1, y1), (x2, y2), is_sel, from_st);
        }
    }

    // Live connect preview dashed bezier from source port to cursor.
    if !connect_from.is_empty()
        && let Some(&(x1, y1)) = positions.get(&connect_from)
    {
        let sx = (x1 + m::NODE_W) as f32;
        let sy = (y1 + m::NODE_H * 0.5) as f32;
        let ex = cursor_g.0 as f32;
        let ey = cursor_g.1 as f32;
        let (c1, c2) =
            m::bezier_controls(x1 + m::NODE_W, y1 + m::NODE_H * 0.5, cursor_g.0, cursor_g.1);
        p = p
            .begin_path()
            .move_to(sx, sy)
            .bezier_curve_to(
                point(px(c1.0 as f32), px(c1.1 as f32)),
                point(px(c2.0 as f32), px(c2.1 as f32)),
                point(px(ex), px(ey)),
            )
            .line_dash(&[px(6.0), px(4.0)])
            .stroke_color(t::hsla(pal.accent))
            .line_width(2.2)
            .stroke()
            .line_dash(&[]);
        p = p
            .begin_path()
            .arc(ex, ey, 5.0, 0.0, std::f32::consts::TAU)
            .fill_color(t::hsla(pal.accent))
            .fill();
    }

    p.restore()
}

pub(super) fn minimap_painter(st: Store) -> Painter {
    let s = st.wf_studio.clone();
    let pal = t::current();
    let positions = s.positions.get();
    let _ = s.topology_epoch.get();
    let nodes = s.nodes.get_untracked();
    let mut p = Painter::new();

    // Compute graph bounds of all nodes and map into a 136x76 box.
    let mut min_x = 0.0f64;
    let mut min_y = 0.0f64;
    let mut max_x = 400.0f64;
    let mut max_y = 300.0f64;
    for &(x, y) in positions.values() {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x + m::NODE_W);
        max_y = max_y.max(y + m::NODE_H);
    }
    let bw = (max_x - min_x).max(1.0);
    let bh = (max_y - min_y).max(1.0);
    let sc = (136.0 / bw).min(76.0 / bh) as f32;
    let off_x = (136.0 - (bw as f32) * sc) * 0.5 - (min_x as f32) * sc;
    let off_y = (76.0 - (bh as f32) * sc) * 0.5 - (min_y as f32) * sc;

    p = p.fill_color(t::hsla_op(pal.accent, 0.55));
    for n in &nodes {
        if let Some(&(x, y)) = positions.get(&n.id) {
            let rx = x as f32 * sc + off_x;
            let ry = y as f32 * sc + off_y;
            p = p.fill_rect(
                rx,
                ry,
                (m::NODE_W as f32 * sc).max(2.0),
                (m::NODE_H as f32 * sc).max(2.0),
            );
        }
    }
    p
}

pub(super) fn minimap_jump(st: &Store, local_x: f32, local_y: f32) {
    st.studio_minimap_jump_at(local_x as f64, local_y as f64);
}
