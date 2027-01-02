use super::card_section;
use crate::state::Store;
use crate::theme as t;
use crate::ui_kit as k;
use nsh_core::prelude::*;

pub(super) fn edge_props_view(st: Store) -> View {
    view()
        .flex_col()
        .gap(px(10.0))
        .p(px(12.0))
        .w_full()
        .child(k::heading("连线依赖详情", t::typography::SIZE_MD))
        .child(
            card_section()
                .child(k::mono_label(text_edge_str(&st), 12.0, t::accent_soft()))
                .child(k::text_label("箭头起点（源节点）完成或跳过后，目标节点才进入待调度集合。删除此连线仅解除前置依赖关系，不删除节点。", 11.0, t::text_muted())),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(
                    k::icon_button(
                        None,
                        "← 上一条",
                        "选择上一条连线",
                        k::BtnKind::Secondary,
                        "studio-edge-props-prev",
                        {
                            let c = st.clone();
                            move || c.studio_cycle_edge(-1)
                        },
                    )
                    .px(px(8.0))
                    .py(px(4.0)),
                )
                .child(
                    k::icon_button(
                        None,
                        "下一条 →",
                        "选择下一条连线",
                        k::BtnKind::Secondary,
                        "studio-edge-props-next",
                        {
                            let c = st.clone();
                            move || c.studio_cycle_edge(1)
                        },
                    )
                    .px(px(8.0))
                    .py(px(4.0)),
                ),
        )
        .child(
            k::btn_small("删除此连线", k::BtnKind::Danger, "inspector-delete-edge", {
                let c = st.clone(); move || c.studio_delete_selected_edge()
            })
            .self_start(),
        )
        .child(k::btn_small("取消选中", k::BtnKind::Ghost, "studio-deselect-edge", { let c = st.clone(); move || c.studio_clear_selected_edge_ui() }).self_start())
}

#[derive(Debug, Clone, PartialEq)]
struct EdgePickerItem {
    key: String,
    from: String,
    to: String,
    label: String,
    selected: bool,
}

pub(super) fn edge_picker_card(st: Store) -> View {
    let edges_src = {
        let c = st.clone();
        move || {
            let sel = c.wf_studio.selected_edge.get();
            c.studio_all_edges()
                .into_iter()
                .map(|(from, to)| {
                    let selected = sel.as_ref() == Some(&(from.clone(), to.clone()));
                    let label = format!("{} → {}", from, to);
                    let key = format!("{}->{}", from, to);
                    EdgePickerItem {
                        key,
                        from,
                        to,
                        label,
                        selected,
                    }
                })
                .collect::<Vec<EdgePickerItem>>()
        }
    };

    card_section()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(k::field_label("连线选择（单击定位）"))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            k::icon_button(
                                None,
                                "‹",
                                "上一条连线",
                                k::BtnKind::Secondary,
                                "studio-inspector-edge-prev",
                                {
                                    let c = st.clone();
                                    move || c.studio_cycle_edge(-1)
                                },
                            )
                            .px(px(6.0))
                            .py(px(2.5)),
                        )
                        .child(
                            k::icon_button(
                                None,
                                "›",
                                "下一条连线",
                                k::BtnKind::Secondary,
                                "studio-inspector-edge-next",
                                {
                                    let c = st.clone();
                                    move || c.studio_cycle_edge(1)
                                },
                            )
                            .px(px(6.0))
                            .py(px(2.5)),
                        ),
                ),
        )
        .child(when(
            {
                let c = st.clone();
                move || c.studio_all_edges().is_empty()
            },
            || k::text_label("当前画布暂无连线。", 10.8, t::text_muted()).into_element(),
        ))
        .child(
            view()
                .w_full()
                .flex_col()
                .gap(px(4.0))
                .role(AccessibilityRole::Group)
                .label(k::sh("工作流连线列表"))
                .child(each(edges_src, |item: &EdgePickerItem| item.key.clone(), {
                    let st_e = st.clone();
                    move |item: ReadSignal<EdgePickerItem>, _| -> AnyElement {
                        let it = item.get();
                        let from = it.from.clone();
                        let to = it.to.clone();
                        let tid = format!("studio-edge-item-{}-{}", from, to);
                        let c = st_e.clone();
                        k::interactive_row(&tid, move || c.studio_select_edge(&from, &to))
                            .w_full()
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(px(6.0))
                            .bg(move || {
                                if item.get().selected {
                                    t::seg_active()
                                } else {
                                    t::well()
                                }
                            })
                            .border(px(1.0))
                            .border_color(move || {
                                if item.get().selected {
                                    t::accent_soft()
                                } else {
                                    t::hairline()
                                }
                            })
                            .selected(move || item.get().selected)
                            .accessibility_label(move || {
                                Some(k::sh(format!("选择连线 {}", item.get().label)))
                            })
                            .child(
                                text(move || k::sh(item.get().label.clone()))
                                    .text_size(px(11.0))
                                    .font_family("SF Mono, Menlo, monospace")
                                    .text_color(t::text_sec())
                                    .truncate()
                                    .whitespace_nowrap()
                                    .number_of_lines(1),
                            )
                            .into_element()
                    }
                })),
        )
}

fn text_edge_str(st: &Store) -> String {
    st.wf_studio
        .selected_edge
        .get()
        .map(|(f, t)| format!("{}  →  {}", f, t))
        .unwrap_or_default()
}
