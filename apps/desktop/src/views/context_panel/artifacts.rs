use crate::state::{DesktopIntent, Store};
use crate::theme as t;
use crate::types::{
    DecisionRecord, HypothesisRecord, VerificationRecord, status_label_zh, status_tone,
};
use crate::ui_kit as k;
use crate::ui_kit::card;
use nsh_base::{MarkdownOptions, text_view};
use nsh_core::prelude::*;

pub(super) fn hypotheses_view(st: Store) -> View {
    let s_h = st.clone();
    let s_h_empty = st.clone();
    let s_d = st.clone();
    let s_d_empty = st.clone();
    card().flex_1().h_full().child(
        scroll().w_full().h_full().child(
            view()
                .flex_col()
                .gap(px(12.0))
                .p(px(16.0))
                .child(k::heading("假设 Hypotheses（Super-agent 自我建模）", 13.5))
                .child(when(
                    move || s_h_empty.ledger().get().hypotheses.is_empty(),
                    || {
                        k::empty_state(
                            "",
                            "暂无假设记录",
                            "Agent 排查问题时会记录验证中的假设与证据",
                        )
                        .into_element()
                    },
                ))
                .child(each(
                    move || s_h.ledger().get().hypotheses.clone(),
                    |h: &HypothesisRecord| h.id.clone(),
                    |item: ReadSignal<HypothesisRecord>, _| -> AnyElement {
                        let it = item.get();
                        let statement = it.statement.clone();
                        let evidence = it.evidence.clone();
                        let has_ev = !evidence.is_empty();
                        let st_label = it.status.clone();
                        let st_label2 = it.status.clone();
                        view()
                            .p(px(12.0))
                            .rounded(px(10.0))
                            .bg(t::card_alt())
                            .flex_col()
                            .gap(px(5.0))
                            .child(
                                view()
                                    .flex_row()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .child(k::text_label(statement, 12.5, t::text()).flex_1())
                                    .child(k::pill(
                                        status_label_zh(&st_label),
                                        status_tone(&st_label2),
                                    )),
                            )
                            .when(has_ev, move |v| {
                                v.child(k::text_label(evidence.clone(), 11.5, t::text_muted()))
                            })
                            .into_element()
                    },
                ))
                .child(k::heading("关键决策 Decisions", 13.5))
                .child(when(
                    move || s_d_empty.ledger().get().decisions.is_empty(),
                    || {
                        k::empty_state("", "暂无关键决策", "Agent 形成架构或实现取舍后会在此沉淀")
                            .into_element()
                    },
                ))
                .child(each(
                    move || s_d.ledger().get().decisions.clone(),
                    |d: &DecisionRecord| d.id.clone(),
                    |item: ReadSignal<DecisionRecord>, _| -> AnyElement {
                        let it = item.get();
                        view()
                            .p(px(12.0))
                            .rounded(px(10.0))
                            .bg(t::card_alt())
                            .flex_col()
                            .gap(px(4.0))
                            .child(k::text_label(it.title, 12.5, t::text()))
                            .child(k::text_label(it.rationale, 11.5, t::text_muted()))
                            .into_element()
                    },
                )),
        ),
    )
}

pub(super) fn verifications_view(st: Store) -> View {
    let st_v = st.clone();
    let st_ng = st.clone();
    let st_card = st.clone();
    card().flex_1().h_full().child(
        scroll().w_full().h_full().child(
            view()
                .flex_col()
                .gap(px(10.0))
                .p(px(16.0))
                .child(k::heading("独立验收记录（不信自报，只看证据）", 13.5))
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
                            .test_id("verify-non-git-notice")
                            .child(k::text_label(
                                "当前工作区不是 Git 仓库，已禁用快照回退按钮",
                                11.5,
                                t::warn(),
                            ))
                            .into_element()
                    },
                ))
                .child(each(
                    move || st_v.ledger().get().verifications.clone(),
                    |v: &VerificationRecord| v.id.clone(),
                    move |item: ReadSignal<VerificationRecord>, _| -> AnyElement {
                        let v = item.get();
                        let log_summary = v
                            .log_digest
                            .get("summary")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("");
                        let vm = workstation_desktop_core::derive_verification_card_vm(
                            v.attempt,
                            &v.status,
                            &v.status,
                            log_summary,
                            &v.commands,
                        );
                        let passed = vm.passed;
                        let summary = vm.summary;
                        let cmds = vm.commands_joined;
                        let has_cmds = !cmds.is_empty();
                        let title = vm.title;
                        let time = crate::timeline::format_time_hms(v.created_at);
                        let is_git = st_card.ledger().get().is_git_repo;
                        let matched_cp = st_card.checkpoint_for_verification(&v);
                        let st_rw = st_card.clone();
                        let vid = v.id.clone();
                        view()
                            .p(px(12.0))
                            .rounded(px(11.0))
                            .bg(if passed {
                                t::ok().opacity(0.07)
                            } else {
                                t::bad().opacity(0.07)
                            })
                            .border(px(1.0))
                            .border_color(if passed {
                                t::ok().opacity(0.3)
                            } else {
                                t::bad().opacity(0.3)
                            })
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .child(k::text_label(
                                        title,
                                        12.5,
                                        if passed { t::ok() } else { t::bad() },
                                    ))
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(k::mono_label(time, 10.5, t::text_muted()))
                                            .when(is_git && matched_cp.is_some(), move |row| {
                                                let cp_fk = matched_cp.clone().unwrap();
                                                let cp_rw = cp_fk.clone();
                                                let st_fk = st_rw.clone();
                                                let st_btn = st_rw.clone();
                                                row.child(k::btn_small(
                                                    "从快照分叉",
                                                    k::BtnKind::Secondary,
                                                    &format!("btn-verify-fork-{vid}"),
                                                    move || st_fk.request_fork(cp_fk.clone()),
                                                ))
                                                .child(k::btn_small(
                                                    "回退到此轮前",
                                                    k::BtnKind::Secondary,
                                                    &format!("btn-verify-rewind-{vid}"),
                                                    move || st_btn.request_rewind(cp_rw.clone()),
                                                ))
                                            }),
                                    ),
                            )
                            .child(k::text_label(summary, 12.0, t::text_sec()))
                            .when(has_cmds, move |el| {
                                el.child(k::mono_label(cmds.clone(), 11.0, t::accent_soft()))
                            })
                            .into_element()
                    },
                )),
        ),
    )
}

pub(super) fn capsule_view(st: Store) -> View {
    let st_cap = st.clone();
    let st_run = st.clone();
    let st_md = st.clone();
    let st_meta = st.clone();

    card().flex_1().h_full().child(
        view()
            .flex_1()
            .flex_col()
            .gap(px(10.0))
            .p(px(14.0))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        view()
                            .flex_col()
                            .gap(px(3.0))
                            .child(k::heading("跨 Harness 上下文胶囊", 13.5))
                            .child(k::text_label(
                                "切换不同 Agent 内核前预览要交接的压缩上下文",
                                11.5,
                                t::text_muted(),
                            )),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child({
                                let st_cap_opts = st_cap.clone();
                                let st_cap_p = st_cap.clone();
                                crate::views::shell::driver_picker(
                                    st_cap_p,
                                    move || st_cap_opts.driver_options(true),
                                    st.capsule_driver(),
                                    move |v| st_cap.dispatch(DesktopIntent::SetCapsuleDriver(v)),
                                    "capsule-driver-",
                                )
                            })
                            .child(k::btn_loading(
                                "生成胶囊预览",
                                "生成中…",
                                st.capsule_loading(),
                                k::BtnKind::Primary,
                                "btn-preview-capsule",
                                move || st_run.preview_capsule(),
                            )),
                    ),
            )
            .child(
                text(move || {
                    let m = st_meta.capsule_meta().get();
                    if m.is_empty() {
                        k::sh("选择目标 Harness 后点击「生成胶囊预览」")
                    } else {
                        k::sh(m)
                    }
                })
                .text_size(px(11.5))
                .text_color(t::accent_soft()),
            )
            .child(
                view()
                    .flex_1()
                    .bg(t::well())
                    .rounded(px(10.0))
                    .p(px(12.0))
                    .overflow_hidden()
                    .child(
                        scroll().w_full().h_full().child(
                            text_view()
                                .w_full()
                                .markdown(move || k::some_sh(st_md.capsule_md().get()))
                                .options(MarkdownOptions {
                                    streaming: false,
                                    math: false,
                                    ..Default::default()
                                }),
                        ),
                    ),
            ),
    )
}
