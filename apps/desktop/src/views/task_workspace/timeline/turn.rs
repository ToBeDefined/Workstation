use super::*;

pub(super) fn timeline_row(st: Store, item: ReadSignal<Arc<TimelineItem>>) -> AnyElement {
    let m = motion().entering(MotionPreset::FadeInUp);
    let init_item = item.get();

    match init_item.kind.as_str() {
        "user" => view()
            .w_full()
            .flex_row()
            .justify_end()
            .bind_motion(&m)
            .child(
                view()
                    .max_w(Metric::WidthDialog.points())
                    .bg(Paint::ActionTint.color())
                    .border(Metric::StrokeOutline.points())
                    .border_color(Paint::Action.color().opacity(0.24))
                    .rounded(Metric::CornerModal.points())
                    .border_curve(BorderCurve::Continuous)
                    .px(Metric::InsetSection.points())
                    .py(Metric::InsetField.points())
                    .flex_col()
                    .gap(Metric::InsetDense.points())
                    .child(
                        text(move || k::sh(item.get().title.as_str()))
                            .text_size(Metric::TypeCaption.points())
                            .text_color(Paint::ActionSurface.color())
                            .line_height(Metric::LineCompact.points()),
                    )
                    .child(
                        text(move || k::sh(item.get().text.as_str()))
                            .text_size(Metric::TypeBody.points())
                            .line_height(Metric::LineHeading.points())
                            .text_color(Paint::Body.color())
                            .select_text(),
                    ),
            )
            .into_element(),
        "agent" => {
            let st_copy = st.clone();
            let copy_tid = format!("btn-agent-copy-{}", init_item.seq);
            view()
                .w_full()
                .flex_col()
                .gap(k::Space::Md.to_points())
                .py(k::Space::Xs.to_points())
                .bind_motion(&m)
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(Metric::InsetRowPlus.points())
                                .child(k::brand_tile(19.0))
                                .child(k::text_label("Agent", 11.5, Paint::ActionSurface.color())),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(k::Space::Md.to_points())
                                .child(k::btn_small(
                                    "复制",
                                    k::BtnKind::Ghost,
                                    &copy_tid,
                                    move || {
                                        let txt = item.get().text.clone();
                                        spawn(async move {
                                            let _ = set_clipboard_text(txt).await;
                                        });
                                        st_copy.set_notice("已复制 Agent 回复到剪贴板", "ok");
                                    },
                                ))
                                .child(
                                    text(move || {
                                        k::sh(crate::timeline::format_time_hms(item.get().ts))
                                    })
                                    .text_size(Metric::TypeBadge.points())
                                    .text_color(Paint::Hint.color())
                                    .font_family("SF Mono, Menlo, monospace"),
                                ),
                        ),
                )
                .child(
                    text_view()
                        .w_full()
                        .markdown(move || k::some_sh(item.get().text.as_str()))
                        .options(static_md_opts()),
                )
                .into_element()
        }
        "tool" | "tool_err" => tool_card(st, item, m).into_element(),
        "checkpoint" => {
            let cp_id_for_tid = init_item.checkpoint_id.clone();
            let st_can = st.clone();
            let st_click = st.clone();
            let st_no_git = st.clone();
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(Metric::InsetField.points())
                .px(k::Space::Lg.to_points())
                .py(k::Space::Md.to_points())
                .rounded(Metric::CornerPanel.points())
                .bg(Paint::InsetPanel.color())
                .border(Metric::StrokeOutline.points())
                .border_color(Paint::Action.color().opacity(0.24))
                .bind_motion(&m)
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(k::Space::Md.to_points())
                        .flex_1()
                        .child(k::pill_dynamic(
                            move || k::sh(format!("Turn {}", item.get().attempt)),
                            || "accent",
                        ))
                        .child(
                            text(move || k::sh(item.get().title.as_str()))
                                .text_size(Metric::TypeLabel.points())
                                .text_color(Paint::Body.color()),
                        )
                        .child(
                            text(move || k::sh(item.get().text.as_str()))
                                .text_size(Metric::TypeBadge.points())
                                .text_color(Paint::Hint.color())
                                .font_family("SF Mono, Menlo, monospace"),
                        ),
                )
                .child(when(
                    move || {
                        let it = item.get();
                        st_can.ledger().get().is_git_repo
                            && resolve_checkpoint(&st_can, &it).is_some()
                    },
                    move || {
                        let st_fk = st_click.clone();
                        let st_rw = st_click.clone();
                        view()
                            .flex_row()
                            .items_center()
                            .gap(k::Space::Sm.to_points())
                            .child(k::btn_small(
                                "从快照分叉",
                                k::BtnKind::Secondary,
                                &format!("btn-timeline-fork-{cp_id_for_tid}"),
                                move || {
                                    let cur = item.get();
                                    if let Some(cp) = resolve_checkpoint(&st_fk, &cur) {
                                        st_fk.request_fork(cp);
                                    }
                                },
                            ))
                            .child(k::btn_small(
                                "回退到此快照",
                                k::BtnKind::Secondary,
                                &format!("btn-timeline-rewind-{cp_id_for_tid}"),
                                move || {
                                    let cur = item.get();
                                    if let Some(cp) = resolve_checkpoint(&st_rw, &cur) {
                                        st_rw.request_rewind(cp);
                                    }
                                },
                            ))
                            .into_element()
                    },
                ))
                .child(when(
                    move || {
                        let it = item.get();
                        !(st_no_git.ledger().get().is_git_repo
                            && resolve_checkpoint(&st_no_git, &it).is_some())
                    },
                    move || {
                        k::text_label("非 Git 工作区（已禁用）", 10.5, Paint::Hint.color())
                            .into_element()
                    },
                ))
                .into_element()
        }
        "verify" | "done" | "error" | "gate" | "rewind" => {
            let tone_of = |it: &TimelineItem| -> String {
                if it.kind == "gate" {
                    "warn".to_string()
                } else {
                    it.tone.clone()
                }
            };
            view()
                .w_full()
                .flex_row()
                .items_start()
                .gap(Metric::InsetPanel.points())
                .p(Metric::InsetPanel.points())
                .rounded(Metric::CornerPanel.points())
                .bg(move || Paint::Status(&tone_of(&item.get())).color().opacity(0.06))
                .border(Metric::StrokeOutline.points())
                .border_color(move || Paint::Status(&tone_of(&item.get())).color().opacity(0.20))
                .bind_motion(&m)
                .child(
                    view()
                        .w(Metric::WidthIndicator.points())
                        .h(Metric::HeightChip.points())
                        .rounded_full()
                        .bg(move || Paint::Status(&tone_of(&item.get())).color().opacity(0.16))
                        .items_center()
                        .justify_center()
                        .flex_none()
                        .child(
                            text(move || {
                                let it = item.get();
                                let tone = tone_of(&it);
                                k::sh(workstation_desktop_core::timeline_event_glyph(
                                    &it.kind, &tone,
                                ))
                            })
                            .text_size(Metric::TypeCaption.points())
                            .font_weight(FontWeight::BOLD)
                            .text_color(move || Paint::Status(&tone_of(&item.get())).color()),
                        ),
                )
                .child(
                    view()
                        .flex_1()
                        .flex_col()
                        .gap(k::Space::Xs.to_points())
                        .child(
                            text(move || k::sh(item.get().title.as_str()))
                                .text_size(Metric::TypeControl.points())
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || Paint::Status(&tone_of(&item.get())).color()),
                        )
                        .child(when(
                            move || !item.get().text.is_empty(),
                            move || {
                                text(move || k::sh(item.get().text.as_str()))
                                    .text_size(Metric::TypeLabel.points())
                                    .line_height(Metric::LineReading.points())
                                    .text_color(Paint::Secondary.color())
                                    .select_text()
                                    .into_element()
                            },
                        )),
                )
                .into_element()
        }
        _ => view().into_element(),
    }
}
