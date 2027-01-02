use crate::state::Store;
use crate::studio_model as m;
use crate::theme as t;
use crate::types::status_tone;
use crate::ui_kit as k;
use nsh_core::prelude::*;
use serde_json::Value;

mod bottom_strip;
mod node_card;
mod painters;

use bottom_strip::canvas_bottom_strip;
use node_card::node_card;
use painters::{minimap_jump, minimap_painter, studio_edges_painter, studio_grid_painter};

#[derive(Debug, Clone, PartialEq)]
struct MinimapJumpItem {
    id: String,
    title: String,
    selected: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StudioCardItem {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub kind_label: String,
    pub subline: String,
    pub meta_line: String,
    pub depends_count: usize,
    pub selected: bool,
    pub connect_src: bool,
    pub status_text: String,
    pub status_tone: String,
    pub has_issue_err: bool,
    pub has_issue_warn: bool,
}

pub(in super::super) fn canvas_area(st: Store) -> View {
    let s = st.wf_studio.clone();

    let items_src = {
        let s = s.clone();
        move || {
            let _ = s.card_render_epoch.get();
            let nodes = s.nodes.get_untracked();
            let sel = s.selected_node.get();
            let cf = s.connect_from.get();
            let is_inst = s.mode.get() == "instance";
            let rt = s.runtime_map.get();
            let (err_list, warn_list) = s.validation_badges.get();
            let err_ids: std::collections::HashSet<&str> =
                err_list.iter().map(String::as_str).collect();
            let warn_ids: std::collections::HashSet<&str> =
                warn_list.iter().map(String::as_str).collect();

            nodes
                .iter()
                .map(|n| {
                    let subline = match n.kind.as_str() {
                        "command" => {
                            if let Some(c) = n.command.as_deref().filter(|s| !s.trim().is_empty()) {
                                format!("$ {}", c.replace('\n', " "))
                            } else if !n.verify_commands.is_empty() {
                                format!("$ {}", n.verify_commands[0])
                            } else {
                                "继承父任务验收命令".to_string()
                            }
                        }
                        "agent" => n
                            .goal
                            .as_deref()
                            .filter(|s| !s.trim().is_empty())
                            .map(|g| g.lines().next().unwrap_or("").to_string())
                            .unwrap_or_else(|| "完成节点职责".into()),
                        "mobile" => {
                            let plat = m::mobile_str(&n.mobile, "platform");
                            let steps_n = n
                                .mobile
                                .as_ref()
                                .and_then(|x| x.get("steps"))
                                .and_then(Value::as_array)
                                .map(|a| a.len())
                                .unwrap_or(0);
                            format!(
                                "{} · {} 步 UI 断言",
                                if plat == "android" { "Android" } else { "iOS" },
                                steps_n
                            )
                        }
                        _ => n
                            .goal
                            .as_deref()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or("人工审批卡点")
                            .lines()
                            .next()
                            .unwrap_or("人工审批卡点")
                            .to_string(),
                    };
                    let meta_line = {
                        let mut parts = vec![format!("{}m", n.effective_timeout_sec() / 60)];
                        let ar = n.effective_auto_retry();
                        if ar > 0 {
                            parts.push(format!("↻{}", ar));
                        }
                        if n.is_locked_flag() {
                            parts.push("锁定".into());
                        }
                        if n.is_optional() {
                            parts.push("可选".into());
                        }
                        parts.join(" · ")
                    };
                    let (status_text, status_tone) = if is_inst {
                        if let Some(r) = rt.get(&n.id) {
                            if r.blocked_by_child_gate {
                                ("子门禁待裁决".to_string(), "warn".to_string())
                            } else if n.kind == "gate" && r.status == "waiting_gate" {
                                ("待审批".to_string(), "warn".to_string())
                            } else {
                                (
                                    crate::state::node_status_zh(&r.status),
                                    status_tone(&r.status).to_string(),
                                )
                            }
                        } else {
                            ("待执行".to_string(), "muted".to_string())
                        }
                    } else {
                        (String::new(), String::new())
                    };
                    StudioCardItem {
                        id: n.id.clone(),
                        title: if n.title.trim().is_empty() {
                            n.id.clone()
                        } else {
                            n.title.clone()
                        },
                        kind: n.kind.clone(),
                        kind_label: m::node_kind_label_zh(&n.kind).to_string(),
                        subline,
                        meta_line,
                        depends_count: n.depends_on.len(),
                        selected: sel == n.id,
                        connect_src: cf == n.id,
                        status_text,
                        status_tone,
                        has_issue_err: err_ids.contains(n.id.as_str()),
                        has_issue_warn: !err_ids.contains(n.id.as_str())
                            && warn_ids.contains(n.id.as_str()),
                    }
                })
                .collect::<Vec<StudioCardItem>>()
        }
    };

    view()
        .flex_1()
        .h_full()
        .flex_col()
        .overflow_hidden()
        .bg(t::bg())
        .child(
            view()
                .flex_1()
                .w_full()
                .relative()
                .overflow_hidden()
                .test_id("studio-canvas-area")
                .on_layout({
                    let st_v = st.clone();
                    move |b: &Bounds<Points>| {
                        let w = b.size.width.0 as f64;
                        let h = b.size.height.0 as f64;
                        st_v.studio_set_studio_viewport(w, h);
                    }
                })
                .on_mouse_move({
                    let st_m = st.clone();
                    move |e: &MouseEvent| {
                        st_m.studio_mouse_move(
                            e.page_position.x.0 as f64,
                            e.page_position.y.0 as f64,
                            e.position.x.0 as f64,
                            e.position.y.0 as f64,
                            e.modifiers.shift,
                        );
                    }
                })
                .on_mouse_up({
                    let st_m = st.clone();
                    move |_e: &MouseEvent| st_m.studio_drag_end()
                })
                .on_press_up({
                    let st_m = st.clone();
                    move |_e: &PressEvent| st_m.studio_drag_end()
                })
                .on_wheel({
                    let st_w = st.clone();
                    move |e: &WheelEvent| {
                        let d = e.delta.points(px(20.0));
                        st_w.studio_wheel(
                            d.x.0,
                            d.y.0,
                            e.modifiers.ctrl || e.modifiers.cmd,
                            e.position.x.0 as f64,
                            e.position.y.0 as f64,
                        );
                    }
                })
                .on_drop({
                    let st_d = st.clone();
                    move |e: &DragEvent| {
                        if let Some(kind) = e.value.downcast_ref::<String>() {
                            st_d.studio_drop_palette_on_canvas(
                                kind,
                                e.position.x.0 as f64,
                                e.position.y.0 as f64,
                            );
                        }
                    }
                })
                .child(
                    canvas({
                        let st_g = st.clone();
                        move || studio_grid_painter(st_g.clone())
                    })
                    .absolute()
                    .inset(px(0.0))
                    .w_full()
                    .h_full()
                    .test_id("studio-canvas-grid"),
                )
                .child(
                    canvas({
                        let st_p = st.clone();
                        move || studio_edges_painter(st_p.clone())
                    })
                    .absolute()
                    .inset(px(0.0))
                    .w_full()
                    .h_full()
                    .test_id("studio-canvas-drawing")
                    .role(AccessibilityRole::Region)
                    .label(k::sh("工作流编排画布"))
                    .on_press({
                        let st_c = st.clone();
                        move |e: &PressEvent| {
                            st_c.studio_canvas_press(e.position.x.0 as f64, e.position.y.0 as f64)
                        }
                    })
                    .on_press_down({
                        let st_c = st.clone();
                        move |e: &PressEvent| {
                            st_c.studio_begin_canvas_pan(
                                e.page_position.x.0 as f64,
                                e.page_position.y.0 as f64,
                            )
                        }
                    }),
                )
                .child(each(items_src, |item: &StudioCardItem| item.id.clone(), {
                    let st_cards = st.clone();
                    move |item: ReadSignal<StudioCardItem>, _| -> AnyElement {
                        node_card(st_cards.clone(), item).into_element()
                    }
                }))
                .child(when(
                    {
                        let sig = s.minimap_open;
                        move || sig.get() && !s.positions.get().is_empty()
                    },
                    {
                        let cb = st.clone();
                        move || {
                            let st_mm = cb.clone();
                            let st_cv = cb.clone();
                            let st_fit = cb.clone();
                            let jump_items_src = {
                                let s = cb.wf_studio.clone();
                                move || {
                                    let sel = s.selected_node.get();
                                    s.nodes
                                        .get()
                                        .into_iter()
                                        .map(|n| {
                                            let title = if n.title.trim().is_empty() {
                                                n.id.clone()
                                            } else {
                                                n.title
                                            };
                                            MinimapJumpItem {
                                                selected: sel == n.id,
                                                id: n.id,
                                                title,
                                            }
                                        })
                                        .collect::<Vec<MinimapJumpItem>>()
                                }
                            };
                            view()
                                .absolute()
                                .right(px(14.0))
                                .bottom(px(14.0))
                                .p(px(6.0))
                                .rounded(px(10.0))
                                .bg(t::card())
                                .border(px(1.0))
                                .border_color(t::border())
                                .shadow_sm()
                                .flex_row()
                                .items_stretch()
                                .gap(px(6.0))
                                .test_id("studio-minimap-overlay")
                                .role(AccessibilityRole::Region)
                                .label(k::sh("工作流缩略图与节点跳转"))
                                .child(
                                    view()
                                        .w(px(112.0))
                                        .h(px(76.0))
                                        .flex_col()
                                        .gap(px(2.0))
                                        .overflow_hidden()
                                        .child(
                                            view()
                                                .w_full()
                                                .flex_none()
                                                .flex_row()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(2.0))
                                                .child(
                                                    text("缩略图")
                                                        .text_size(px(10.0))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(t::text_muted())
                                                        .number_of_lines(1),
                                                )
                                                .child(
                                                    k::icon_button(
                                                        None,
                                                        "适应",
                                                        "缩略图适应画布",
                                                        k::BtnKind::Ghost,
                                                        "studio-minimap-fit",
                                                        move || st_fit.studio_fit_canvas(),
                                                    )
                                                    .px(px(4.0))
                                                    .py(px(1.0)),
                                                ),
                                        )
                                        .child(
                                            scroll()
                                                .flex_1()
                                                .w_full()
                                                .child(
                                                    view()
                                                        .w_full()
                                                        .flex_col()
                                                        .gap(px(2.0))
                                                        .role(AccessibilityRole::Group)
                                                        .label(k::sh("缩略图节点跳转列表"))
                                                        .child(each(
                                                            jump_items_src,
                                                            |item: &MinimapJumpItem| {
                                                                item.id.clone()
                                                            },
                                                            {
                                                                let st_jump = cb.clone();
                                                                move |item: ReadSignal<
                                                                    MinimapJumpItem,
                                                                >,
                                                                      _|
                                                                      -> AnyElement {
                                                                    let nid = item.get().id.clone();
                                                                    let st_j = st_jump.clone();
                                                                    k::interactive_row(
                                                                        &format!(
                                                                            "studio-minimap-jump-{}",
                                                                            nid
                                                                        ),
                                                                        move || {
                                                                            st_j.studio_focus_node_on_canvas(
                                                                                &nid,
                                                                            )
                                                                        },
                                                                    )
                                                                    .w_full()
                                                                    .px(px(4.0))
                                                                    .py(px(1.5))
                                                                    .rounded(px(4.0))
                                                                    .bg(move || {
                                                                        if item.get().selected {
                                                                            t::seg_active()
                                                                        } else {
                                                                            t::hover_tint(0.0)
                                                                        }
                                                                    })
                                                                    .border(px(1.0))
                                                                    .border_color(move || {
                                                                        if item.get().selected {
                                                                            t::accent_soft()
                                                                        } else {
                                                                            t::hover_tint(0.0)
                                                                        }
                                                                    })
                                                                    .selected(move || {
                                                                        item.get().selected
                                                                    })
                                                                    .accessibility_label(
                                                                        move || {
                                                                            Some(k::sh(format!(
                                                                                "定位到节点 {}",
                                                                                item.get().title
                                                                            )))
                                                                        },
                                                                    )
                                                                    .child(
                                                                        text(move || {
                                                                            k::sh(
                                                                                item.get()
                                                                                    .title
                                                                                    .clone(),
                                                                            )
                                                                        })
                                                                        .text_size(px(9.5))
                                                                        .text_color(move || {
                                                                            if item.get().selected {
                                                                                t::accent_soft()
                                                                            } else {
                                                                                t::text_sec()
                                                                            }
                                                                        })
                                                                        .truncate()
                                                                        .whitespace_nowrap()
                                                                        .number_of_lines(1),
                                                                    )
                                                                    .into_element()
                                                                }
                                                            },
                                                        )),
                                                ),
                                        ),
                                )
                                .child(
                                    canvas(move || minimap_painter(st_cv.clone()))
                                        .w(px(136.0))
                                        .h(px(76.0))
                                        .cursor_pointer()
                                        .test_id("studio-minimap")
                                        .role(AccessibilityRole::Image)
                                        .label(k::sh("工作流画布缩略图"))
                                        .on_press(move |e: &PressEvent| {
                                            minimap_jump(&st_mm, e.position.x.0, e.position.y.0);
                                        }),
                                )
                                .into_element()
                        }
                    },
                )),
        )
        .child(canvas_bottom_strip(st.clone()))
}
