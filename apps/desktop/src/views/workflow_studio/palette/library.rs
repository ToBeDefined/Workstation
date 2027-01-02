use super::*;

pub(super) fn tpl_library_view(st: Store, window_id: &str) -> View {
    let win_tc = window_id.to_string();
    let cat_row1 = view()
        .flex_row()
        .gap(k::Space::Xs.to_points())
        .child(cat_chip("all", "全部", st.clone()))
        .child(cat_chip("delivery", "交付", st.clone()))
        .child(cat_chip("ios", "iOS", st.clone()))
        .child(cat_chip("android", "Android", st.clone()));
    let cat_row2 = view()
        .flex_row()
        .gap(k::Space::Xs.to_points())
        .items_center()
        .child(cat_chip("fullstack", "多仓", st.clone()))
        .child(cat_chip("review", "审查", st.clone()))
        .child(cat_chip("custom", "自定义", st.clone()));

    view()
        .flex_col()
        .h_full()
        .w_full()
        .child(
            view()
                .px(Metric::InsetField.points())
                .pb(Metric::InsetRowPlus.points())
                .flex_col()
                .gap(k::Space::Sm.to_points())
                .child(
                    view()
                        .flex_row()
                        .gap(k::Space::Sm.to_points())
                        .items_end()
                        .child(view().flex_1().min_w(k::Space::None.to_points()).child(
                            k::labeled_text_field_on_change(
                                ui_copy::STUDIO_FIELD_TPL_SEARCH,
                                st.wf_studio.tpl_search,
                                "搜索模板名称或标签…",
                                "input-studio-tpl-search",
                                false,
                                30.0,
                                {
                                    let c = st.clone();
                                    move |q| c.studio_set_tpl_search(q)
                                },
                            ),
                        ))
                        .child(k::btn_small(
                            "+ 新建",
                            k::BtnKind::Primary,
                            "studio-new-template-btn",
                            {
                                let c = st.clone();
                                move || c.studio_new_template()
                            },
                        )),
                )
                .child(cat_row1)
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(cat_row2)
                        .child(
                            text({
                                let sig = st.wf_studio.tpl_total;
                                move || k::sh(format!("共 {}", sig.get()))
                            })
                            .text_size(Metric::TypeMicro.points())
                            .text_color(Paint::Hint.color()),
                        ),
                ),
        )
        .child(
            scroll().flex_1().w_full().child(
                view()
                    .px(Metric::InsetRelaxed.points())
                    .pb(Metric::InsetSection.points())
                    .flex_col()
                    .gap(k::Space::Sm.to_points())
                    .child(each(
                        {
                            let s = st.wf_studio.clone();
                            move || {
                                let _ = s.tpl_total.get();
                                s.templates.get()
                            }
                        },
                        |t: &WorkflowTemplateSummary| {
                            format!(
                                "{}|{}|{}|{}",
                                t.id, t.head_version, t.has_draft, t.updated_at
                            )
                        },
                        {
                            let c = st.clone();
                            move |item: ReadSignal<WorkflowTemplateSummary>, _| -> AnyElement {
                                let win_tc_c = win_tc.clone();
                                tpl_card(c.clone(), item.get(), &win_tc_c).into_element()
                            }
                        },
                    ))
                    .child(when(
                        {
                            let sig = st.wf_studio.templates;
                            move || sig.get().is_empty()
                        },
                        || {
                            k::text_label(
                                "没有匹配的模板。可点击「+ 新建」从零设计。",
                                11.0,
                                Paint::Hint.color(),
                            )
                            .into_element()
                        },
                    )),
            ),
        )
}

fn tpl_card(st: Store, t: WorkflowTemplateSummary, window_id: &str) -> View {
    let win_for_open = window_id.to_string();
    let tid = t.id.clone();
    let tid_open = t.id.clone();
    let tid_dup = t.id.clone();
    let tid_arch = t.id.clone();
    let head_v = t.head_version;
    let builtin = t.builtin;
    let has_draft = t.has_draft;
    let node_cnt = t.node_count;
    let cat = t.category.clone();
    let desc = t.description.clone();
    let name = t.name.clone();
    let cur_id = st.wf_studio.current_tpl_id;
    let tid_sel = t.id.clone();

    view()
        .flex_col()
        .rounded(Metric::CornerPanel.points())
        .bg(Paint::Panel.color())
        .border(Metric::StrokeOutline.points())
        .border_color(move || {
            if cur_id.get() == tid_sel {
                Paint::Action.color()
            } else {
                Paint::Outline.color()
            }
        })
        .transition_colors()
        .duration(140.0)
        .child(
            k::interactive_row(&format!("studio-tpl-card-{}", tid), {
                let c = st.clone();
                let w = win_for_open.clone();
                move || {
                    c.studio_set_window_hint(&w);
                    c.studio_request_open_template(&tid_open)
                }
            })
            .w_full()
            .flex_col()
            .gap(Metric::InsetDense.points())
            .p(Metric::InsetField.points())
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(k::Space::Xs.to_points())
                    .child(
                        text(name.clone())
                            .text_size(Metric::TypeLabel.points())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(Paint::Body.color())
                            .flex_1()
                            .number_of_lines(1),
                    )
                    .child(k::pill(
                        if builtin {
                            "内置".to_string()
                        } else if has_draft {
                            "草稿".to_string()
                        } else if head_v > 0 {
                            format!("v{}", head_v)
                        } else {
                            "未发布".into()
                        },
                        if builtin {
                            "accent"
                        } else if has_draft {
                            "warn"
                        } else {
                            "ok"
                        },
                    )),
            )
            .child(
                text(desc.clone())
                    .text_size(Metric::TypeBadge.points())
                    .line_height(Metric::LineCaption.points())
                    .text_color(Paint::Hint.color())
                    .number_of_lines(2),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(k::text_label(
                        format!("{} 节点 · {}", node_cnt, category_zh(&cat)),
                        10.0,
                        Paint::Hint.color(),
                    ))
                    .child(
                        text({
                            let cs = cur_id;
                            let tc = tid.clone();
                            move || {
                                k::sh(if cs.get() == tc {
                                    "当前已载入"
                                } else {
                                    ""
                                })
                            }
                        })
                        .text_size(Metric::TypeMicro.points())
                        .text_color(Paint::ActionSurface.color()),
                    ),
            ),
        )
        .child(when(
            {
                let cs = cur_id;
                let tid_c = tid.clone();
                move || cs.get() == tid_c && !builtin
            },
            {
                let st_w = st.clone();
                let dup_id = tid_dup.clone();
                let arch_id = tid_arch.clone();
                move || {
                    let d_id = dup_id.clone();
                    let a_id = arch_id.clone();
                    view()
                        .flex_row()
                        .gap(Metric::InsetDense.points())
                        .px(Metric::InsetField.points())
                        .pb(k::Space::Md.to_points())
                        .child(k::btn_small(
                            "另存副本",
                            k::BtnKind::Ghost,
                            &format!("studio-dup-tpl-{}", d_id),
                            {
                                let c = st_w.clone();
                                move || c.studio_duplicate_current_template()
                            },
                        ))
                        .child(k::btn_small(
                            "归档",
                            k::BtnKind::Ghost,
                            &format!("studio-archive-tpl-{}", a_id),
                            {
                                let c = st_w.clone();
                                let target = a_id.clone();
                                move || c.studio_archive_template(&target)
                            },
                        ))
                        .into_element()
                }
            },
        ))
}
