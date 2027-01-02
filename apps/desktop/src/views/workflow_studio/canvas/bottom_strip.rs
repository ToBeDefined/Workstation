use crate::state::Store;
use crate::theme as t;
use crate::ui_kit as k;
use crate::views::workflow_studio::format_min_sec;
use nsh_core::prelude::*;

pub(super) fn canvas_bottom_strip(st: Store) -> View {
    let s = st.wf_studio.clone();
    view()
        .w_full()
        .h(px(36.0))
        .flex_none()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .px(px(8.0))
        .test_id("studio-canvas-bottom-strip")
        .bg(t::bg_side())
        .border_t(px(1.0))
        .border_color(t::hairline())
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .overflow_hidden()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(when(
                    {
                        let sig = s.connect_from;
                        move || !sig.get().is_empty()
                    },
                    {
                        let c = st.clone();
                        move || {
                            let sc = c.clone();
                            view()
                                .flex_1()
                                .min_w(px(0.0))
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(view().flex_none().child(k::pill("连线模式", "accent")))
                                .child(
                                    view()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .overflow_hidden()
                                        .child(
                                            text({
                                                let s = c.wf_studio.clone();
                                                move || {
                                                    let from = s.connect_from.get();
                                                    let title = s
                                                        .nodes
                                                        .get()
                                                        .into_iter()
                                                        .find(|n| n.id == from)
                                                        .map(|n| n.title)
                                                        .unwrap_or(from);
                                                    k::sh(format!(
                                                        "从「{}」→ 点击目标节点或左圆点完成",
                                                        title
                                                    ))
                                                }
                                            })
                                            .text_size(px(11.0))
                                            .text_color(t::accent_soft())
                                            .truncate()
                                            .whitespace_nowrap()
                                            .number_of_lines(1),
                                        ),
                                )
                                .child(
                                    k::btn_small(
                                        "取消 (Esc)",
                                        k::BtnKind::Ghost,
                                        "studio-cancel-connect",
                                        move || sc.studio_cancel_connect(),
                                    )
                                    .flex_none(),
                                )
                                .into_element()
                        }
                    },
                ))
                .child(when(
                    {
                        let sig = s.connect_from;
                        let esig = s.selected_edge;
                        move || sig.get().is_empty() && esig.get().is_some()
                    },
                    {
                        let c = st.clone();
                        move || {
                            let sc = c.clone();
                            view()
                                .flex_1()
                                .min_w(px(0.0))
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(view().flex_none().child(k::pill("已选连线", "accent")))
                                .child(
                                    view()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .overflow_hidden()
                                        .child(
                                            text({
                                                let esig = c.wf_studio.selected_edge;
                                                move || {
                                                    esig.get()
                                                        .map(|(f, t)| {
                                                            k::sh(format!("{} → {}", f, t))
                                                        })
                                                        .unwrap_or_else(|| k::sh(""))
                                                }
                                            })
                                            .text_size(px(11.0))
                                            .text_color(t::text_sec())
                                            .truncate()
                                            .whitespace_nowrap()
                                            .number_of_lines(1),
                                        ),
                                )
                                .child(
                                    k::btn_small(
                                        "删除连线 (Del)",
                                        k::BtnKind::Danger,
                                        "studio-delete-edge-btn",
                                        move || sc.studio_delete_selected_edge(),
                                    )
                                    .flex_none(),
                                )
                                .into_element()
                        }
                    },
                ))
                .child(when(
                    {
                        let s = s.clone();
                        move || s.connect_from.get().is_empty() && s.selected_edge.get().is_none()
                    },
                    {
                        let s = s.clone();
                        move || {
                            view()
                                .flex_1()
                                .min_w(px(0.0))
                                .overflow_hidden()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    text({
                                        let s = s.clone();
                                        move || {
                                            let v = s.validation.get();
                                            k::sh(format!(
                                                "{} 节点 · {} 连线 · {} 层 · 关键路径 {} · 链路超时上限 {}",
                                                v.stats.node_count,
                                                v.stats.edge_count,
                                                v.stats.layer_count,
                                                v.stats.critical_path_length,
                                                format_min_sec(v.stats.estimated_timeout_sec),
                                            ))
                                        }
                                    })
                                    .text_size(px(10.5))
                                    .font_family("SF Mono, Menlo, monospace")
                                    .text_color(t::text_muted())
                                    .truncate()
                                    .whitespace_nowrap()
                                    .number_of_lines(1),
                                )
                                .into_element()
                        }
                    },
                )),
        )
        .child(
            view()
                .flex_none()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(
                    view()
                        .flex_none()
                        .flex_row()
                        .items_center()
                        .gap(px(2.0))
                        .role(AccessibilityRole::Group)
                        .label(k::sh("画布平移控制"))
                        .child(
                            k::icon_button(
                                None,
                                "←",
                                "向左平移画布",
                                k::BtnKind::Ghost,
                                "btn-studio-pan-left",
                                {
                                    let c = st.clone();
                                    move || c.studio_pan_by(64.0, 0.0)
                                },
                            )
                            .px(px(4.0))
                            .py(px(2.0)),
                        )
                        .child(
                            k::icon_button(
                                None,
                                "↑",
                                "向上平移画布",
                                k::BtnKind::Ghost,
                                "btn-studio-pan-up",
                                {
                                    let c = st.clone();
                                    move || c.studio_pan_by(0.0, 64.0)
                                },
                            )
                            .px(px(4.0))
                            .py(px(2.0)),
                        )
                        .child(
                            k::icon_button(
                                None,
                                "↓",
                                "向下平移画布",
                                k::BtnKind::Ghost,
                                "btn-studio-pan-down",
                                {
                                    let c = st.clone();
                                    move || c.studio_pan_by(0.0, -64.0)
                                },
                            )
                            .px(px(4.0))
                            .py(px(2.0)),
                        )
                        .child(
                            k::icon_button(
                                None,
                                "→",
                                "向右平移画布",
                                k::BtnKind::Ghost,
                                "btn-studio-pan-right",
                                {
                                    let c = st.clone();
                                    move || c.studio_pan_by(-64.0, 0.0)
                                },
                            )
                            .px(px(4.0))
                            .py(px(2.0)),
                        )
                        .child(
                            k::icon_button(
                                None,
                                "◎",
                                "居中适应画布",
                                k::BtnKind::Ghost,
                                "btn-studio-pan-fit",
                                {
                                    let c = st.clone();
                                    move || c.studio_fit_canvas()
                                },
                            )
                            .px(px(4.0))
                            .py(px(2.0)),
                        ),
                )
                .child(
                    view()
                        .flex_none()
                        .flex_row()
                        .items_center()
                        .gap(px(2.0))
                        .role(AccessibilityRole::Group)
                        .label(k::sh("连线切换控制"))
                        .child(
                            k::icon_button(
                                None,
                                "‹",
                                "上一条连线",
                                k::BtnKind::Ghost,
                                "btn-studio-edge-prev",
                                {
                                    let c = st.clone();
                                    move || c.studio_cycle_edge(-1)
                                },
                            )
                            .px(px(4.0))
                            .py(px(2.0)),
                        )
                        .child(
                            k::icon_button(
                                None,
                                "›",
                                "下一条连线",
                                k::BtnKind::Ghost,
                                "btn-studio-edge-next",
                                {
                                    let c = st.clone();
                                    move || c.studio_cycle_edge(1)
                                },
                            )
                            .px(px(4.0))
                            .py(px(2.0)),
                        ),
                )
                .child(
                    k::btn_small(
                        "缩略图",
                        k::BtnKind::Ghost,
                        "btn-studio-toggle-minimap",
                        {
                            let c = st.clone();
                            move || c.studio_toggle_minimap()
                        },
                    )
                    .flex_none(),
                ),
        )
}
