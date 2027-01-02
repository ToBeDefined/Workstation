use super::*;

pub(crate) fn history_view(st: Store) -> View {
    let mode_sig = st.wf_studio.mode;
    view()
        .flex_col()
        .w_full()
        .child(when(move || mode_sig.get() == "template", {
            let cb = st.clone();
            move || tpl_history_body(cb.clone()).into_element()
        }))
        .child(when(move || mode_sig.get() == "instance", {
            let cb = st.clone();
            move || inst_history_body(cb.clone()).into_element()
        }))
}

fn diff_lines_view(
    title_sig: impl IntoReactive<SharedString>,
    lines_sig: Signal<Vec<String>>,
) -> View {
    view()
        .flex_col()
        .gap(k::Space::Xs.to_points())
        .child(
            text(title_sig)
                .text_size(Metric::TypeSmall.points())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(Paint::ActionSurface.color()),
        )
        .child(each(
            move || lines_sig.get(),
            |l: &String| l.clone(),
            |item: ReadSignal<String>, _| -> AnyElement {
                text(move || k::sh(item.get()))
                    .text_size(Metric::TypeTimestamp.points())
                    .font_family("SF Mono, Menlo, monospace")
                    .text_color(Paint::Secondary.color())
                    .into_element()
            },
        ))
}

fn tpl_history_body(st: Store) -> View {
    let s = st.wf_studio.clone();

    let live_diff_card = view()
        .flex_col()
        .gap(Metric::InsetDense.points())
        .p(Metric::InsetPanel.points())
        .rounded(Metric::CornerPanel.points())
        .bg(Paint::Panel.color())
        .border(Metric::StrokeOutline.points())
        .border_color(Paint::Outline.color())
        .child(k::field_label("当前画布 vs 最近已发布版本"))
        .child(
            text({
                let st_pub_d = st.clone();
                move || k::sh(st_pub_d.studio_publish_diff_summary())
            })
            .text_size(Metric::TypeSmall.points())
            .font_weight(FontWeight::MEDIUM)
            .text_color(Paint::ActionSurface.color()),
        );

    view()
        .flex_col()
        .gap(Metric::InsetField.points())
        .p(k::Space::Lg.to_points())
        .w_full()
        .child(k::heading(
            "模板版本历史（不可变快照）",
            workstation_ui_kit::tokens::typography::SIZE_MD,
        ))
        .child(live_diff_card)
        .child(when(
            {
                let s = s.clone();
                move || s.loaded_from_draft.get() && s.current_tpl_head_version.get() > 0
            },
            {
                let cb = st.clone();
                move || {
                    k::btn_small(
                        "放弃草稿预览，载入已发布版",
                        k::BtnKind::Secondary,
                        "studio-use-published-btn",
                        {
                            let a = cb.clone();
                            move || a.studio_use_published_instead_of_draft()
                        },
                    )
                    .into_element()
                }
            },
        ))
        .child(when(
            {
                let s = s.clone();
                move || s.versions.get().is_empty()
            },
            || {
                k::text_label(
                    "当前模板尚无发布版本记录。点击工具栏「发布 / 另存模板」创建首个不可变版本。",
                    10.8,
                    Paint::Hint.color(),
                )
                .into_element()
            },
        ))
        .child(each(
            {
                let s = s.clone();
                move || s.versions.get()
            },
            |v: &crate::types::WorkflowTemplateVersionMeta| v.version.to_string(),
            {
                let st_items = st.clone();
                move |item: ReadSignal<crate::types::WorkflowTemplateVersionMeta>,
                      _|
                      -> AnyElement {
                    let ver = item.get().version;
                    let note = item.get().note.clone();
                    let ts = item.get().created_at;
                    let nc = item.get().node_count;
                    let s = st_items.wf_studio.clone();
                    view()
                        .flex_col()
                        .gap(k::Space::Sm.to_points())
                        .p(Metric::InsetField.points())
                        .rounded(Metric::CornerInput.points())
                        .bg(Paint::Panel.color())
                        .border(Metric::StrokeOutline.points())
                        .border_color(move || {
                            if s.current_tpl_head_version.get() == ver {
                                Paint::Action.color().opacity(0.6)
                            } else {
                                Paint::Outline.color()
                            }
                        })
                        .test_id(&format!("studio-tpl-version-{}", ver))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(k::text_label(
                                    format!("v{} · {} 节点", ver, nc),
                                    11.8,
                                    Paint::Body.color(),
                                ))
                                .child(k::pill(
                                    {
                                        let s = s.clone();
                                        move || {
                                            if item.get().version
                                                == s.current_tpl_head_version.get()
                                            {
                                                k::sh("最新发布")
                                            } else {
                                                k::sh("历史版本")
                                            }
                                        }
                                    },
                                    "accent",
                                )),
                        )
                        .child(k::text_label(
                            if note.is_empty() {
                                "（无版本备注）".to_string()
                            } else {
                                note
                            },
                            10.8,
                            Paint::Secondary.color(),
                        ))
                        .child(k::text_label(
                            crate::timeline::format_time_hms(ts),
                            10.0,
                            Paint::Hint.color(),
                        ))
                        .child(
                            view()
                                .flex_row()
                                .gap(k::Space::Xs.to_points())
                                .child(k::btn_small(
                                    "对比",
                                    k::BtnKind::Ghost,
                                    &format!("studio-tpl-ver-diff-{}", ver),
                                    {
                                        let c = st_items.clone();
                                        move || c.studio_compare_template_version(ver)
                                    },
                                ))
                                .child(k::btn_small(
                                    "载入画布",
                                    k::BtnKind::Secondary,
                                    &format!("studio-tpl-ver-load-{}", ver),
                                    {
                                        let c = st_items.clone();
                                        move || c.studio_load_version_to_canvas(ver)
                                    },
                                ))
                                .child(k::btn_small(
                                    "回滚发布",
                                    k::BtnKind::Ghost,
                                    &format!("studio-tpl-ver-rb-{}", ver),
                                    {
                                        let c = st_items.clone();
                                        move || c.studio_rollback_template_version(ver)
                                    },
                                )),
                        )
                        .into_element()
                }
            },
        ))
        .child(when(
            {
                let sig = s.history_diff_title;
                move || !sig.get().is_empty()
            },
            {
                let s = s.clone();
                move || {
                    diff_lines_view(
                        {
                            let sig = s.history_diff_title;
                            move || sig.get()
                        },
                        s.history_diff_lines,
                    )
                    .into_element()
                }
            },
        ))
}

fn inst_history_body(st: Store) -> View {
    let s = st.wf_studio.clone();

    let local_diff_card = view()
        .flex_col()
        .gap(Metric::InsetDense.points())
        .p(Metric::InsetPanel.points())
        .rounded(Metric::CornerPanel.points())
        .bg(Paint::Panel.color())
        .border(Metric::StrokeOutline.points())
        .border_color(move || {
            if s.graph_dirty.get() {
                Paint::Warning.color().opacity(0.6)
            } else {
                Paint::Outline.color()
            }
        })
        .child(k::field_label("本地画布 vs 线上实例图（应用前预览）"))
        .child(
            text({
                let s = s.clone();
                let st_id_s = st.clone();
                move || {
                    let summary = st_id_s.studio_instance_diff_summary();
                    k::sh(format!(
                        "{}（基于图 v{}）",
                        summary,
                        s.base_graph_version.get()
                    ))
                }
            })
            .text_size(Metric::TypeAnnotation.points())
            .font_weight(FontWeight::MEDIUM)
            .text_color(Paint::ActionSurface.color()),
        )
        .child(each(
            {
                let st_id_l = st.clone();
                move || st_id_l.studio_instance_diff_lines()
            },
            |l: &String| l.clone(),
            |item: ReadSignal<String>, _| -> AnyElement {
                text(move || k::sh(item.get()))
                    .text_size(Metric::TypeTimestamp.points())
                    .font_family("SF Mono, Menlo, monospace")
                    .text_color(Paint::Secondary.color())
                    .number_of_lines(2)
                    .into_element()
            },
        ));

    view()
        .flex_col()
        .gap(Metric::InsetField.points())
        .p(k::Space::Lg.to_points())
        .w_full()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(k::heading(
                    "实例图变更历史",
                    workstation_ui_kit::tokens::typography::SIZE_MD,
                ))
                .child(k::btn_small(
                    "刷新",
                    k::BtnKind::Ghost,
                    "studio-refresh-graph-history-btn",
                    {
                        let c = st.clone();
                        move || c.refresh_studio_graph_history()
                    },
                )),
        )
        .child(local_diff_card)
        .child(each(
            {
                let s = s.clone();
                move || s.graph_history.get()
            },
            |h: &crate::types::HistoryVersionItem| h.graph_version.to_string(),
            {
                let st_items = st.clone();
                move |item: ReadSignal<crate::types::HistoryVersionItem>, _| -> AnyElement {
                    let gv = item.get().graph_version;
                    let actor = item.get().actor.clone();
                    let reason = item.get().reason.clone();
                    let ts = item.get().created_at;
                    let nc = item.get().node_count;
                    let s = st_items.wf_studio.clone();
                    view()
                        .flex_col()
                        .gap(Metric::InsetDense.points())
                        .p(Metric::InsetField.points())
                        .rounded(Metric::CornerInput.points())
                        .bg(Paint::Panel.color())
                        .border(Metric::StrokeOutline.points())
                        .border_color(Paint::Outline.color())
                        .test_id(&format!("studio-graph-version-{}", gv))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(k::text_label(
                                    format!("图 v{} · {} 节点", gv, nc),
                                    11.8,
                                    Paint::Body.color(),
                                ))
                                .child(
                                    text(move || {
                                        k::sh(if s.base_graph_version.get() == gv {
                                            "当前基准"
                                        } else {
                                            ""
                                        })
                                    })
                                    .text_size(Metric::TypeMicro.points())
                                    .text_color(Paint::Success.color()),
                                ),
                        )
                        .child(k::text_label(
                            format!(
                                "{} · {}",
                                if actor.is_empty() { "system" } else { &actor },
                                if reason.is_empty() {
                                    "图变更"
                                } else {
                                    &reason
                                }
                            ),
                            10.5,
                            Paint::Secondary.color(),
                        ))
                        .child(k::text_label(
                            crate::timeline::format_time_hms(ts),
                            10.0,
                            Paint::Hint.color(),
                        ))
                        .child(
                            view()
                                .flex_row()
                                .gap(Metric::InsetDense.points())
                                .child(k::btn_small(
                                    "对比当前画布",
                                    k::BtnKind::Ghost,
                                    &format!("studio-graph-ver-diff-{}", gv),
                                    {
                                        let c = st_items.clone();
                                        move || c.studio_compare_graph_version(gv)
                                    },
                                ))
                                .child(k::btn_small(
                                    "回滚到此版本",
                                    k::BtnKind::Secondary,
                                    &format!("studio-graph-ver-rb-{}", gv),
                                    {
                                        let c = st_items.clone();
                                        move || c.studio_rollback_graph_version(gv)
                                    },
                                )),
                        )
                        .into_element()
                }
            },
        ))
        .child(when(
            {
                let sig = s.history_diff_title;
                move || !sig.get().is_empty()
            },
            {
                let s = s.clone();
                move || {
                    diff_lines_view(
                        {
                            let sig = s.history_diff_title;
                            move || sig.get()
                        },
                        s.history_diff_lines,
                    )
                    .into_element()
                }
            },
        ))
}
