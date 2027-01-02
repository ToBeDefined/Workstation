use crate::ui_kit::{Metric, Paint};
mod launcher;
pub(crate) use launcher::path_launcher_control;
mod lifecycle;
use super::pipeline::pipeline_rail;
use crate::state::Store;
use lifecycle::lifecycle_action_controls;

use crate::ui_kit as k;
use nsh_core::prelude::*;

fn display_title(st: &Store) -> String {
    let l = st.ledger().get();
    if !l.task.title.is_empty() {
        return l.task.title.clone();
    }
    let sel = st.selected_id().get();
    st.overview()
        .get()
        .missions
        .iter()
        .find(|m| m.id == sel)
        .map(|m| m.title.clone())
        .unwrap_or_else(|| "选择或新建一个任务".to_string())
}

fn current_task_driver(st: &Store) -> String {
    let sel = st.selected_id().get();
    let l = st.ledger().get();
    if l.task.id == sel && !l.task.driver_kind.is_empty() {
        return l.task.driver_kind.clone();
    }
    st.overview()
        .get()
        .missions
        .iter()
        .find(|m| m.id == sel)
        .map(|m| m.driver_kind.clone())
        .unwrap_or_default()
}

pub(crate) fn current_task_lifecycle_state(st: &Store) -> (String, bool, bool) {
    let sel = st.selected_id().get();
    let l = st.ledger().get();
    if l.task.id == sel && !l.task.status.is_empty() {
        return (
            l.task.status.clone(),
            l.task.archived_at.is_some(),
            l.steer_queue.turn_in_flight,
        );
    }
    let ov = st.overview().get();
    let ov_item = ov.missions.iter().find(|m| m.id == sel);
    let status = ov_item
        .map(|m| m.status.clone())
        .unwrap_or_else(|| l.task.status.clone());
    let archived = if l.task.id == sel {
        l.task.archived_at.is_some()
    } else {
        ov_item.and_then(|m| m.archived_at).is_some()
    };
    let in_flight = l.task.id == sel && l.steer_queue.turn_in_flight;
    (status, archived, in_flight)
}

pub(super) fn workspace_header(st: Store) -> View {
    let st_diff_win = st.clone();
    let st_mob = st.clone();
    let st_title = st.clone();
    let st_cwd = st.clone();
    let st_meta = st.clone();
    let st_spill = st.clone();
    let st_mpill = st.clone();
    let st_sw_cond = st.clone();
    let st_sw_omp = st.clone();
    let st_sw_acp = st.clone();
    let st_lifecycle = st.clone();
    let st_wt_cond = st.clone();
    let st_wt_open = st.clone();
    let st_wt_rm = st.clone();
    let st_path_toggle = st.clone();
    let st_path_target = st.clone();
    let st_ctx_cond = st.clone();
    let st_ctx_txt = st.clone();
    let st_ctx_col = st.clone();

    view()
        .w_full()
        .flex_col()
        .px(k::Space::Xxl.to_points())
        .pt(Metric::InsetSection.points())
        .pb(k::Space::None.to_points())
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(Metric::InsetSection.points())
                .child(
                    view()
                        .flex_1()
                        .flex_col()
                        .gap(k::Space::Sm.to_points())
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(Metric::InsetRelaxed.points())
                                .child(
                                    text(move || k::sh(display_title(&st_title)))
                                        .text_size(Metric::TypeTitle.points())
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(Paint::Body.color())
                                        .number_of_lines(1)
                                        .flex_shrink(1.0),
                                )
                                .child(k::status_pill_dynamic(move || {
                                    let sel = st_spill.selected_id().get();
                                    st_spill
                                        .overview()
                                        .get()
                                        .missions
                                        .iter()
                                        .find(|m| m.id == sel)
                                        .map(|m| m.status.clone())
                                        .unwrap_or_else(|| {
                                            st_spill.ledger().get().task.status.clone()
                                        })
                                }))
                                .child(
                                    view()
                                        .px(k::Space::Md.to_points())
                                        .py(Metric::InsetBadge.points())
                                        .rounded(Metric::CornerCompact.points())
                                        .bg(Paint::Chip.color())
                                        .child(
                                            text(move || {
                                                let l = st_mpill.ledger().get();
                                                let mode: &str = if l.task.mode.is_empty() {
                                                    l.mode.as_str()
                                                } else {
                                                    l.task.mode.as_str()
                                                };
                                                let label =
                                                    workstation_desktop_core::task_mode_label_zh(
                                                        mode,
                                                    );
                                                let drv = crate::timeline::driver_label(
                                                    &l.task.driver_kind,
                                                );
                                                let badge = workstation_desktop_core::format_model_reasoning_badge(
                                                    l.task.model.as_deref(),
                                                    l.task.reasoning_effort.as_deref(),
                                                );
                                                match badge {
                                                    Some(b) => k::sh(format!("{label} · {drv} · {b}")),
                                                    None => k::sh(format!("{label} · {drv}")),
                                                }
                                            })
                                            .text_size(Metric::TypeBadge.points())
                                            .font_family("SF Mono, Menlo, monospace")
                                            .text_color(Paint::ActionSurface.color()),
                                        ),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(k::Space::Lg.to_points())
                                .child(path_launcher_control(
                                    st_cwd,
                                    st.workspace_path_menu_open(),
                                    move || st_path_toggle.toggle_workspace_path_menu(),
                                    move || st_path_target.active_workspace_path(),
                                    "workspace-",
                                    52,
                                ))
                                .child(
                                    text(move || {
                                        let l = st_meta.ledger().get();
                                        k::sh(format_workspace_header_meta(&l))
                                    })
                                    .text_size(Metric::TypeCaption.points())
                                    .font_family("SF Mono, Menlo, monospace")
                                    .text_color(Paint::Secondary.color())
                                    .number_of_lines(1),
                                )
                                .child(when(
                                    move || {
                                        workspace_context_meter(&st_ctx_cond.ledger().get())
                                            .is_some()
                                    },
                                    move || {
                                        let st_t = st_ctx_txt.clone();
                                        let st_c = st_ctx_col.clone();
                                        text(move || {
                                            k::sh(
                                                workspace_context_meter(&st_t.ledger().get())
                                                    .map(|m| m.label)
                                                    .unwrap_or_default(),
                                            )
                                        })
                                        .text_size(Metric::TypeCaption.points())
                                        .font_family("SF Mono, Menlo, monospace")
                                        .text_color(move || {
                                            if workspace_context_meter(&st_c.ledger().get())
                                                .map(|m| m.is_warning)
                                                .unwrap_or(false)
                                            {
                                                Paint::Warning.color()
                                            } else {
                                                Paint::Secondary.color()
                                            }
                                        })
                                        .number_of_lines(1)
                                        .into_element()
                                    },
                                ))
                                .child(when(
                                    {
                                        let sc = st_wt_cond.clone();
                                        move || {
                                            let l = sc.ledger().get();
                                            l.task
                                                .worktree_path
                                                .as_deref()
                                                .is_some_and(|p| !p.is_empty())
                                        }
                                    },
                                    move || {
                                        let st_o = st_wt_open.clone();
                                        let st_r = st_wt_rm.clone();
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap(k::Space::Sm.to_points())
                                            .child(k::pill("Worktree", "accent"))
                                            .child(k::btn_small(
                                                "Finder 打开",
                                                k::BtnKind::Ghost,
                                                "btn-task-worktree-open",
                                                move || {
                                                    st_o.open_task_worktree_in_finder();
                                                },
                                            ))
                                            .child(k::btn_small(
                                                "清理 Worktree",
                                                k::BtnKind::Ghost,
                                                "btn-task-worktree-remove",
                                                move || {
                                                    let tid = st_r.selected_id().get();
                                                    st_r.remove_task_worktree(&tid, false);
                                                },
                                            ))
                                            .into_element()
                                    },
                                )),
                        ),
                )
                .child(
                    view()
                        .flex_none()
                        .flex_row()
                        .items_center()
                        .gap(Metric::InsetRowPlus.points())
                        .child(k::btn_small(
                            "改动 Diff ↗",
                            k::BtnKind::Secondary,
                            "btn-task-diff-window",
                            move || {
                                st_diff_win.open_diff_window();
                            },
                        ))
                        .child(when(
                            {
                                let st_mob_c = st.clone();
                                move || {
                                    st_mob_c.supports_feature(
                                        workstation_desktop_core::DesktopFeature::MobileVerify,
                                    )
                                }
                            },
                            move || {
                                let st_m = st_mob.clone();
                                k::btn_small_loading(
                                    "移动验证",
                                    "验证中…",
                                    st_m.mobile_busy(),
                                    k::BtnKind::Secondary,
                                    "btn-task-run-mobile",
                                    move || {
                                        st_m.set_detail_tab("verify");
                                        st_m.run_mobile_for_task();
                                    },
                                )
                                .into_element()
                            },
                        ))
                        .child(lifecycle_action_controls(st_lifecycle)),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .mt(k::Space::Lg.to_points())
                .py(Metric::InsetField.points())
                .border_t(Metric::StrokeOutline.points())
                .border_color(Paint::Divider.color())
                .child(pipeline_rail(st.clone()))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(k::Space::Sm.to_points())
                        .child(k::text_label("跨 Harness", 10.5, Paint::Hint.color()))
                        .child(when(
                            {
                                let sc = st_sw_cond.clone();
                                move || current_task_driver(&sc).starts_with("acp")
                            },
                            move || {
                                let st_o = st_sw_omp.clone();
                                k::btn_small(
                                    "切回 omp",
                                    k::BtnKind::Ghost,
                                    "btn-switch-omp",
                                    move || {
                                        st_o.switch_harness("omp-rpc");
                                    },
                                )
                                .into_element()
                            },
                        ))
                        .child(when(
                            move || !current_task_driver(&st_sw_cond).starts_with("acp"),
                            move || {
                                let st_a = st_sw_acp.clone();
                                k::btn_small(
                                    "交给 ACP 续跑",
                                    k::BtnKind::Ghost,
                                    "btn-switch-acp",
                                    move || {
                                        st_a.switch_harness("acp");
                                    },
                                )
                                .into_element()
                            },
                        )),
                ),
        )
}

pub(crate) fn format_workspace_header_meta(l: &crate::types::Mission) -> String {
    let tsk = &l.task;
    let spent = l.budget.spent_usd.max(tsk.spent_usd);
    let cost_known = l.budget.cost_known || spent > 0.0;
    workstation_desktop_core::format_task_header_usage_meta(
        l.budget.attempt.max(tsk.attempt),
        l.budget.max_attempts.max(tsk.max_attempts),
        spent,
        l.budget.budget_usd.or(tsk.budget_usd),
        cost_known,
        l.budget.total_tokens,
        &tsk.isolation_mode,
        l.steer_queue.queued_count,
    )
}

pub(crate) fn workspace_context_meter(
    l: &crate::types::Mission,
) -> Option<workstation_desktop_core::ContextMeterDisplay> {
    workstation_desktop_core::format_context_meter(l.budget.context_used, l.budget.context_size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Budget, Mission};

    #[test]
    fn workspace_header_meta_and_context_meter_format_known_and_unknown_cost() {
        let mut mission = Mission::default();
        mission.task.isolation_mode = "worktree".into();
        mission.budget = Budget {
            budget_usd: Some(5.0),
            spent_usd: 0.245,
            attempt: 2,
            max_attempts: 4,
            total_tokens: 18_400,
            cost_known: true,
            context_used: Some(168_000),
            context_size: Some(200_000),
        };
        mission.steer_queue.queued_count = 1;

        assert_eq!(
            format_workspace_header_meta(&mission),
            "尝试 2/4 · $0.245 / $5.00 · 18.4k tok · 隔离 worktree · 队列 1"
        );
        let meter = workspace_context_meter(&mission).expect("context meter present");
        assert_eq!(meter.label, "上下文 168.0k / 200.0k (84%)");
        assert_eq!(meter.percent, 84);
        assert!(meter.is_warning);

        mission.budget.spent_usd = 0.0;
        mission.budget.cost_known = false;
        mission.budget.budget_usd = None;
        mission.budget.context_used = Some(40_000);
        assert_eq!(
            format_workspace_header_meta(&mission),
            "尝试 2/4 · N/A · 18.4k tok · 隔离 worktree · 队列 1"
        );
        let meter_ok = workspace_context_meter(&mission).expect("context meter present");
        assert_eq!(meter_ok.percent, 20);
        assert!(!meter_ok.is_warning);
    }
}
