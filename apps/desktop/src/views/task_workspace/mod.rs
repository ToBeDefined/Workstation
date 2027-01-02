mod gates;
mod header;
mod pipeline;
mod steer;
mod timeline;

pub use gates::gate_card;
#[cfg(test)]
pub(crate) use header::current_task_lifecycle_state;
pub(crate) use header::path_launcher_control;
#[cfg(test)]
pub(crate) use pipeline::pipeline_now;

use gates::gate_strip;
use header::workspace_header;
use steer::steer_composer;
use timeline::timeline_scroll;

use crate::state::{DiffTarget, Store};
use crate::theme as t;
use crate::ui_kit as k;
use crate::ui_kit::card;
use nsh_core::prelude::*;

pub fn task_workspace(st: Store) -> View {
    let st_has_sel = st.clone();
    let st_no_sel = st.clone();
    let st_body = st.clone();
    let st_empty = st;
    view()
        .flex_1()
        .h_full()
        .flex_col()
        .bg(t::bg())
        .child(when(
            move || !st_has_sel.selected_id().get().trim().is_empty(),
            move || {
                view()
                    .flex_1()
                    .h_full()
                    .w_full()
                    .flex_col()
                    .child(workspace_header(st_body.clone()))
                    .child(sub_tabs_bar(st_body.clone()))
                    .child(gate_strip(st_body.clone()))
                    .child(
                        view()
                            .flex_1()
                            .h_full()
                            .w_full()
                            .px(px(20.0))
                            .pb(px(14.0))
                            .child(detail_router(st_body.clone())),
                    )
                    .into_element()
            },
        ))
        .child(when(
            move || st_no_sel.selected_id().get().trim().is_empty(),
            move || empty_workspace_onboarding(st_empty.clone()).into_element(),
        ))
}

fn empty_workspace_onboarding(st: Store) -> View {
    let st_new = st.clone();
    let st_omni = st.clone();
    let st_pool = st.clone();
    view()
        .test_id("empty-workspace-onboarding")
        .flex_1()
        .w_full()
        .h_full()
        .items_center()
        .justify_center()
        .p(px(28.0))
        .child(
            card()
                .max_w(px(560.0))
                .w_full()
                .p(px(28.0))
                .flex_col()
                .gap(px(14.0))
                .child(k::pill("准备就绪", "accent"))
                .child(k::heading("开始你的第一个自主任务", 18.0))
                .child(
                    text("在左侧选择已有任务，或立即创建一个新任务、打开快速派发面板，也可以先导入本地工程目录到工作区池。")
                        .text_size(px(12.8))
                        .text_color(t::text_sec())
                        .line_height(px(20.0)),
                )
                .child(
                    view()
                        .pt(px(6.0))
                        .flex_row()
                        .flex_wrap()
                        .gap(px(10.0))
                        .child(k::btn(
                            "新建任务 (⌘N)",
                            k::BtnKind::Primary,
                            "btn-onboarding-new-task",
                            move || st_new.open_composer(),
                        ))
                        .child(k::btn(
                            "快速派发 (⌘K)",
                            k::BtnKind::Secondary,
                            "btn-onboarding-omni",
                            move || {
                                st_omni.open_omni();
                            },
                        ))
                        .child(k::btn(
                            "导入本地工程",
                            k::BtnKind::Ghost,
                            "btn-onboarding-import-project",
                            move || {
                                st_pool.open_pool_import();
                            },
                        )),
                ),
        )
}

fn sub_tabs_bar(st: Store) -> View {
    let st_s = st.clone();
    let st_c = st.clone();
    let st_v = st.clone();
    let st_x = st.clone();
    let st_term = st.clone();
    let st_q = st.clone();

    view()
        .flex_row()
        .items_center()
        .justify_between()
        .px(px(20.0))
        .border_b(px(1.0))
        .border_color(t::hairline())
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(sub_tab_btn("会话与执行流", "session", "tab-session", st_s))
                .child(sub_tab_btn("代码改动 Diff", "changes", "tab-changes", st_c))
                .child(sub_tab_btn("移动端验证", "verify", "tab-verify", st_v))
                .child(sub_tab_btn("计划与上下文", "context", "tab-context", st_x))
                .child(sub_tab_btn("内嵌终端", "terminal", "tab-terminal", st_term)),
        )
        .child(
            text(move || {
                let l = st_q.ledger().get();
                let n = l.open_gates.len() + l.child_open_gates.len();
                if n > 0 {
                    k::sh(format!("◆ {n} 个门禁待裁决 · 跨标签置顶"))
                } else {
                    k::sh("跨 Harness 上下文胶囊就绪".to_string())
                }
            })
            .text_size(px(11.0))
            .text_color(t::text_muted()),
        )
}

fn sub_tab_btn(label: &str, id: &str, tid: &str, st: Store) -> nsh_base::ButtonElement {
    let st_act = st.clone();
    let st_press = st.clone();
    let id_act = id.to_string();
    let id_press = id.to_string();
    k::tab_btn(
        label.to_string(),
        move || st_act.detail_tab().get() == id_act,
        tid,
        move || st_press.set_detail_tab(&id_press),
    )
}

fn detail_router(st: Store) -> AnyElement {
    let tab = st.detail_tab();
    let st_session = st.clone();
    let st_changes = st.clone();
    let st_verify = st.clone();
    let st_ctx = st.clone();
    let st_term = st.clone();

    view()
        .flex_1()
        .h_full()
        .pt(px(12.0))
        .child(when(
            move || tab.get() == "session",
            move || session_tab(st_session.clone()).into_element(),
        ))
        .child(when(
            move || tab.get() == "changes",
            move || changes_tab(st_changes.clone()).into_element(),
        ))
        .child(when(
            move || tab.get() == "verify",
            move || super::pool_mobile::task_verify_tab(st_verify.clone()).into_element(),
        ))
        .child(when(
            move || tab.get() == "context",
            move || super::context_panel::context_tab(st_ctx.clone()).into_element(),
        ))
        .child(when(
            move || tab.get() == "terminal",
            move || {
                super::terminal_view::terminal_panel(st_term.clone(), None, false).into_element()
            },
        ))
        .into_element()
}

fn changes_tab(st: Store) -> View {
    let st_refresh = st.clone();
    super::diff_panel::diff_panel(
        st.diff_files(),
        st.diff_patch(),
        st.diff_summary(),
        st.diff_sel(),
        st.diff_all_files(),
        st.diff_layout(),
        st.diff_loading(),
        st.diff_error(),
        DiffTarget::Task,
        "工作区干净 · 暂无文件差异",
        "任务产生代码改动或修改文件后，可在此查看 Split / Unified Diff 并执行暂存与评审",
        move || st_refresh.load_diff(),
        Some(|s: Store| s.open_diff_window()),
        st,
        "local-",
        true,
    )
}

fn session_tab(st: Store) -> View {
    let st_ng = st.clone();
    let st_lerr_c = st.clone();
    let st_lerr_b = st.clone();
    view()
        .flex_1()
        .h_full()
        .flex_col()
        .gap(px(10.0))
        .child(
            k::live_alert()
                .w_full()
                .test_id("ledger-error-live")
                .child(when(
                    move || st_lerr_c.ledger_state().get().is_error(),
                    move || {
                        let msg = st_lerr_b
                            .ledger_state()
                            .get()
                            .error_message()
                            .unwrap_or("加载任务详情失败")
                            .to_string();
                        let st_retry = st_lerr_b.clone();
                        view()
                            .w_full()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .px(px(12.0))
                            .py(px(8.0))
                            .rounded(px(9.0))
                            .bg(t::tone_bg("bad"))
                            .border(px(1.0))
                            .border_color(t::bad().opacity(0.35))
                            .test_id("ledger-error-banner")
                            .child(k::text_label(
                                format!("任务详情加载失败：{msg}"),
                                11.5,
                                t::bad(),
                            ))
                            .child(k::btn_small(
                                "重试",
                                k::BtnKind::Secondary,
                                "btn-ledger-retry",
                                move || st_retry.refresh_ledger(),
                            ))
                            .into_element()
                    },
                )),
        )
        .child(when(
            move || {
                let l = st_ng.ledger().get();
                !l.task.id.is_empty() && !l.is_git_repo
            },
            || {
                view()
                    .w_full()
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded(px(9.0))
                    .bg(t::warn().opacity(0.10))
                    .border(px(1.0))
                    .border_color(t::warn().opacity(0.32))
                    .test_id("non-git-checkpoint-notice")
                    .child(k::text_label(
                        "当前工作区不是 Git 仓库，已禁用每轮快照与工作区回退功能",
                        11.5,
                        t::warn(),
                    ))
                    .into_element()
            },
        ))
        .child(timeline_scroll(st.clone()))
        .child(steer_composer(st))
}
