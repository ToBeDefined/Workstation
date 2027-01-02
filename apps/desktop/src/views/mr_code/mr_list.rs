use super::mr_detail::mr_detail_diff;
use crate::state::{DesktopIntent, Store};
use crate::theme as t;
use crate::types::{GitLabProject, MRItem};
use crate::ui_kit as k;
use crate::ui_kit::card;
use nsh_core::prelude::*;

const MR_PROVIDERS: &[(&str, &str)] = &[("github", "GitHub (gh CLI)"), ("gitlab", "GitLab")];

pub fn mr_view(st: Store) -> View {
    let st_gl_row = st.clone();
    let st_gl_row_body = st.clone();
    let st_gh_err = st.clone();
    let st_gh_err_body = st.clone();
    view()
        .flex_1()
        .h_full()
        .flex_col()
        .gap(px(10.0))
        .child(mr_header(st.clone()))
        .child(when(
            move || st_gl_row.mr_provider().get() == "gitlab",
            move || mr_search_projects_row(st_gl_row_body.clone()).into_element(),
        ))
        .child(when(
            move || {
                st_gh_err.mr_provider().get() == "github"
                    && !st_gh_err.mr_gh_auth_error().get().is_empty()
            },
            move || gh_auth_recovery_banner(st_gh_err_body.clone()).into_element(),
        ))
        .child(mr_body(st))
}

fn mr_header(st: Store) -> View {
    let st_load = st.clone();
    let st_draft = st.clone();
    let st_state = st.clone();
    let st_cfg = st.clone();
    let st_prov = st.clone();
    let st_gl_input = st.clone();
    let st_gl_pid = st.clone();
    let st_draft_lbl = st.clone();
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            view()
                .flex_col()
                .gap(px(4.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(k::heading("Pull & Merge Requests", 15.0))
                        .child(k::select_pills(
                            MR_PROVIDERS,
                            st.mr_provider(),
                            move |v| st_prov.switch_mr_provider(&v),
                            "mr-provider-",
                        )),
                )
                .child(k::text_label_dyn(
                    move || {
                        if st_cfg.mr_provider().get() == "github" {
                            let repo = st_cfg.mr_gh_repo().get();
                            let repo_lbl = if repo.trim().is_empty() {
                                let cwd = st_cfg.ledger().get().task.effective_cwd.clone();
                                if cwd.trim().is_empty() {
                                    "Active workspace".to_string()
                                } else {
                                    cwd
                                }
                            } else {
                                repo
                            };
                            let status = if !st_cfg.mr_gh_auth_error().get().is_empty() {
                                "gh auth required"
                            } else {
                                "gh authenticated"
                            };
                            k::sh(format!("{repo_lbl} · {status}"))
                        } else {
                            let c = st_cfg.gitlab_config().get();
                            k::sh(format!(
                                "{} · Token: {}（{}）",
                                c.base_url,
                                if c.has_token {
                                    "已配置"
                                } else {
                                    "未配置"
                                },
                                c.token_source
                            ))
                        }
                    },
                    11.2,
                    t::text_muted(),
                )),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(when(
                    move || st_gl_input.mr_provider().get() == "gitlab",
                    move || {
                        k::labeled_text_field_inline(
                            "项目",
                            st_gl_pid.mr.mr_project_id,
                            "ID 或 group/name",
                            "input-mr-project",
                            34.0,
                        )
                        .w(px(210.0))
                        .into_element()
                    },
                ))
                .child(k::select_pills(
                    crate::ui_copy::MR_STATE_FILTERS,
                    st.mr_state_filter(),
                    move |v| {
                        st_state.dispatch(DesktopIntent::SetMrStateFilter(v));
                    },
                    "mr-state-",
                ))
                .child(k::btn_loading(
                    "Refresh",
                    "加载中…",
                    st.mr_loading(),
                    k::BtnKind::Primary,
                    "btn-load-mrs",
                    move || st_load.refresh_mr_view(),
                ))
                .child(k::btn_small(
                    if st_draft_lbl.mr_provider().get() == "github" {
                        "+ Create Draft PR"
                    } else {
                        "创建 Draft MR"
                    },
                    k::BtnKind::Secondary,
                    "btn-open-draft-mr",
                    move || st_draft.open_draft_mr(),
                )),
        )
}

fn gh_auth_recovery_banner(st: Store) -> View {
    let st_msg = st.clone();
    let st_retry = st.clone();
    card()
        .test_id("gh-auth-recovery-banner")
        .p(px(12.0))
        .bg(t::tone_bg("bad"))
        .border_color(t::bad())
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            view()
                .flex_1()
                .flex_col()
                .gap(px(4.0))
                .child(k::text_label("GitHub CLI Setup Required", 12.5, t::bad()))
                .child(k::text_label_dyn(
                    move || k::sh(st_msg.mr_gh_auth_error().get()),
                    11.5,
                    t::text(),
                ))
                .child(k::mono_label(
                    "gh auth login".to_string(),
                    11.0,
                    t::accent_soft(),
                )),
        )
        .child(k::btn_small(
            "Retry",
            k::BtnKind::Secondary,
            "btn-gh-auth-retry",
            move || st_retry.load_github_prs(),
        ))
}

fn mr_search_projects_row(st: Store) -> View {
    let st_search = st.clone();
    let st_chips = st.clone();
    view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(
            k::labeled_text_field_inline(
                "搜索项目",
                st.mr.mr_search,
                "输入项目名关键词…",
                "input-mr-search",
                32.0,
            )
            .w(px(330.0))
            .flex_none(),
        )
        .child(
            k::btn_small_loading(
                "搜索项目",
                "搜索中…",
                st.mr_loading(),
                k::BtnKind::Secondary,
                "btn-search-projects",
                move || {
                    st_search.search_gitlab_projects();
                },
            )
            .flex_none(),
        )
        .child(
            scroll()
                .horizontal()
                .flex_1()
                .min_w(px(0.0))
                .test_id("mr-project-chips-scroll")
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(each_project_chips(st_chips)),
                ),
        )
}

fn each_project_chips(st: Store) -> AnyElement {
    let st_items = st.clone();
    each(
        move || st_items.mr_projects().get(),
        |p: &GitLabProject| p.id.to_string(),
        move |item: ReadSignal<GitLabProject>, _| -> AnyElement {
            let st_press = st.clone();
            let p = item.get();
            let pid = p.id.to_string();
            let label = format!("{} ({})", p.path_with_namespace, p.id);
            k::interactive_row("", move || {
                st_press.dispatch(DesktopIntent::SelectMrProject(pid.clone()));
            })
            .flex_none()
            .flex_row()
            .items_center()
            .min_h(px(k::MIN_POINTER_TARGET_PX))
            .min_w(px(k::MIN_POINTER_TARGET_PX))
            .px(px(9.0))
            .py(px(4.0))
            .rounded_full()
            .bg(t::card_alt())
            .hover(|s| s.bg(t::muted()))
            .child(k::text_label(label, 10.8, t::accent_soft()))
            .into_element()
        },
    )
    .into_element()
}

fn mr_body(st: Store) -> View {
    let st_list = st.clone();
    let st_empty = st.clone();
    let st_empty_msg = st.clone();
    let st_rows = st.clone();
    let st_hdr = st.clone();
    let st_cnt = st.clone();
    view()
        .flex_1()
        .h_full()
        .flex_row()
        .gap(px(10.0))
        .child(
            card()
                .w(px(310.0))
                .min_w(px(310.0))
                .h_full()
                .flex_col()
                .child(
                    view()
                        .px(px(10.0))
                        .py(px(7.0))
                        .border_b(px(1.0))
                        .border_color(t::hairline())
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(k::text_label_dyn(
                            move || {
                                k::sh(if st_hdr.mr_provider().get() == "github" {
                                    "PULL REQUESTS"
                                } else {
                                    "MERGE REQUESTS"
                                })
                            },
                            10.5,
                            t::text_muted(),
                        ))
                        .child(k::text_label_dyn(
                            move || k::sh(format!("{}", st_cnt.mr_list().get().len())),
                            10.5,
                            t::text_muted(),
                        )),
                )
                .child(
                    scroll().flex_1().w_full().h_full().child(
                        view()
                            .flex_col()
                            .gap(px(6.0))
                            .p(px(8.0))
                            .child(when(
                                move || {
                                    !st_empty.mr_loading().get()
                                        && st_empty.mr_list().get().is_empty()
                                        && st_empty.mr_gh_auth_error().get().is_empty()
                                },
                                move || {
                                    let is_gh = st_empty_msg.mr_provider().get() == "github";
                                    k::empty_state(
                                        "",
                                        if is_gh {
                                            "No Pull Requests"
                                        } else {
                                            "暂无 MR 记录"
                                        },
                                        if is_gh {
                                            "Click Refresh to query GitHub PRs via `gh pr list`"
                                        } else {
                                            "输入项目 ID 后点击「Refresh」，或搜索 GitLab 项目"
                                        },
                                    )
                                    .into_element()
                                },
                            ))
                            .child(each(
                                move || st_list.mr_list().get(),
                                |m: &MRItem| m.iid.to_string(),
                                move |item: ReadSignal<MRItem>, _| -> AnyElement {
                                    mr_list_row(st_rows.clone(), &item.get()).into_element()
                                },
                            )),
                    ),
                ),
        )
        .child(mr_detail_diff(st))
}

fn pr_checks_summary_line(m: &MRItem) -> Option<(String, AdaptiveColor)> {
    if m.checks_total <= 0 {
        return None;
    }
    if m.checks_failed > 0 {
        Some((
            format!(
                "✗ {}/{} checks · {} failed",
                m.checks_passed, m.checks_total, m.checks_failed
            ),
            t::bad(),
        ))
    } else if m.checks_pending > 0 {
        Some((
            format!(
                "◷ {}/{} checks · {} pending",
                m.checks_passed, m.checks_total, m.checks_pending
            ),
            t::warn(),
        ))
    } else {
        Some((
            format!(
                "✓ {}/{} checks · all passed",
                m.checks_passed, m.checks_total
            ),
            t::ok(),
        ))
    }
}

fn mr_list_row(st: Store, m: &MRItem) -> nsh_base::ButtonElement {
    let st_bg = st.clone();
    let st_sel = st.clone();
    let is_gh = st.mr_provider().get() == "github";
    let iid = m.iid;
    let id_badge = if is_gh {
        format!("#{iid}")
    } else {
        format!("!{iid}")
    };
    let checks_line = if is_gh {
        pr_checks_summary_line(m)
    } else {
        None
    };
    k::interactive_row(&format!("mr-row-{iid}"), move || st.select_mr(iid))
        .w_full()
        .p(px(10.0))
        .rounded(px(10.0))
        .selected(move || st_sel.mr_sel().get() == iid)
        .bg(move || {
            if st_bg.mr_sel().get() == iid {
                t::seg_active()
            } else {
                t::hover_tint(0.0)
            }
        })
        .hover(|s| s.bg(t::hover_tint(0.04)))
        .flex_col()
        .gap(px(4.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(k::pill(id_badge, "accent"))
                .when(m.draft, |v| v.child(k::pill("Draft", "warn")))
                .child(k::pill(
                    crate::ui_copy::mr_state_label(&m.state),
                    crate::ui_copy::mr_state_tone(&m.state),
                )),
        )
        .child(k::text_label(m.title.clone(), 12.2, t::text()))
        .child(k::mono_label(
            format!("{} → {}", m.source_branch, m.target_branch),
            10.2,
            t::text_muted(),
        ))
        .when_some(checks_line, |v, (txt, col)| {
            v.child(k::text_label(txt, 10.6, col))
        })
}
