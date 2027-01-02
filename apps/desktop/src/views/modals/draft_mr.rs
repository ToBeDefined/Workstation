use super::composer::option_row;
use crate::state::{DesktopIntent, DraftMrResult, DraftStepStatus, Store};
use crate::theme as t;
use crate::ui_kit as k;
use nsh_core::prelude::*;

pub(super) fn draft_mr_modal(st: Store) -> AnyElement {
    let st_dismiss = st.clone();
    k::modal_card(
        st.mr_draft_open(),
        "modal-draft-mr",
        620.0,
        620.0,
        move || st_dismiss.dispatch(DesktopIntent::CloseMrDraft),
        move || {
            let st_c = st.clone();
            let st_cancel = st.clone();
            let st_cancel_dis = st.clone();
            let st_cancel_op = st.clone();
            let st_go = st.clone();
            let st_go_lbl = st.clone();
            let st_go_busy = st.clone();
            let st_res = st.clone();
            let st_res_cond = st.clone();
            let st_col = st.clone();
            let st_step = st.clone();
            let st_step_cond = st.clone();
            let st_step_col = st.clone();
            let st_url_cond = st.clone();
            let st_url_step = st.clone();
            let st_url_txt = st.clone();
            let st_url_open = st.clone();
            let st_url_copy = st.clone();
            let st_prov = st.clone();
            let st_prov_gl = st.clone();
            let st_gl_pid = st.clone();
            let st_info = st.clone();
            let st_ref = st.clone();
            let st_cmt_lbl = st.clone();
            let st_cmt_bg = st.clone();
            let st_cmt_set = st.clone();
            let st_cmt_cond = st.clone();
            let st_cmt_msg = st.clone();
            let st_push_lbl = st.clone();
            let st_push_bg = st.clone();
            let st_push_set = st.clone();
            let st_det_hint = st.clone();

            let fields = view()
                .flex_col()
                .gap(px(11.0))
                .p(px(20.0))
                .child(
                    k::well()
                        .w_full()
                        .px(px(12.0))
                        .py(px(9.0))
                        .child(
                            text(move || {
                                if st_info.mr_draft_branch_loading().get() {
                                    return k::sh("正在检测本地 Git 分支与远端仓库…");
                                }
                                let det = st_info.mr_draft_detached().get();
                                let dirty = st_info.mr_draft_dirty_count().get();
                                let ahead = st_info.mr_draft_ahead().get();
                                let behind = st_info.mr_draft_behind().get();
                                let rem = st_info.mr_draft_remote_url().get();
                                let head_txt = if det {
                                    "Detached HEAD（提交时自动切新分支）"
                                } else {
                                    "已关联分支"
                                };
                                let rem_txt = if rem.is_empty() {
                                    "未检测到 origin"
                                } else {
                                    rem.as_str()
                                };
                                k::sh(format!(
                                    "{head_txt} · 未提交 {dirty} 文件 · ↑{ahead} ↓{behind} · {rem_txt}"
                                ))
                            })
                            .text_size(px(11.0))
                            .font_family("SF Mono, Menlo, monospace")
                            .text_color(t::text_sec())
                            .number_of_lines(2),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .gap(px(10.0))
                        .child(
                            view().flex_1().child(k::labeled_text_field_with(
                                "源分支 Source Branch",
                                st.mr.mr_draft_source,
                                "workstation/my-feature",
                                "input-mr-source",
                                false,
                                34.0,
                                |i| i.auto_focus(true),
                            )),
                        )
                        .child(
                            view().flex_1().child(k::labeled_text_field(
                                "目标分支 Target Branch",
                                st.mr.mr_draft_target,
                                "main",
                                "input-mr-target",
                                false,
                                34.0,
                            )),
                        ),
                )
                .child(when(
                    move || st_det_hint.mr_draft_detached().get(),
                    || {
                        k::text_label(
                            "当前处于 Detached Worktree，提交时将基于上方源分支名自动创建分支（绝不污染 worktree）",
                            11.0,
                            t::warn(),
                        )
                        .into_element()
                    },
                ))
                .child(option_row(
                    "目标平台",
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(k::select_pills(
                            &[("github", "GitHub (gh CLI)"), ("gitlab", "GitLab")],
                            st.mr_draft_provider(),
                            move |v| st_prov.dispatch(DesktopIntent::SetMrDraftProvider(v)),
                            "draft-provider-",
                        ))
                        .child(k::btn_small(
                            "重新检测",
                            k::BtnKind::Ghost,
                            "btn-refresh-branch-info",
                            move || st_ref.refresh_draft_branch_info(None),
                        )),
                ))
                .child(when(
                    move || st_prov_gl.mr_draft_provider().get() == "gitlab",
                    move || {
                        k::labeled_text_field(
                            "GitLab 项目 ID 或路径 (group/repo)",
                            st_gl_pid.mr.mr_project_id,
                            "例如 12345 或 org/project",
                            "input-mr-project-modal",
                            false,
                            34.0,
                        )
                        .into_element()
                    },
                ))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(k::toggle_btn(
                            move || {
                                let dirty = st_cmt_lbl.mr_draft_dirty_count().get();
                                if st_cmt_lbl.mr_draft_do_commit().get() {
                                    k::sh(format!("✓ 先提交改动 ({dirty})"))
                                } else {
                                    k::sh(format!("先提交改动 ({dirty})"))
                                }
                            },
                            move || st_cmt_bg.mr_draft_do_commit().get(),
                            "toggle-draft-commit",
                            move || {
                                st_cmt_set.dispatch(DesktopIntent::ToggleMrDraftDoCommit);
                            },
                        ))
                        .child(k::toggle_btn(
                            move || {
                                if st_push_lbl.mr_draft_do_push().get() {
                                    k::sh("✓ 推送到 origin (禁止 force)")
                                } else {
                                    k::sh("推送到 origin (禁止 force)")
                                }
                            },
                            move || st_push_bg.mr_draft_do_push().get(),
                            "toggle-draft-push",
                            move || {
                                st_push_set.dispatch(DesktopIntent::ToggleMrDraftDoPush);
                            },
                        )),
                )
                .child(when(
                    move || {
                        st_cmt_cond.mr_draft_do_commit().get()
                            && (st_cmt_cond.mr_draft_dirty_count().get() > 0
                                || st_cmt_cond.mr_draft_detached().get())
                    },
                    move || {
                        k::labeled_text_field(
                            "提交信息 Commit Message",
                            st_cmt_msg.mr.mr_draft_commit_msg,
                            "feat: describe your changes",
                            "input-mr-commit-msg",
                            false,
                            34.0,
                        )
                        .into_element()
                    },
                ))
                .child(k::labeled_text_field(
                    "Draft PR / MR 标题",
                    st.mr.mr_draft_title,
                    "Draft: 优化结算重试逻辑",
                    "input-mr-title",
                    false,
                    34.0,
                ))
                .child(k::labeled_text_field(
                    "描述",
                    st.mr.mr_draft_desc,
                    "变更说明、验证证据与影响面…",
                    "input-mr-desc",
                    true,
                    82.0,
                ))
                .child(when(
                    move || {
                        st_step_cond.mr_draft_url().get().trim().is_empty()
                            && !matches!(
                                st_step_cond.mr_draft_step_status().get(),
                                DraftStepStatus::Idle
                            )
                    },
                    move || {
                        let st_s = st_step.clone();
                        let st_sc = st_step_col.clone();
                        text(move || k::sh(st_s.mr_draft_step_status().get().message()))
                            .text_size(px(11.2))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || match st_sc.mr_draft_step_status().get() {
                                DraftStepStatus::Failed(_) => t::bad(),
                                DraftStepStatus::Succeeded(_) => t::ok(),
                                DraftStepStatus::Idle | DraftStepStatus::InProgress(_) => {
                                    t::accent_soft()
                                }
                            })
                            .into_element()
                    },
                ))
                .child(when(
                    move || {
                        st_res_cond.mr_draft_url().get().trim().is_empty()
                            && !matches!(st_res_cond.mr_draft_result().get(), DraftMrResult::Idle)
                    },
                    move || {
                        let st_r = st_res.clone();
                        let st_c2 = st_col.clone();
                        text(move || k::sh(st_r.mr_draft_result().get().message()))
                            .text_size(px(11.5))
                            .text_color(move || match st_c2.mr_draft_result().get() {
                                DraftMrResult::Failed(_) => t::bad(),
                                DraftMrResult::Idle | DraftMrResult::Succeeded(_) => t::ok(),
                            })
                            .select_text()
                            .into_element()
                    },
                ));

            let success_banner = when(
                move || !st_url_cond.mr_draft_url().get().trim().is_empty(),
                move || {
                    let st_s = st_url_step.clone();
                    let st_u = st_url_txt.clone();
                    let st_o = st_url_open.clone();
                    let st_cp = st_url_copy.clone();
                    view()
                        .px(px(20.0))
                        .pb(px(10.0))
                        .child(
                            view()
                                .w_full()
                                .px(px(12.0))
                                .py(px(10.0))
                                .rounded(px(10.0))
                                .bg(t::ok().opacity(0.10))
                                .border(px(1.0))
                                .border_color(t::ok().opacity(0.45))
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(10.0))
                                .test_id("draft-pr-success-banner")
                                .child(
                                    view()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .flex_col()
                                        .gap(px(3.0))
                                        .child(
                                            text(move || {
                                                let s = st_s.mr_draft_step_status().get();
                                                if s.message().is_empty() {
                                                    k::sh(st_s.mr_draft_result().get().message())
                                                } else {
                                                    k::sh(s.message())
                                                }
                                            })
                                            .text_size(px(11.8))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t::ok())
                                            .number_of_lines(1),
                                        )
                                        .child(
                                            text(move || k::sh(st_u.mr_draft_url().get()))
                                                .text_size(px(11.0))
                                                .font_family("SF Mono, Menlo, monospace")
                                                .text_color(t::text_sec())
                                                .number_of_lines(1)
                                                .select_text(),
                                        ),
                                )
                                .child(
                                    view()
                                        .flex_none()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(k::btn_small(
                                            "在浏览器打开",
                                            k::BtnKind::Secondary,
                                            "btn-draft-open-url",
                                            move || {
                                                let u = st_o.mr_draft_url().get();
                                                if !u.trim().is_empty() {
                                                    spawn(async move {
                                                        let _ = open_url(u).await;
                                                    });
                                                }
                                            },
                                        ))
                                        .child(k::btn_small(
                                            "复制链接",
                                            k::BtnKind::Secondary,
                                            "btn-draft-copy-url",
                                            move || {
                                                let u = st_cp.mr_draft_url().get();
                                                if !u.trim().is_empty() {
                                                    spawn(async move {
                                                        let _ = set_clipboard_text(u).await;
                                                    });
                                                    st_cp.set_notice("已复制链接到剪贴板", "ok");
                                                }
                                            },
                                        )),
                                ),
                        )
                        .into_element()
                },
            );

            view()
                .flex_col()
                .h(px(580.0))
                .child(k::modal_header(
                    "交付变更 · 创建 Draft PR / MR",
                    "安全提交、无强推推送分支，并仅创建 Draft PR/MR（绝不自动合并）",
                    move || {
                        st_c.dispatch(DesktopIntent::CloseMrDraft);
                    },
                    "btn-close-draft-mr",
                ))
                .child(
                    view()
                        .flex_1()
                        .h_full()
                        .child(scroll().w_full().h_full().child(fields)),
                )
                .child(success_banner)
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
                        .child(
                            k::btn_small(
                                "关闭",
                                k::BtnKind::Secondary,
                                "btn-close-draft-mr-2",
                                move || {
                                    st_cancel.dispatch(DesktopIntent::CloseMrDraft);
                                },
                            )
                            .disabled(move || st_cancel_dis.mr_draft_busy().get())
                            .opacity(move || {
                                if st_cancel_op.mr_draft_busy().get() {
                                    0.50_f32
                                } else {
                                    1.0_f32
                                }
                            }),
                        )
                        .child(when(
                            {
                                let st_p = st_go_lbl.clone();
                                move || st_p.mr_draft_provider().get() == "github"
                            },
                            {
                                let st_click = st_go.clone();
                                let st_busy = st_go_busy.clone();
                                move || {
                                    let st_click2 = st_click.clone();
                                    let st_busy2 = st_busy.clone();
                                    k::async_action_button(
                                        "创建 GitHub Draft PR",
                                        Some("创建中…"),
                                        move || st_busy2.mr_draft_busy().get(),
                                        k::BtnKind::Primary,
                                        "btn-create-draft-mr",
                                        move || {
                                            st_click2.create_draft_mr();
                                        },
                                    )
                                    .into_element()
                                }
                            },
                        ))
                        .child(when(
                            move || st_go_lbl.mr_draft_provider().get() != "github",
                            move || {
                                let st_click = st_go.clone();
                                let st_busy = st_go_busy.clone();
                                k::async_action_button(
                                    "创建 Draft MR",
                                    Some("创建中…"),
                                    move || st_busy.mr_draft_busy().get(),
                                    k::BtnKind::Primary,
                                    "btn-create-draft-mr",
                                    move || {
                                        st_click.create_draft_mr();
                                    },
                                )
                                .into_element()
                            },
                        )),
                )
                .into_element()
        },
    )
}
