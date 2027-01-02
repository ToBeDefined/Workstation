use super::*;

fn current_mobile_run(st: &Store, from_all: Option<bool>) -> Option<MobileRun> {
    let use_all = from_all.unwrap_or_else(|| st.mobile_sel_from_all().get());
    let (runs, idx) = if use_all {
        (st.mobile_all_runs().get(), st.mobile_all_sel_run().get())
    } else {
        (st.mobile_runs().get(), st.mobile_sel_run().get())
    };
    runs.get(idx).cloned()
}

fn current_mobile_shot_idx(st: &Store, from_all: Option<bool>) -> usize {
    let use_all = from_all.unwrap_or_else(|| st.mobile_sel_from_all().get());
    if use_all {
        st.mobile_all_sel_shot().get()
    } else {
        st.mobile_sel_shot().get()
    }
}

fn current_mobile_shot_uri(st: &Store, from_all: Option<bool>) -> String {
    let use_all = from_all.unwrap_or_else(|| st.mobile_sel_from_all().get());
    if use_all {
        st.mobile_all_shot_uri().get()
    } else {
        st.mobile_shot_uri().get()
    }
}

pub(super) fn captioned_screenshot(
    st: Store,
    from_all: Option<bool>,
    caption_test_id: &str,
) -> View {
    let st_uri = st.clone();
    let st_alt = st.clone();
    let st_cap = st;
    view()
        .w_full()
        .h_full()
        .flex_col()
        .items_center()
        .justify_between()
        .gap(k::Space::Sm.to_points())
        .child(
            view()
                .flex_1()
                .w_full()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .child(
                    image(move || ImageSrc::from(current_mobile_shot_uri(&st_uri, from_all)))
                        .label(move || {
                            let run = current_mobile_run(&st_alt, from_all);
                            k::sh(format_screenshot_caption(
                                run.as_ref(),
                                current_mobile_shot_idx(&st_alt, from_all),
                            ))
                        })
                        .max_w_full()
                        .max_h_full()
                        .object_fit(ResizeMode::Contain),
                ),
        )
        .child(
            view()
                .w_full()
                .px(Metric::InsetField.points())
                .py(k::Space::Sm.to_points())
                .bg(Paint::AlternatePanel.color())
                .border_t(Metric::StrokeOutline.points())
                .border_color(Paint::Divider.color())
                .child(
                    text(move || {
                        let run = current_mobile_run(&st_cap, from_all);
                        k::sh(format_screenshot_caption(
                            run.as_ref(),
                            current_mobile_shot_idx(&st_cap, from_all),
                        ))
                    })
                    .text_size(Metric::TypeAnnotation.points())
                    .text_color(Paint::Secondary.color())
                    .number_of_lines(2)
                    .test_id(caption_test_id),
                ),
        )
}

pub(super) fn screenshot_strip(st: Store, from_all: bool) -> View {
    let runs_sig = if from_all {
        st.mobile_all_runs()
    } else {
        st.mobile_runs()
    };
    let sel_run_sig = if from_all {
        st.mobile_all_sel_run()
    } else {
        st.mobile_sel_run()
    };
    let sel_shot_sig = if from_all {
        st.mobile_all_sel_shot()
    } else {
        st.mobile_sel_shot()
    };
    let st_row = st;
    view()
        .flex_row()
        .items_center()
        .gap(k::Space::Sm.to_points())
        .child(
            text("步骤截图：")
                .text_size(Metric::TypeBadge.points())
                .text_color(Paint::Hint.color())
                .self_center(),
        )
        .child(
            scroll()
                .horizontal()
                .h(Metric::HeightRow.points())
                .flex_1()
                .child(
                    view()
                        .h_full()
                        .flex_row()
                        .items_center()
                        .gap(Metric::InsetDense.points())
                        .child(each(
                            move || {
                                let runs = runs_sig.get();
                                let idx = sel_run_sig.get();
                                runs.get(idx)
                                    .map(|r| r.screenshots.clone())
                                    .unwrap_or_default()
                            },
                            |p: &String| p.clone(),
                            move |p: ReadSignal<String>, idx: ReadSignal<usize>| -> AnyElement {
                                let st_c = st_row.clone();
                                let i = idx.get();
                                let label = format!("截图 {}", i + 1);
                                k::interactive_row("", move || {
                                    let path = p.get();
                                    st_c.select_mobile_shot_at_scoped(from_all, i, &path);
                                })
                                .flex_row()
                                .items_center()
                                .min_h(Metric::TargetMinimum.points())
                                .min_w(Metric::TargetMinimum.points())
                                .px(k::Space::Md.to_points())
                                .py(k::Space::Xs.to_points())
                                .rounded(Metric::CornerButton.points())
                                .selected(move || sel_shot_sig.get() == i)
                                .border(Metric::StrokeOutline.points())
                                .border_color(move || {
                                    if sel_shot_sig.get() == i {
                                        Paint::Action.color()
                                    } else {
                                        Paint::Divider.color()
                                    }
                                })
                                .bg(move || {
                                    if sel_shot_sig.get() == i {
                                        Paint::Action.color().opacity(0.14)
                                    } else {
                                        Paint::AlternatePanel.color()
                                    }
                                })
                                .hover(move |s| {
                                    if sel_shot_sig.get() == i {
                                        s
                                    } else {
                                        s.bg(Paint::Subtle.color())
                                    }
                                })
                                .child(
                                    text(label)
                                        .text_size(Metric::TypeBadge.points())
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || {
                                            if sel_shot_sig.get() == i {
                                                Paint::ActionSurface.color()
                                            } else {
                                                Paint::Secondary.color()
                                            }
                                        })
                                        .number_of_lines(1),
                                )
                                .into_element()
                            },
                        )),
                ),
        )
}
