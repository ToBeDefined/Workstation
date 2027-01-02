use super::card_section;
use super::node_fields::{
    agent_fields, command_fields, deps_fields, gate_fields, mobile_fields, policy_fields,
};
use super::runtime_card::runtime_node_card;
use crate::state::Store;
use crate::theme as t;
use crate::ui_copy;
use crate::ui_kit as k;
use nsh_core::prelude::*;

pub(super) fn node_props_view(st: Store, window_id: &str) -> View {
    let win_np = window_id.to_string();
    let s = st.wf_studio.clone();
    view()
        .flex_col()
        .gap(px(10.0))
        .p(px(12.0))
        .w_full()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(k::heading("节点属性", t::typography::SIZE_MD))
                .child(k::btn_small(
                    "取消选中",
                    k::BtnKind::Ghost,
                    "studio-deselect-node",
                    {
                        let c = st.clone();
                        move || c.studio_clear_selected_node_ui()
                    },
                )),
        )
        .child(k::labeled_text_field_on_change(
            ui_copy::STUDIO_FIELD_NODE_TITLE,
            s.sel_title,
            "输入清晰可读的节点名称",
            "studio-ins-title",
            false,
            33.0,
            {
                let c = st.clone();
                move |v| c.studio_set_sel_title(v)
            },
        ))
        .child(
            view()
                .flex_col()
                .gap(px(5.0))
                .child(k::field_label(ui_copy::STUDIO_FIELD_NODE_KIND))
                .child(k::select_pills(
                    &[
                        ("agent", "智能体"),
                        ("command", "命令"),
                        ("mobile", "移动端"),
                        ("gate", "门禁"),
                    ],
                    s.sel_kind.read_only(),
                    {
                        let c = st.clone();
                        move |v| c.studio_set_sel_kind(&v)
                    },
                    "studio-kind-",
                )),
        )
        .child(when(
            {
                let sig = s.sel_kind;
                move || sig.get() == "agent"
            },
            {
                let cb = st.clone();
                move || agent_fields(cb.clone()).into_element()
            },
        ))
        .child(when(
            {
                let sig = s.sel_kind;
                move || sig.get() == "command"
            },
            {
                let cb = st.clone();
                move || command_fields(cb.clone()).into_element()
            },
        ))
        .child(when(
            {
                let sig = s.sel_kind;
                move || sig.get() == "mobile"
            },
            {
                let cb = st.clone();
                move || mobile_fields(cb.clone()).into_element()
            },
        ))
        .child(when(
            {
                let sig = s.sel_kind;
                move || sig.get() == "gate"
            },
            {
                let cb = st.clone();
                move || gate_fields(cb.clone()).into_element()
            },
        ))
        .child(when(
            {
                let sig = s.sel_kind;
                move || sig.get() != "gate"
            },
            {
                let cb = st.clone();
                move || policy_fields(cb.clone()).into_element()
            },
        ))
        .child(deps_fields(st.clone()))
        .child(
            card_section()
                .child(k::labeled_text_field_on_change(
                    ui_copy::STUDIO_FIELD_NODE_CWD,
                    s.sel_cwd,
                    "例如 apps/ios 或 /abs/path",
                    "studio-ins-cwd",
                    false,
                    32.0,
                    {
                        let c = st.clone();
                        move |v| c.studio_set_sel_cwd(v)
                    },
                ))
                .child(k::validated_text_field_on_change(
                    ui_copy::STUDIO_FIELD_NODE_TIMEOUT,
                    s.sel_timeout,
                    "900",
                    "studio-ins-timeout",
                    32.0,
                    {
                        let c = st.clone();
                        move |v| c.studio_set_sel_timeout(v)
                    },
                    (
                        {
                            let sig = s.sel_timeout;
                            move || Store::timeout_input_invalid(&sig.get())
                        },
                        "超时需为 10..=14400 之间的数字（当前输入尚未生效）",
                    ),
                ))
                .child(k::labeled_text_field_on_change(
                    ui_copy::STUDIO_FIELD_PROTECTED_PATHS,
                    s.sel_protected,
                    "verify.sh\nscripts/ci.py",
                    "studio-ins-protected",
                    true,
                    52.0,
                    {
                        let c = st.clone();
                        move |v| c.studio_set_sel_protected(v)
                    },
                )),
        )
        .child(when(
            {
                let s = s.clone();
                move || {
                    if s.mode.get() != "instance" {
                        return false;
                    }
                    let id = s.selected_node.get();
                    s.runtime_map.get().contains_key(&id)
                }
            },
            {
                let cb = st.clone();
                let w = win_np.clone();
                move || runtime_node_card(cb.clone(), &w).into_element()
            },
        ))
        .child(advanced_node_id_card(st.clone()))
        .child(
            view()
                .flex_row()
                .gap(px(6.0))
                .child(k::btn_small(
                    "从此连线 →",
                    k::BtnKind::Secondary,
                    "studio-node-connect-btn",
                    {
                        let c = st.clone();
                        move || {
                            let id = c.wf_studio.selected_node.get();
                            if !id.is_empty() {
                                c.studio_port_out_press(&id);
                            }
                        }
                    },
                ))
                .child(k::btn_small(
                    "删除节点",
                    k::BtnKind::Danger,
                    "studio-delete-selected-node",
                    {
                        let c = st.clone();
                        let w = win_np.clone();
                        move || {
                            let id = c.wf_studio.selected_node.get();
                            if !id.is_empty() {
                                c.studio_set_window_hint(&w);
                                c.studio_request_remove_node(&id);
                            }
                        }
                    },
                )),
        )
        .child(node_position_card(st.clone()))
}

fn node_position_card(st: Store) -> View {
    let s = st.wf_studio.clone();
    let step = crate::studio_model::GRID_SNAP;
    card_section()
        .child(k::field_label("画布坐标与微调（单点 / 键盘）"))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(view().flex_1().child(k::labeled_text_field_on_change(
                    "X 坐标",
                    s.sel_pos_x,
                    "48",
                    "studio-ins-pos-x",
                    false,
                    30.0,
                    {
                        let c = st.clone();
                        move |v| c.studio_set_sel_pos_x_input(v)
                    },
                )))
                .child(view().flex_1().child(k::labeled_text_field_on_change(
                    "Y 坐标",
                    s.sel_pos_y,
                    "48",
                    "studio-ins-pos-y",
                    false,
                    30.0,
                    {
                        let c = st.clone();
                        move |v| c.studio_set_sel_pos_y_input(v)
                    },
                ))),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .role(AccessibilityRole::Group)
                .label(k::sh("节点位置微调按钮"))
                .child(
                    k::icon_button(
                        None,
                        "←",
                        "向左微调节点",
                        k::BtnKind::Secondary,
                        "btn-studio-nudge-left",
                        {
                            let c = st.clone();
                            move || c.studio_nudge_selected_node(-step, 0.0, true)
                        },
                    )
                    .flex_1()
                    .px(px(6.0))
                    .py(px(4.0)),
                )
                .child(
                    k::icon_button(
                        None,
                        "↑",
                        "向上微调节点",
                        k::BtnKind::Secondary,
                        "btn-studio-nudge-up",
                        {
                            let c = st.clone();
                            move || c.studio_nudge_selected_node(0.0, -step, true)
                        },
                    )
                    .flex_1()
                    .px(px(6.0))
                    .py(px(4.0)),
                )
                .child(
                    k::icon_button(
                        None,
                        "↓",
                        "向下微调节点",
                        k::BtnKind::Secondary,
                        "btn-studio-nudge-down",
                        {
                            let c = st.clone();
                            move || c.studio_nudge_selected_node(0.0, step, true)
                        },
                    )
                    .flex_1()
                    .px(px(6.0))
                    .py(px(4.0)),
                )
                .child(
                    k::icon_button(
                        None,
                        "→",
                        "向右微调节点",
                        k::BtnKind::Secondary,
                        "btn-studio-nudge-right",
                        {
                            let c = st.clone();
                            move || c.studio_nudge_selected_node(step, 0.0, true)
                        },
                    )
                    .flex_1()
                    .px(px(6.0))
                    .py(px(4.0)),
                ),
        )
}

fn advanced_node_id_card(st: Store) -> View {
    let s = st.wf_studio.clone();
    let adv_open = s.inspector_advanced_open;
    card_section()
        .child(
            k::interactive_row("studio-advanced-toggle", {
                let c = st.clone();
                move || c.studio_toggle_inspector_advanced()
            })
            .w_full()
            .flex_row()
            .items_center()
            .justify_between()
            .child(k::field_label("高级设置（内部节点标识）"))
            .child(
                text(move || {
                    k::sh(if adv_open.get() {
                        "收起 ▴"
                    } else {
                        "展开 ▾"
                    })
                })
                .text_size(px(10.5))
                .text_color(t::text_muted()),
            ),
        )
        .child(when(move || adv_open.get(), {
            let st_inner = st.clone();
            let id_sig = s.sel_id_draft;
            move || {
                view()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        view()
                            .flex_row()
                            .gap(px(6.0))
                            .items_end()
                            .child(view().flex_1().min_w(px(0.0)).child(
                                k::labeled_text_field_on_change(
                                    ui_copy::STUDIO_FIELD_NODE_ID,
                                    id_sig,
                                    "例如 impl_step",
                                    "studio-ins-id",
                                    false,
                                    32.0,
                                    {
                                        let c = st_inner.clone();
                                        move |val| c.studio_set_sel_id_draft_input(val)
                                    },
                                ),
                            ))
                            .child(k::btn_small(
                                "改名",
                                k::BtnKind::Secondary,
                                "studio-rename-node-btn",
                                {
                                    let c = st_inner.clone();
                                    move || c.studio_commit_selected_rename()
                                },
                            )),
                    )
                    .child(k::text_label(
                        ui_copy::STUDIO_FIELD_NODE_ID_HINT,
                        10.2,
                        t::text_muted(),
                    ))
                    .into_element()
            }
        }))
}
