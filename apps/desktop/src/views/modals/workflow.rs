use crate::state::{DesktopIntent, Store};
use crate::theme as t;
use crate::ui_kit as k;
use nsh_core::prelude::*;

pub(super) fn wf_node_modal(st: Store) -> AnyElement {
    let st_dismiss = st.clone();
    k::modal_card(
        st.wf_node_modal_open(),
        "modal-wf-node",
        640.0,
        620.0,
        move || st_dismiss.dispatch(DesktopIntent::CloseWfNodeModal),
        move || {
            let st_title_f = st.clone();
            let st_cmd_f = st.clone();
            let st_goal_f = st.clone();
            let st_id_f = st.clone();
            let st_add_id_cond = st.clone();
            let st_edit_id_cond = st.clone();
            let st_edit_id_txt = st.clone();
            let st_kind_sel = st.clone();
            let st_kind_cb = st.clone();
            let st_dep_items = st.clone();
            let st_dep_render = st.clone();
            let st_dep_tail = st.clone();
            let st_dep_root = st.clone();
            let st_rerun_cond = st.clone();
            let st_rerun_bg = st.clone();
            let st_rerun_press = st.clone();
            let st_close_hdr = st.clone();
            let st_busy_ind = st.clone();
            let st_cancel_btn = st.clone();
            let st_save_btn = st.clone();

            let dep_chips = each(
                move || {
                    let exclude = st_dep_items.wf_edit_target_id().get();
                    st_dep_items
                        .wf_active_nodes()
                        .into_iter()
                        .filter(move |n| n.node_id != exclude)
                        .collect::<Vec<_>>()
                },
                |n: &crate::types::NodeViewDto| n.node_id.clone(),
                move |item: nsh_core::prelude::ReadSignal<crate::types::NodeViewDto>,
                      _|
                      -> AnyElement {
                    let st_sel = st_dep_render.clone();
                    let st_press = st_dep_render.clone();
                    let info = item.get();
                    let dep_id = info.node_id;
                    let dep_label = format!("{} ({})", info.title, dep_id);
                    let tid = format!("wf-dep-chip-{}", dep_id);
                    let dep_for_sel = dep_id.clone();
                    k::toggle_chip(
                        dep_label,
                        move || {
                            let cur = st_sel.wf_node_deps().get();
                            cur.split(',').any(|x| x.trim() == dep_for_sel)
                        },
                        &tid,
                        move || st_press.toggle_wf_draft_dep(&dep_id),
                    )
                    .into_element()
                },
            );

            let fields = view()
                .flex_col()
                .gap(px(10.0))
                .p(px(20.0))
                .child(when(
                    move || st_add_id_cond.wf_edit_target_id().get().is_empty(),
                    move || {
                        k::labeled_text_field(
                            "节点 ID（留空由 Core 自动生成）",
                            st_id_f.wf.wf_node_id,
                            "例如 sec_scan 或 mobile_verify",
                            "input-wf-node-id",
                            false,
                            34.0,
                        )
                        .into_element()
                    },
                ))
                .child(when(
                    move || !st_edit_id_cond.wf_edit_target_id().get().is_empty(),
                    move || {
                        let target_id = st_edit_id_txt.wf_edit_target_id();
                        view()
                            .child(
                                text(move || k::sh(format!("正在编辑节点：{}", target_id.get())))
                                    .text_size(px(11.5))
                                    .text_color(t::accent_soft()),
                            )
                            .into_element()
                    },
                ))
                .child(k::labeled_text_field(
                    "节点标题 *",
                    st_title_f.wf.wf_node_title,
                    "例如 安全扫描 / 单元复验 / 移动端回归",
                    "input-wf-node-title",
                    false,
                    34.0,
                ))
                .child(k::field_label("节点类型"))
                .child(k::select_pills(
                    &[("command", "命令验证"), ("agent", "智能体实现")],
                    st_kind_sel.wf_node_kind(),
                    move |v| st_kind_cb.dispatch(DesktopIntent::SetWfNodeKind(v)),
                    "wf-kind-",
                ))
                .child(k::labeled_text_field(
                    "执行命令（command 类型；留空继承父级验收命令）",
                    st_cmd_f.wf.wf_node_command,
                    "例如 cargo test 或 ./verify.sh",
                    "input-wf-node-command",
                    false,
                    34.0,
                ))
                .child(k::labeled_text_field(
                    "节点目标 Goal（agent 类型职责说明）",
                    st_goal_f.wf.wf_node_goal,
                    "说明此节点要完成什么、交付什么证据",
                    "input-wf-node-goal",
                    true,
                    64.0,
                ))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(k::field_label("依赖前置节点（点击切换）"))
                        .child(
                            view()
                                .flex_row()
                                .gap(px(6.0))
                                .child(k::btn_small(
                                    "接在末端之后",
                                    k::BtnKind::Ghost,
                                    "wf-deps-tail",
                                    move || {
                                        st_dep_tail.wf_draft_deps_preset("tail");
                                    },
                                ))
                                .child(k::btn_small(
                                    "并行起点",
                                    k::BtnKind::Ghost,
                                    "wf-deps-root",
                                    move || {
                                        st_dep_root.wf_draft_deps_preset("root");
                                    },
                                )),
                        ),
                )
                .child(dep_chips)
                .child(when(
                    move || !st_rerun_cond.wf_edit_target_id().get().is_empty(),
                    move || {
                        let st_press = st_rerun_press.clone();
                        let rerun_sig = st_rerun_bg.wf_node_reset_rerun();
                        k::interactive_row("wf-toggle-rerun", move || {
                            st_press.dispatch(DesktopIntent::ToggleWfNodeResetRerun);
                        })
                        .w_full()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(8.0))
                        .bg(move || {
                            if rerun_sig.get() {
                                t::accent().opacity(0.16)
                            } else {
                                t::card_alt()
                            }
                        })
                        .border(px(1.0))
                        .border_color(move || {
                            if rerun_sig.get() {
                                t::accent().opacity(0.5)
                            } else {
                                t::border()
                            }
                        })
                        .child(
                            text(move || {
                                if rerun_sig.get() {
                                    k::sh(
                                        "✓ 保存后立即重跑此节点（已完成的下游默认保留不重跑）"
                                            .to_string(),
                                    )
                                } else {
                                    k::sh("○ 保存后立即重跑此节点".to_string())
                                }
                            })
                            .text_size(px(11.5))
                            .text_color(t::text()),
                        )
                        .into_element()
                    },
                ));

            view()
                .flex_col()
                .h(px(580.0))
                .child(k::modal_header(
                    "动态工作流节点编辑",
                    "版本 CAS 冲突保护 · 批量 ops 单事务原子生效 · 已完成节点保留",
                    move || st_close_hdr.dispatch(DesktopIntent::CloseWfNodeModal),
                    "btn-close-wf-node",
                ))
                .child(
                    view()
                        .flex_1()
                        .h_full()
                        .child(scroll().w_full().h_full().child(fields)),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px(px(20.0))
                        .py(px(14.0))
                        .border_t(px(1.0))
                        .border_color(t::border())
                        .child(when(
                            move || st_busy_ind.wf_busy().get(),
                            || {
                                k::text_label("正在提交事务并唤醒调度器…", 11.5, t::accent_soft())
                                    .into_element()
                            },
                        ))
                        .child(
                            view()
                                .flex_row()
                                .gap(px(8.0))
                                .child(k::btn(
                                    "取消",
                                    k::BtnKind::Secondary,
                                    "btn-cancel-wf-node",
                                    move || {
                                        st_cancel_btn.dispatch(DesktopIntent::CloseWfNodeModal);
                                    },
                                ))
                                .child(k::btn(
                                    "保存并生效",
                                    k::BtnKind::Primary,
                                    "btn-wf-save-node",
                                    move || {
                                        st_save_btn.save_wf_node();
                                    },
                                )),
                        ),
                )
                .into_element()
        },
    )
}

pub(super) fn wf_remove_modal(st: Store) -> AnyElement {
    let st_dismiss = st.clone();
    k::modal_card(
        st.wf_remove_open(),
        "modal-wf-remove",
        560.0,
        520.0,
        move || st_dismiss.cancel_wf_remove(),
        move || {
            let st_c1 = st.clone();
            let st_c2 = st.clone();
            let st_c3 = st.clone();
            let st_t1 = st.clone();
            let st_p = st.clone();
            view()
                .flex_col()
                .child(k::modal_header(
                    "确认移除工作流节点",
                    "bypass 自动接线预览 · 软删除保留历史审计",
                    move || st_c1.cancel_wf_remove(),
                    "btn-cancel-wf-remove-x",
                ))
                .child(
                    view()
                        .flex_col()
                        .gap(px(12.0))
                        .p(px(20.0))
                        .child(
                            text(move || {
                                k::sh(format!("目标节点：{}", st_t1.wf_remove_target_id().get()))
                            })
                            .text_size(px(13.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(t::text()),
                        )
                        .child(k::text_label(
                            "移除后的依赖接线影响（确认前预览）",
                            11.5,
                            t::text_sec(),
                        ))
                        .child(
                            view().w_full().h(px(170.0)).child(
                                scroll().w_full().h_full().child(
                                    k::well().w_full().p(px(12.0)).child(
                                        text(move || k::sh(st_p.wf_remove_preview().get()))
                                            .text_size(px(12.0))
                                            .text_color(t::text())
                                            .select_text(),
                                    ),
                                ),
                            ),
                        )
                        .child(k::text_label(
                            "正在运行中的节点需先取消，不能直接移除。",
                            11.0,
                            t::text_muted(),
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px(px(20.0))
                        .py(px(14.0))
                        .border_t(px(1.0))
                        .border_color(t::border())
                        .child(view().flex_row().items_center().gap(px(6.0)))
                        .child(
                            view()
                                .flex_row()
                                .gap(px(8.0))
                                .child(k::btn(
                                    "取消",
                                    k::BtnKind::Secondary,
                                    "btn-cancel-wf-remove",
                                    move || {
                                        st_c2.cancel_wf_remove();
                                    },
                                ))
                                .child(k::btn(
                                    "确认移除并接线",
                                    k::BtnKind::Danger,
                                    "btn-wf-confirm-remove",
                                    move || {
                                        st_c3.confirm_wf_remove();
                                    },
                                )),
                        ),
                )
                .into_element()
        },
    )
}
