use crate::state::Store;
use crate::theme as t;
use crate::ui_kit as k;
use nsh_core::prelude::*;

pub(super) fn rewind_confirm_modal(st: Store) -> AnyElement {
    let st_dismiss = st.clone();
    k::modal_card(
        st.rewind_modal_open(),
        "modal-rewind-confirm",
        520.0,
        380.0,
        move || st_dismiss.cancel_rewind(),
        move || {
            let st_x = st.clone();
            let st_cancel = st.clone();
            let st_confirm = st.clone();
            let st_info = st.clone();
            let st_busy = st.clone();
            view()
            .flex_col()
            .child(k::modal_header(
                "确认回退工作区快照",
                "仅还原工作区文件 · 保留现有 Agent 对话历史以便继续纠偏",
                move || st_x.cancel_rewind(),
                "btn-cancel-rewind-x",
            ))
            .child(
                view()
                    .flex_col()
                    .gap(px(10.0))
                    .p(px(20.0))
                    .child(
                        text(move || {
                            let Some(cp) = st_info.rewind_target_checkpoint().get() else {
                                return k::sh("未选择快照");
                            };
                            let short_th: String = cp.tree_hash.chars().take(12).collect();
                            k::sh(format!(
                                "目标：第 {} 轮前快照（{} · treeHash {}）",
                                cp.attempt,
                                cp.id,
                                if short_th.is_empty() { "—" } else { &short_th }
                            ))
                        })
                        .text_size(px(13.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(t::text()),
                    )
                    .child(k::text_label(
                        "执行回退时：如果当前有轮次正在运行，将先中断该轮次；随后还原快照中的文件并清理该快照之后新建的未忽略文件，但不会修改 HEAD、分支、stash 或 Git 暂存区。",
                        12.0,
                        t::text_sec(),
                    ))
                    .child(k::text_label(
                        "Agent 对话上下文保持不变，回退后可直接发送新指令引导修复。",
                        11.5,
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
                    .child(when(
                        move || st_busy.rewind_busy().get(),
                        || k::text_label("正在中断活跃轮次并还原工作区…", 11.5, t::accent_soft()).into_element(),
                    ))
                    .child(
                        view()
                            .flex_row()
                            .gap(px(8.0))
                            .child(k::btn("取消", k::BtnKind::Secondary, "btn-cancel-rewind", move || {
                                st_cancel.cancel_rewind();
                            }))
                            .child(k::btn("确认回退", k::BtnKind::Danger, "btn-confirm-rewind", move || {
                                st_confirm.confirm_rewind();
                            })),
                    ),
            )
            .into_element()
        },
    )
}

pub(super) fn fork_confirm_modal(st: Store) -> AnyElement {
    let st_dismiss = st.clone();
    k::modal_card(
        st.fork_modal_open(),
        "modal-fork-confirm",
        560.0,
        480.0,
        move || st_dismiss.cancel_fork(),
        move || {
            let st_x = st.clone();
            let st_cancel = st.clone();
            let st_confirm = st.clone();
            let st_info = st.clone();
            let st_busy = st.clone();
            let st_fields = st.clone();
            view()
                .flex_col()
                .child(k::modal_header(
                    "从快照创建分叉任务",
                    "非破坏性分叉 · 在独立 Git Worktree 还原快照并注入上下文胶囊",
                    move || st_x.cancel_fork(),
                    "btn-cancel-fork-x",
                ))
                .child(
                    view()
                        .flex_col()
                        .gap(px(10.0))
                        .p(px(20.0))
                        .child(
                            text(move || {
                                let Some(cp) = st_info.fork_target_checkpoint().get() else {
                                    return k::sh("未选择快照");
                                };
                                let short_th: String = cp.tree_hash.chars().take(12).collect();
                                k::sh(format!(
                                    "源快照：第 {} 轮前快照（{} · treeHash {}）",
                                    cp.attempt,
                                    cp.id,
                                    if short_th.is_empty() { "—" } else { &short_th }
                                ))
                            })
                            .text_size(px(13.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(t::text()),
                        )
                        .child(k::text_label(
                            "将在隔离的 Git Worktree 目录中还原该快照并附带截至该轮次的上下文胶囊；原任务的文件、状态与运行中的轮次均不会被中断或修改。",
                            12.0,
                            t::text_sec(),
                        ))
                        .child(k::labeled_text_field(
                            "新任务标题（可选）",
                            st_fields.gates.fork_title,
                            "留空则使用默认分叉标题",
                            "input-fork-title",
                            false,
                            34.0,
                        ))
                        .child(k::labeled_text_field_with(
                            "新指令（可选，填写后将立即启动分叉轮次）",
                            st_fields.gates.fork_prompt,
                            "输入新的修复方向或探索思路；留空则仅创建就绪分叉任务",
                            "input-fork-prompt",
                            true,
                            84.0,
                            |i| i.auto_focus(true),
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
                        .child(when(
                            move || st_busy.fork_busy().get(),
                            || {
                                k::text_label(
                                    "正在创建隔离 Worktree 与上下文胶囊…",
                                    11.5,
                                    t::accent_soft(),
                                )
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
                                    "btn-cancel-fork",
                                    move || {
                                        st_cancel.cancel_fork();
                                    },
                                ))
                                .child(k::btn(
                                    "确认分叉",
                                    k::BtnKind::Primary,
                                    "btn-confirm-fork",
                                    move || {
                                        st_confirm.confirm_fork();
                                    },
                                )),
                        ),
                )
                .into_element()
        },
    )
}

pub(super) fn cancel_confirm_modal(st: Store) -> AnyElement {
    let st_dismiss = st.clone();
    k::modal_card(
        st.cancel_modal_open(),
        "modal-cancel-confirm",
        480.0,
        320.0,
        move || st_dismiss.dismiss_cancel_modal(),
        move || {
            let st_x = st.clone();
            let st_cancel = st.clone();
            let st_confirm = st.clone();
            let st_title = st.clone();
            view()
                .flex_col()
                .child(k::modal_header(
                    "确认取消任务",
                    "此操作将结束当前任务运行并释放租约",
                    move || st_x.dismiss_cancel_modal(),
                    "btn-cancel-confirm-x",
                ))
                .child(
                    view()
                        .flex_col()
                        .gap(px(10.0))
                        .p(px(20.0))
                        .child(
                            text(move || {
                                let title = st_title.cancel_target_title().get();
                                k::sh(format!("目标任务：{}", if title.is_empty() { "当前任务" } else { &title }))
                            })
                            .text_size(px(13.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(t::text()),
                        )
                        .child(k::text_label(
                            "取消任务将立即停止当前运行、关闭待审批门禁，并释放占用的工作区与设备租约。",
                            12.0,
                            t::text_sec(),
                        ))
                        .child(k::text_label(
                            "如果只是想暂时停下或纠偏，建议优先使用「停止本轮」或「暂停」，按 Esc 可关闭此窗口。",
                            11.5,
                            t::text_muted(),
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_end()
                        .gap(px(8.0))
                        .px(px(20.0))
                        .py(px(14.0))
                        .border_t(px(1.0))
                        .border_color(t::border())
                        .child(k::btn(
                            "返回",
                            k::BtnKind::Secondary,
                            "btn-dismiss-cancel-task",
                            move || {
                                st_cancel.dismiss_cancel_modal();
                            },
                        ))
                        .child(k::btn(
                            "确认取消任务",
                            k::BtnKind::Danger,
                            "btn-confirm-cancel-task",
                            move || {
                                st_confirm.confirm_cancel_task();
                            },
                        )),
                )
                .into_element()
        },
    )
}
