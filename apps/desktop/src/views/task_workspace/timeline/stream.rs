use super::*;

pub(super) fn live_stream_bubble(st: Store) -> AnyElement {
    let st_cond = st.clone();
    when(
        move || {
            !st_cond.stream_text().get().is_empty() || !st_cond.stream_thought().get().is_empty()
        },
        move || {
            let st_th_cond = st.clone();
            let st_th_body = st.clone();
            let st_txt_cond = st.clone();
            let st_md = st.clone();
            view()
                .w_full()
                .flex_col()
                .gap(k::Space::Md.to_points())
                .p(k::Space::Xs.to_points())
                .child(when(
                    move || !st_th_cond.stream_thought().get().is_empty(),
                    move || {
                        let thought_expanded = k::DisclosureState::new(false);
                        let st_th_txt = st_th_body.clone();
                        k::flat_card()
                            .w_full()
                            .overflow_hidden()
                            .bg(Paint::InsetPanel.color())
                            .border_color(Paint::Divider.color())
                            .child(
                                view()
                                    .flex_col()
                                    .child(
                                        k::interactive_row(
                                            "live-thought-drawer-toggle",
                                            move || {
                                                thought_expanded.toggle();
                                            },
                                        )
                                        .w_full()
                                        .flex_row()
                                        .items_center()
                                        .gap(k::Space::Md.to_points())
                                        .px(k::Space::Lg.to_points())
                                        .py(Metric::InsetRowPlus.points())
                                        .expanded(move || Some(thought_expanded.is_open()))
                                        .hover(|s| s.bg(Paint::HoverFaint.color()))
                                        .child(
                                            text(move || {
                                                if thought_expanded.is_open() {
                                                    "▾"
                                                } else {
                                                    "▸"
                                                }
                                            })
                                            .text_size(Metric::TypeSmall.points())
                                            .text_color(Paint::Hint.color())
                                            .w(Metric::WidthGlyph.points()),
                                        )
                                        .child(
                                            view()
                                                .size(Metric::DotQuiet.points())
                                                .rounded_full()
                                                .bg(Paint::Action.color())
                                                .animate_pulse(),
                                        )
                                        .child(k::text_label(
                                            "思考过程",
                                            11.5,
                                            Paint::Secondary.color(),
                                        ))
                                        .child(
                                            text(move || {
                                                if thought_expanded.is_open() {
                                                    "点击收起"
                                                } else {
                                                    "点击展开"
                                                }
                                            })
                                            .text_size(Metric::TypeBadge.points())
                                            .text_color(Paint::Hint.color()),
                                        ),
                                    )
                                    .child(when(
                                        move || thought_expanded.is_open(),
                                        move || {
                                            let st_inner = st_th_txt.clone();
                                            k::well()
                                                .mx(k::Space::Lg.to_points())
                                                .mb(Metric::InsetField.points())
                                                .p(Metric::InsetField.points())
                                                .child(
                                                    scroll()
                                                        .max_h(Metric::HeightPreview.points())
                                                        .w_full()
                                                        .child(
                                                            text(move || {
                                                                k::sh(
                                                                    st_inner.stream_thought().get(),
                                                                )
                                                            })
                                                            .text_size(Metric::TypeSmall.points())
                                                            .font_family(
                                                                "SF Mono, Menlo, monospace",
                                                            )
                                                            .text_color(Paint::Secondary.color())
                                                            .select_text(),
                                                        ),
                                                )
                                                .into_element()
                                        },
                                    )),
                            )
                            .into_element()
                    },
                ))
                .child(when(
                    move || !st_txt_cond.stream_text().get().is_empty(),
                    move || {
                        let st_md_inner = st_md.clone();
                        view()
                            .w_full()
                            .flex_col()
                            .gap(k::Space::Md.to_points())
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(k::Space::Md.to_points())
                                    .child(
                                        view()
                                            .size(Metric::DotDefault.points())
                                            .rounded_full()
                                            .bg(Paint::Action.color())
                                            .animate_pulse(),
                                    )
                                    .child(k::text_label(
                                        "Agent 正在输出…",
                                        11.5,
                                        Paint::ActionSurface.color(),
                                    )),
                            )
                            .child(
                                text_view()
                                    .w_full()
                                    .markdown({
                                        let stream = st_md_inner.stream_text();
                                        move || k::some_sh(stream.get())
                                    })
                                    .options(streaming_md_opts()),
                            )
                            .into_element()
                    },
                ))
                .into_element()
        },
    )
    .into_element()
}

fn streaming_md_opts() -> MarkdownOptions {
    MarkdownOptions {
        streaming: true,
        math: false,
        ..Default::default()
    }
}
