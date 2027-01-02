use crate::ui_kit::{Metric, Paint};
mod row;
use crate::state::{DesktopIntent, Store, now_ms};
use row::task_row;

use crate::types::{TaskSummary, status_label_zh};
use crate::ui_kit as k;
use nsh_core::prelude::*;

pub fn task_sidebar(st: Store) -> View {
    let header = view()
        .flex_row()
        .items_center()
        .justify_between()
        .px(Metric::InsetSection.points())
        .pt(Metric::InsetSection.points())
        .pb(Metric::InsetField.points())
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(k::Space::Md.to_points())
                .child(k::heading("任务", 13.5))
                .child(
                    view()
                        .px(Metric::InsetRowPlus.points())
                        .py(Metric::InsetThin.points())
                        .rounded_full()
                        .bg(Paint::Chip.color())
                        .child(
                            text({
                                let ov = st.overview();
                                move || {
                                    k::sh(
                                        ov.get()
                                            .missions
                                            .iter()
                                            .filter(|m| m.archived_at.is_none())
                                            .count()
                                            .to_string(),
                                    )
                                }
                            })
                            .text_size(Metric::TypeBadge.points())
                            .font_family("SF Mono, Menlo, monospace")
                            .text_color(Paint::Secondary.color()),
                        ),
                ),
        )
        .child(k::kbd_hint("⌘N"));

    let search_ref = element_ref();
    let search_ref_eff = search_ref;
    let st_focus = st.clone();
    effect(move || {
        if st_focus.sidebar_search_focus_seq().get() > 0 {
            search_ref_eff.focus();
        }
    });

    let search_box = view()
        .px(k::Space::Lg.to_points())
        .pb(k::Space::Md.to_points())
        .child(k::labeled_text_field_with(
            "搜索任务",
            st.nav.task_search,
            "标题、目标或目录…",
            "input-task-search",
            false,
            32.0,
            |i| i.element_ref(&search_ref),
        ));

    let filter_row = view().px(k::Space::Lg.to_points()).pb(k::Space::Md.to_points()).child({
        let overview = st.overview();
        let st_filter = st.clone();
        k::select_pills_full(
            vec![
                k::SegmentedOption::new("all", "全部"),
                k::SegmentedOption::new("gates", "待审批").with_badge(
                    when(
                        move || overview.get().stats.open_gates > 0,
                        move || {
                            view()
                                .test_id("badge-filter-gates")
                                .px(Metric::InsetDense.points())
                                .py(Metric::InsetHairline.points())
                                .rounded_full()
                                .bg(Paint::Warning.color().opacity(0.18))
                                .child(
                                    text(move || {
                                        k::sh(overview.get().stats.open_gates.to_string())
                                    })
                                    .text_size(Metric::TypeMicro.points())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .font_family(workstation_ui_kit::tokens::typography::FONT_MONO_COMPACT)
                                    .text_color(Paint::Warning.color()),
                                )
                                .into_element()
                        },
                    )
                    .into_element(),
                ),
                k::SegmentedOption::new("active", "进行中"),
                k::SegmentedOption::new("archived", "已归档"),
            ],
            st.task_filter(),
            move |v| st_filter.set_task_filter(&v),
            "filter-task-",
        )
    });

    let st_each = st.clone();
    let st_row = st.clone();
    let st_hint = st.clone();
    let list = scroll().flex_1().w_full().child(
        view()
            .flex_col()
            .gap(Metric::InsetCompact.points())
            .px(k::Space::Md.to_points())
            .py(k::Space::Xs.to_points())
            .child(each(
                move || filter_missions(&st_each),
                |m: &TaskSummary| m.id.clone(),
                move |item: ReadSignal<TaskSummary>, _idx: ReadSignal<usize>| -> AnyElement {
                    task_row(st_row.clone(), item).into_element()
                },
            ))
            .child(when(
                move || !has_matching_mission(&st_hint),
                move || {
                    view()
                        .py(k::Space::Xxl.to_points())
                        .px(Metric::InsetField.points())
                        .items_center()
                        .child(
                            text("暂无匹配任务 · 点击「新建任务」派发自主任务")
                                .text_size(Metric::TypeAnnotation.points())
                                .text_color(Paint::Hint.color())
                                .text_center(),
                        )
                        .into_element()
                },
            )),
    );

    view()
        .w(Metric::WidthInspector.points())
        .min_w(Metric::WidthInspector.points())
        .h_full()
        .flex_col()
        .bg(Paint::Sidebar.color())
        .border_r(Metric::StrokeOutline.points())
        .border_color(Paint::Divider.color())
        .child(header)
        .child(search_box)
        .child(filter_row)
        .child(gate_focus_banner(st.clone()))
        .child(list)
        .child(utility_section(st))
}

fn mission_matches_sidebar_filter(m: &TaskSummary, q: &str, f: &str) -> bool {
    workstation_desktop_core::mission_matches_sidebar_filter(
        &m.title,
        &m.objective,
        &m.cwd,
        &m.status,
        m.archived_at.is_some(),
        q,
        f,
    )
}

pub(crate) fn has_matching_mission(st: &Store) -> bool {
    let ov = st.overview().get();
    let q = st.nav.task_search.get().trim().to_lowercase();
    let f = st.task_filter().get();
    ov.missions
        .iter()
        .any(|m| mission_matches_sidebar_filter(m, &q, &f))
}

pub(crate) fn filter_missions(st: &Store) -> Vec<TaskSummary> {
    let ov = st.overview().get();
    let q = st.nav.task_search.get().trim().to_lowercase();
    let f = st.task_filter().get();
    let filtered: Vec<TaskSummary> = ov
        .missions
        .iter()
        .filter(|m| mission_matches_sidebar_filter(m, &q, &f))
        .cloned()
        .collect();
    crate::store_logic::sort_missions_for_sidebar(filtered)
}

pub fn time_ago_cn(ts_ms: i64) -> String {
    workstation_desktop_core::format_time_ago_cn(now_ms() as i64, ts_ms)
}

fn utility_section(st: Store) -> View {
    use workstation_desktop_core::DesktopFeature;
    let items: [(&str, &str, &str, Option<DesktopFeature>); 6] = [
        (
            "workflow_studio",
            "workflow",
            "工作流编排",
            Some(DesktopFeature::WorkflowStudio),
        ),
        ("board", "board", "任务看板", None),
        ("pool", "pool", "资源与设备", None),
        ("mr", "mr", "GitLab MR", Some(DesktopFeature::Mr)),
        ("code", "code", "代码浏览", Some(DesktopFeature::Code)),
        ("settings", "settings", "连接与设置", None),
    ];
    let mut kids: Vec<AnyElement> = Vec::new();
    kids.push(
        view()
            .px(k::Space::Lg.to_points())
            .pt(k::Space::Md.to_points())
            .pb(k::Space::Xs.to_points())
            .child(k::text_label("工具与资源", 10.5, Paint::Hint.color()))
            .into_element(),
    );
    for (id, icon, label, required_feature) in items {
        if let Some(feature) = required_feature {
            let st_cap = st.clone();
            let st_row = st.clone();
            kids.push(
                when(
                    move || st_cap.supports_feature(feature),
                    move || button_row(st_row.clone(), id, icon, label).into_element(),
                )
                .into_element(),
            );
        } else {
            kids.push(button_row(st.clone(), id, icon, label).into_element());
        }
    }

    let st_d = st.clone();
    let st_t = st.clone();
    let st_ws_cond = st.clone();
    let st_ws_btn = st.clone();
    let win_row = view()
        .flex_row()
        .items_center()
        .justify_between()
        .px(Metric::InsetField.points())
        .pt(k::Space::Sm.to_points())
        .pb(Metric::InsetCompact.points())
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(k::Space::Sm.to_points())
                .child(k::themed_svg_icon("window", 12.0))
                .child(k::text_label("独立窗口", 10.5, Paint::Hint.color())),
        )
        .child(
            view()
                .flex_row()
                .gap(k::Space::Xs.to_points())
                .child(k::btn_small(
                    "Diff",
                    k::BtnKind::Ghost,
                    "btn-open-diff-window",
                    move || {
                        st_d.open_diff_window();
                    },
                ))
                .child(k::btn_small(
                    "终端",
                    k::BtnKind::Ghost,
                    "btn-open-term-window",
                    move || {
                        st_t.dispatch(DesktopIntent::SetTermWindowOpen(true));
                    },
                ))
                .child(when(
                    move || st_ws_cond.supports_feature(DesktopFeature::WorkflowStudio),
                    move || {
                        let st_ws = st_ws_btn.clone();
                        k::btn_small(
                            "编排",
                            k::BtnKind::Ghost,
                            "btn-open-studio-window",
                            move || {
                                st_ws.dispatch(DesktopIntent::OpenStudioWindow);
                            },
                        )
                        .into_element()
                    },
                )),
        );

    view()
        .flex_col()
        .gap(Metric::InsetThin.points())
        .p(k::Space::Md.to_points())
        .border_t(Metric::StrokeOutline.points())
        .border_color(Paint::Divider.color())
        .children(kids)
        .child(win_row)
}

fn button_row(st: Store, id: &str, icon_name: &str, label: &str) -> nsh_base::ButtonElement {
    let st_bg = st.clone();
    let st_tx = st.clone();
    let st_sel = st.clone();
    let st_press = st.clone();
    let id_press = id.to_string();
    let id_bg = id.to_string();
    let id_tx = id.to_string();
    let id_sel = id.to_string();
    let label_s = label.to_string();
    k::interactive_row(&format!("nav-util-{}", id), move || {
        st_press.set_tab(&id_press)
    })
    .flex_row()
    .items_center()
    .gap(Metric::InsetField.points())
    .px(Metric::InsetField.points())
    .py(Metric::InsetRow.points())
    .rounded(Metric::CornerControl.points())
    .selected(move || st_sel.effective_tab() == id_sel)
    .bg(move || {
        if st_bg.effective_tab() == id_bg {
            Paint::ActionWash.color()
        } else {
            Paint::Transparent.color()
        }
    })
    .hover(|s| s.bg(Paint::HoverQuiet.color()))
    .transition_colors()
    .duration(150.0)
    .child(k::themed_svg_icon(icon_name, 15.0).w(Metric::WidthAction.points()))
    .child(
        text(label_s)
            .text_size(Metric::TypeEmphasis.points())
            .font_weight(FontWeight::MEDIUM)
            .text_color(move || {
                if st_tx.effective_tab() == id_tx {
                    Paint::ActionSurface.color()
                } else {
                    Paint::Secondary.color()
                }
            })
            .flex_1(),
    )
}

fn gate_focus_banner(st: Store) -> AnyElement {
    let st_cond = st.clone();
    when(
        move || st_cond.overview().get().stats.open_gates > 0,
        move || {
            let st_press = st.clone();
            let st_txt = st.clone();
            let st_sub = st.clone();
            k::interactive_row("btn-focus-gates", move || {
                let next = if st_press.task_filter().get() == "gates" {
                    "all"
                } else {
                    "gates"
                };
                st_press.set_task_filter(next);
            })
            .mx(Metric::InsetField.points())
            .mt(k::Space::Xxs.to_points())
            .mb(k::Space::Sm.to_points())
            .px(Metric::InsetField.points())
            .py(Metric::InsetRowPlus.points())
            .rounded(Metric::CornerInput.points())
            .bg(Paint::Warning.color().opacity(0.10))
            .border(Metric::StrokeOutline.points())
            .border_color(Paint::Warning.color().opacity(0.28))
            .hover(|s| {
                s.bg(Paint::Warning.color().opacity(0.17))
                    .border_color(Paint::Warning.color().opacity(0.45))
            })
            .transition_colors()
            .duration(150.0)
            .child(
                text(move || {
                    let n = st_txt.overview().get().stats.open_gates;
                    let action = if st_sub.task_filter().get() == "gates" {
                        "显示全部"
                    } else {
                        "一键聚焦"
                    };
                    k::sh(format!("◆ {n} 个门禁待你裁决 · {action}"))
                })
                .text_size(Metric::TypeAnnotation.points())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(Paint::Warning.color()),
            )
            .into_element()
        },
    )
    .into_element()
}

pub(crate) fn format_nav_task_meta(m: &TaskSummary) -> String {
    let spend = workstation_desktop_core::format_spend_compact(m.spent_usd, m.cost_known, 2);
    format!("#{}/{} · {}", m.attempt, m.max_attempts, spend)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nav_task_meta_formats_known_and_unknown_cost() {
        let known = TaskSummary {
            attempt: 2,
            max_attempts: 4,
            spent_usd: 0.35,
            cost_known: true,
            ..Default::default()
        };
        assert_eq!(format_nav_task_meta(&known), "#2/4 · $0.35");

        let unknown = TaskSummary {
            attempt: 1,
            max_attempts: 3,
            spent_usd: 0.0,
            cost_known: false,
            ..Default::default()
        };
        assert_eq!(format_nav_task_meta(&unknown), "#1/3 · —");
    }
}
