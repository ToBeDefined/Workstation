use super::*;

fn lifecycle_action_btn(
    st: Store,
    action_key: &'static str,
    label: &'static str,
    busy_label: &'static str,
    kind: k::BtnKind,
    test_id: &'static str,
    on_press: impl Fn(Store, String) + 'static,
) -> nsh_base::ButtonElement {
    let (base_bg, hover_bg, fg, border, weight) = match kind {
        k::BtnKind::Primary => (
            Paint::Action.color(),
            Paint::ActionHover.color(),
            Paint::OnAction.color(),
            Paint::PrimaryEdge.color(),
            FontWeight::SEMIBOLD,
        ),
        k::BtnKind::Secondary => (
            Paint::Button.color(),
            Paint::ButtonHover.color(),
            Paint::Body.color(),
            Paint::Outline.color(),
            FontWeight::MEDIUM,
        ),
        k::BtnKind::Ghost => (
            Paint::Transparent.color(),
            Paint::HoverSoft.color(),
            Paint::Secondary.color(),
            Paint::Transparent.color(),
            FontWeight::MEDIUM,
        ),
        k::BtnKind::Danger => (
            Paint::Error.color().opacity(0.10),
            Paint::Error.color().opacity(0.19),
            Paint::Status("bad").color(),
            Paint::Error.color().opacity(0.25),
            FontWeight::MEDIUM,
        ),
        k::BtnKind::Ok => (
            Paint::Success.color().opacity(0.12),
            Paint::Success.color().opacity(0.21),
            Paint::Status("ok").color(),
            Paint::Success.color().opacity(0.28),
            FontWeight::MEDIUM,
        ),
    };
    let st_dis = st.clone();
    let st_op = st.clone();
    let st_a11y = st.clone();
    let st_hov = st.clone();
    let st_act = st.clone();
    let st_press = st.clone();
    let st_dot = st.clone();
    let st_txt = st;

    nsh_base::button()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(k::Space::Sm.to_points())
        .px(Metric::InsetField.points())
        .py(Metric::InsetDense.points())
        .rounded(Metric::CornerControl.points())
        .border_curve(BorderCurve::Continuous)
        .bg(base_bg)
        .border(Metric::StrokeOutline.points())
        .border_color(border)
        .cursor_pointer()
        .disabled(move || {
            let tid = st_dis.selected_id().get();
            st_dis.is_task_lifecycle_busy(&tid)
        })
        .opacity(move || {
            let tid = st_op.selected_id().get();
            if st_op.is_task_lifecycle_busy(&tid) {
                0.45_f32
            } else {
                1.0_f32
            }
        })
        .accessibility_state(move || {
            let tid = st_a11y.selected_id().get();
            let active = st_a11y.task_lifecycle_busy_action(&tid);
            nsh_core::AccessibilityState {
                busy: active == Some(action_key),
                disabled: active.is_some(),
                ..Default::default()
            }
        })
        .transition_all()
        .duration(160.0)
        .ease_bezier(0.23, 1.0, 0.32, 1.0)
        .hover(move |s| {
            let tid = st_hov.selected_id().get();
            if st_hov.is_task_lifecycle_busy(&tid) {
                s
            } else {
                s.bg(hover_bg)
            }
        })
        .focus_visible(|s| {
            s.ring(Metric::StrokeFocus.points())
                .ring_color(Paint::Focus.color())
                .border_color(Paint::Focus.color())
        })
        .active(move |s| {
            let tid = st_act.selected_id().get();
            if st_act.is_task_lifecycle_busy(&tid) {
                s
            } else {
                s.scale(0.97).opacity(0.92)
            }
        })
        .on_press(move || {
            let tid = st_press.selected_id().get();
            if !st_press.is_task_lifecycle_busy(&tid) {
                on_press(st_press.clone(), tid);
            }
        })
        .child(when(
            move || {
                let tid = st_dot.selected_id().get();
                st_dot.task_lifecycle_busy_action(&tid) == Some(action_key)
            },
            move || {
                view()
                    .size(Metric::DotSmall.points())
                    .rounded_full()
                    .bg(fg)
                    .animate_pulse()
                    .flex_none()
                    .into_element()
            },
        ))
        .child(
            text(move || {
                let tid = st_txt.selected_id().get();
                if st_txt.task_lifecycle_busy_action(&tid) == Some(action_key) {
                    k::sh(busy_label)
                } else {
                    k::sh(label)
                }
            })
            .text_size(Metric::TypeSmall.points())
            .font_weight(weight)
            .text_color(fg)
            .number_of_lines(1),
        )
        .test_id(test_id)
}

pub(super) fn lifecycle_action_controls(st: Store) -> View {
    let st_c_act = st.clone();
    let st_b_act = st.clone();
    let st_c_pau = st.clone();
    let st_b_pau = st.clone();
    let st_c_ret = st.clone();
    let st_b_ret = st.clone();
    let st_c_ver = st.clone();
    let st_b_ver = st.clone();
    let st_c_arc = st.clone();
    let st_b_arc = st.clone();
    let st_c_res = st.clone();
    let st_b_res = st.clone();
    let st_c_can = st.clone();
    let st_b_can = st.clone();

    view()
        .flex_row()
        .items_center()
        .gap(Metric::InsetRowPlus.points())
        .child(when(
            move || {
                let (status, archived, in_flight) = current_task_lifecycle_state(&st_c_act);
                workstation_desktop_core::derive_task_lifecycle_actions(
                    &status, archived, in_flight,
                )
                .can_interrupt_and_pause
            },
            move || {
                let st_int = st_b_act.clone();
                let st_pau = st_b_act.clone();
                view()
                    .flex_row()
                    .items_center()
                    .gap(Metric::InsetRowPlus.points())
                    .child(lifecycle_action_btn(
                        st_int,
                        "interrupt",
                        "停止本轮",
                        "正在停止…",
                        k::BtnKind::Secondary,
                        "btn-interrupt-turn",
                        move |s, tid| s.interrupt_turn(&tid),
                    ))
                    .child(lifecycle_action_btn(
                        st_pau,
                        "pause",
                        "暂停",
                        "正在暂停…",
                        k::BtnKind::Secondary,
                        "btn-pause-task",
                        move |s, tid| s.pause_or_resume_task(&tid, true),
                    ))
                    .into_element()
            },
        ))
        .child(when(
            move || {
                let (status, archived, in_flight) = current_task_lifecycle_state(&st_c_pau);
                workstation_desktop_core::derive_task_lifecycle_actions(
                    &status, archived, in_flight,
                )
                .can_resume
            },
            move || {
                lifecycle_action_btn(
                    st_b_pau.clone(),
                    "resume",
                    "继续运行",
                    "正在恢复…",
                    k::BtnKind::Primary,
                    "btn-resume-task",
                    move |s, tid| s.pause_or_resume_task(&tid, false),
                )
                .into_element()
            },
        ))
        .child(when(
            move || {
                let (status, archived, in_flight) = current_task_lifecycle_state(&st_c_ret);
                workstation_desktop_core::derive_task_lifecycle_actions(
                    &status, archived, in_flight,
                )
                .can_retry
            },
            move || {
                lifecycle_action_btn(
                    st_b_ret.clone(),
                    "retry",
                    "重试",
                    "正在重试…",
                    k::BtnKind::Primary,
                    "btn-retry-task",
                    move |s, tid| s.retry_task(&tid),
                )
                .into_element()
            },
        ))
        .child(when(
            move || {
                let (status, archived, in_flight) = current_task_lifecycle_state(&st_c_ver);
                workstation_desktop_core::derive_task_lifecycle_actions(
                    &status, archived, in_flight,
                )
                .can_verify
            },
            move || {
                lifecycle_action_btn(
                    st_b_ver.clone(),
                    "verify",
                    "立即验证",
                    "正在验证…",
                    k::BtnKind::Secondary,
                    "btn-verify-task",
                    move |s, tid| s.run_verify(&tid),
                )
                .into_element()
            },
        ))
        .child(when(
            move || {
                let (status, archived, in_flight) = current_task_lifecycle_state(&st_c_arc);
                workstation_desktop_core::derive_task_lifecycle_actions(
                    &status, archived, in_flight,
                )
                .can_archive
            },
            move || {
                lifecycle_action_btn(
                    st_b_arc.clone(),
                    "archive",
                    "归档",
                    "正在归档…",
                    k::BtnKind::Secondary,
                    "btn-archive-task",
                    move |s, tid| s.set_task_archived(&tid, true),
                )
                .into_element()
            },
        ))
        .child(when(
            move || {
                let (status, archived, in_flight) = current_task_lifecycle_state(&st_c_res);
                workstation_desktop_core::derive_task_lifecycle_actions(
                    &status, archived, in_flight,
                )
                .can_restore
            },
            move || {
                lifecycle_action_btn(
                    st_b_res.clone(),
                    "restore",
                    "恢复",
                    "正在恢复…",
                    k::BtnKind::Secondary,
                    "btn-restore-task",
                    move |s, tid| s.set_task_archived(&tid, false),
                )
                .into_element()
            },
        ))
        .child(when(
            move || {
                let (status, archived, in_flight) = current_task_lifecycle_state(&st_c_can);
                workstation_desktop_core::derive_task_lifecycle_actions(
                    &status, archived, in_flight,
                )
                .can_cancel
            },
            move || {
                let st_can = st_b_can.clone();
                k::btn_small(
                    "取消任务",
                    k::BtnKind::Danger,
                    "btn-cancel-task",
                    move || {
                        let tid = st_can.selected_id().get();
                        st_can.request_cancel_task(&tid);
                    },
                )
                .into_element()
            },
        ))
}
