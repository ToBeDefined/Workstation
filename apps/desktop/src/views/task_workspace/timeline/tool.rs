use super::*;

pub(super) fn tool_card(st: Store, item: ReadSignal<Arc<TimelineItem>>, m: Motion) -> View {
    let init = item.get();
    let init_badge = workstation_desktop_core::derive_tool_status_badge(&init.state, &init.kind);
    let expanded = k::DisclosureState::new(init_badge.is_running || init_badge.is_failed);
    let toggle_tid = format!("tool-card-toggle-{}", init.seq);
    let copy_output_tid = format!("btn-tool-copy-output-{}", init.seq);

    k::flat_card()
        .w_full()
        .overflow_hidden()
        .bg(Paint::InsetPanel.color())
        .border_color(move || {
            let it = item.get();
            if workstation_desktop_core::derive_tool_status_badge(&it.state, &it.kind).is_failed {
                Paint::Error.color().opacity(0.35)
            } else {
                Paint::Divider.color()
            }
        })
        .bind_motion(&m)
        .child(
            view()
                .flex_col()
                .child(
                    k::interactive_row(&toggle_tid, move || {
                        expanded.toggle();
                    })
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(Metric::InsetRelaxed.points())
                    .px(k::Space::Lg.to_points())
                    .py(k::Space::Md.to_points())
                    .expanded(move || Some(expanded.is_open()))
                    .hover(|s| s.bg(Paint::HoverFaint.color()))
                    .child(
                        text(move || if expanded.is_open() { "▾" } else { "▸" })
                            .text_size(Metric::TypeSmall.points())
                            .text_color(Paint::Hint.color())
                            .w(Metric::WidthGlyph.points()),
                    )
                    .child(tool_state_dot(item))
                    .child(
                        text(move || k::sh(item.get().title.as_str()))
                            .text_size(Metric::TypeLabel.points())
                            .font_family("SF Mono, Menlo, monospace")
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(Paint::Body.color())
                            .flex_none(),
                    )
                    .child(
                        text(move || {
                            let it = item.get();
                            let summary = it
                                .text
                                .lines()
                                .next()
                                .filter(|s| !s.is_empty())
                                .or_else(|| it.output.lines().next())
                                .unwrap_or("");
                            k::sh(crate::timeline::truncate_chars(summary, 100))
                        })
                        .text_size(Metric::TypeSmall.points())
                        .font_family("SF Mono, Menlo, monospace")
                        .text_color(Paint::Hint.color())
                        .number_of_lines(1)
                        .flex_1(),
                    )
                    .child(k::pill_dynamic(
                        move || {
                            let it = item.get();
                            k::sh(
                                workstation_desktop_core::derive_tool_status_badge(
                                    &it.state, &it.kind,
                                )
                                .label,
                            )
                        },
                        move || {
                            let it = item.get();
                            workstation_desktop_core::derive_tool_status_badge(&it.state, &it.kind)
                                .tone
                        },
                    )),
                )
                .child(when(
                    move || expanded.is_open(),
                    move || {
                        let st_copy = st.clone();
                        let copy_tid = copy_output_tid.clone();
                        view()
                            .flex_col()
                            .gap(k::Space::Md.to_points())
                            .mx(k::Space::Lg.to_points())
                            .mb(Metric::InsetField.points())
                            .child(when(
                                move || !item.get().text.is_empty(),
                                move || {
                                    view()
                                        .flex_col()
                                        .gap(k::Space::Xs.to_points())
                                        .child(k::text_label("输入参数", 10.5, Paint::Hint.color()))
                                        .child(
                                            k::well().p(Metric::InsetField.points()).child(
                                                text(move || k::sh(item.get().text.as_str()))
                                                    .text_size(Metric::TypeSmall.points())
                                                    .font_family("SF Mono, Menlo, monospace")
                                                    .text_color(Paint::Secondary.color())
                                                    .select_text(),
                                            ),
                                        )
                                        .into_element()
                                },
                            ))
                            .child(when(
                                move || !item.get().output.is_empty(),
                                move || {
                                    let st_btn = st_copy.clone();
                                    let btn_tid = copy_tid.clone();
                                    view()
                                        .flex_col()
                                        .gap(k::Space::Xs.to_points())
                                        .child(
                                            view()
                                                .flex_row()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    text(move || {
                                                        let it = item.get();
                                                        if workstation_desktop_core::derive_tool_status_badge(
                                                            &it.state,
                                                            &it.kind,
                                                        )
                                                        .is_failed
                                                        {
                                                            "错误输出"
                                                        } else {
                                                            "输出结果"
                                                        }
                                                    })
                                                    .text_size(Metric::TypeBadge.points())
                                                    .text_color(Paint::Hint.color()),
                                                )
                                                .child(k::btn_small(
                                                    "复制输出",
                                                    k::BtnKind::Ghost,
                                                    &btn_tid,
                                                    move || {
                                                        let out_txt = item.get().output.clone();
                                                        spawn(async move {
                                                            let _ = set_clipboard_text(out_txt).await;
                                                        });
                                                        st_btn.set_notice(
                                                            "已复制工具输出到剪贴板",
                                                            "ok",
                                                        );
                                                    },
                                                )),
                                        )
                                        .child(
                                            k::well().p(Metric::InsetField.points()).child(
                                                scroll().max_h(Metric::HeightShortList.points()).w_full().child(
                                                    text(move || k::sh(item.get().output.as_str()))
                                                        .text_size(Metric::TypeSmall.points())
                                                        .font_family("SF Mono, Menlo, monospace")
                                                        .text_color(Paint::Secondary.color())
                                                        .select_text(),
                                                ),
                                            ),
                                        )
                                        .into_element()
                                },
                            ))
                            .into_element()
                    },
                )),
        )
}

fn tool_state_dot(item: ReadSignal<Arc<TimelineItem>>) -> View {
    view()
        .size(Metric::DotDefault.points())
        .flex_none()
        .items_center()
        .justify_center()
        .child(when(
            move || {
                let it = item.get();
                let b = workstation_desktop_core::derive_tool_status_badge(&it.state, &it.kind);
                b.is_running && !b.is_failed
            },
            || {
                view()
                    .size(Metric::DotDefault.points())
                    .rounded_full()
                    .bg(Paint::Action.color())
                    .animate_pulse()
                    .into_element()
            },
        ))
        .child(when(
            move || {
                let it = item.get();
                let b = workstation_desktop_core::derive_tool_status_badge(&it.state, &it.kind);
                !b.is_running || b.is_failed
            },
            move || {
                view()
                    .size(Metric::DotDefault.points())
                    .rounded_full()
                    .bg(move || {
                        let it = item.get();
                        if workstation_desktop_core::derive_tool_status_badge(&it.state, &it.kind)
                            .is_failed
                        {
                            Paint::Error.color()
                        } else {
                            Paint::Success.color()
                        }
                    })
                    .into_element()
            },
        ))
}
