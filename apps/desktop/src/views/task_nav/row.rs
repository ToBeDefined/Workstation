use super::*;

pub(super) fn task_row(st: Store, item: ReadSignal<TaskSummary>) -> nsh_base::ButtonElement {
    let id_for_press = item.get().id;
    let tid = format!("task-row-{}", id_for_press);
    let st_press = st.clone();
    let st_hover = st.clone();
    let st_title_col = st.clone();
    let st_bg = st.clone();
    let st_bd = st.clone();
    let st_sel = st.clone();

    k::interactive_row(&tid, move || st_press.select_task(&id_for_press))
        .w_full()
        .flex_row()
        .items_start()
        .gap(k::Space::Md.to_points())
        .px(Metric::InsetField.points())
        .py(Metric::InsetLabel.points())
        .rounded(Metric::CornerPanel.points())
        .border_curve(BorderCurve::Continuous)
        .border(Metric::StrokeOutline.points())
        .selected(move || {
            st_sel.effective_tab() == "task" && st_sel.selected_id().get() == item.get().id
        })
        .bg(move || {
            if st_bg.effective_tab() == "task" && st_bg.selected_id().get() == item.get().id {
                Paint::SelectedRow.color()
            } else {
                Paint::Transparent.color()
            }
        })
        .border_color(move || {
            if st_bd.effective_tab() == "task" && st_bd.selected_id().get() == item.get().id {
                Paint::SelectionEdge.color()
            } else {
                Paint::Transparent.color()
            }
        })
        .transition_all()
        .duration(160.0)
        .ease_bezier(0.23, 1.0, 0.32, 1.0)
        .hover(move |s| {
            let active =
                st_hover.effective_tab() == "task" && st_hover.selected_id().get() == item.get().id;
            if !active { s.bg(Paint::RowHover.color()) } else { s }
        })
        .child(
            view()
                .w(Metric::WidthIcon.points())
                .pt(Metric::InsetCompact.points())
                .flex_row()
                .justify_center()
                .flex_none()
                .child(status_indicator(item)),
        )
        .child(
            view()
                .flex_1()
                .flex_col()
                .gap(k::Space::Xs.to_points())
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(k::Space::Sm.to_points())
                        .child(
                            text(move || k::sh(item.get().title))
                                .text_size(Metric::TypeSubtitle.points())
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || {
                                    let _ = (&st_title_col, &item);
                                    Paint::Body.color()
                                })
                                .number_of_lines(1)
                                .flex_1(),
                        )
                        .child(row_right_meta(item)),
                )
                .child(
                    text(move || {
                        let m = item.get();
                        let lbl = status_label_zh(&m.status);
                        k::sh(workstation_desktop_core::mission_subtitle(
                            &m.phase_text,
                            &m.objective,
                            &lbl,
                            4,
                            48,
                        ))
                    })
                    .text_size(Metric::TypeAnnotation.points())
                    .text_color(Paint::Hint.color())
                    .number_of_lines(1),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(k::Space::Sm.to_points())
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(Metric::InsetDense.points())
                                .child(
                                    text(move || {
                                        let m = item.get();
                                        let drv = crate::timeline::driver_label(&m.driver_kind);
                                        match workstation_desktop_core::format_model_reasoning_badge(
                                            m.model.as_deref(),
                                            m.reasoning_effort.as_deref(),
                                        ) {
                                            Some(b) => k::sh(format!("{drv} · {b}")),
                                            None => k::sh(drv),
                                        }
                                    })
                                    .text_size(Metric::TypeBadge.points())
                                    .font_family("SF Mono, Menlo, monospace")
                                    .text_color(Paint::Driver.color()),
                                )
                                .child(when(
                                    move || item.get().pr_number.is_some(),
                                    move || {
                                        let m = item.get();
                                        let num = m.pr_number.unwrap_or(0);
                                        let label = if m.pr_provider.as_deref() == Some("gitlab") {
                                            format!("MR !{num}")
                                        } else {
                                            format!("PR #{num}")
                                        };
                                        let tone = match m.ci_status.as_deref() {
                                            Some("pass") => "ok",
                                            Some("fail") => "bad",
                                            Some("pending") => "warn",
                                            _ => "accent",
                                        };
                                        k::pill(label, tone).into_element()
                                    },
                                )),
                        )
                        .child(
                            text(move || {
                                let m = item.get();
                                k::sh(format_nav_task_meta(&m))
                            })
                            .text_size(Metric::TypeBadge.points())
                            .font_family("SF Mono, Menlo, monospace")
                            .text_color(Paint::Hint.color()),
                        ),
                ),
        )
}

fn status_indicator(item: ReadSignal<TaskSummary>) -> AnyElement {
    let is_gate = item.get().status == "waiting_gate";
    if is_gate {
        return view()
            .w_full()
            .items_center()
            .justify_center()
            .child(
                text("◆")
                    .text_size(Metric::TypeBadge.points())
                    .text_color(Paint::Warning.color()),
            )
            .into_element();
    }
    view()
        .pt(k::Space::Xxs.to_points())
        .w_full()
        .flex_row()
        .justify_center()
        .child(
            view()
                .size(Metric::DotStrong.points())
                .rounded_full()
                .bg(
                    move || match crate::types::status_tone(&item.get().status) {
                        "accent" => Paint::Action.color(),
                        "ok" => Paint::Success.color(),
                        "bad" => Paint::Error.color(),
                        "warn" => Paint::Warning.color(),
                        _ => Paint::Hint.color(),
                    },
                ),
        )
        .into_element()
}

fn row_right_meta(item: ReadSignal<TaskSummary>) -> AnyElement {
    if item.get().status == "waiting_gate" {
        return k::pill("待审批", "warn").into_element();
    }
    text(move || k::sh(time_ago_cn(item.get().updated_at)))
        .text_size(Metric::TypeMicro.points())
        .text_color(Paint::Hint.color())
        .flex_none()
        .into_element()
}
