use super::*;

pub(super) fn primary_row(st: Store, window_id: &str) -> View {
    let win_id = window_id.to_string();
    let sw = st.wf_studio.clone();
    view()
        .w_full()
        .h(Metric::HeightPrimaryToolbar.points())
        .flex_none()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(k::Space::Md.to_points())
        .px(k::Space::Lg.to_points())
        .child(
            view()
                .flex_1()
                .min_w(k::Space::None.to_points())
                .overflow_hidden()
                .flex_row()
                .items_center()
                .gap(k::Space::Md.to_points())
                .child(
                    k::btn_small("← 任务", k::BtnKind::Ghost, "btn-studio-back-tasks", {
                        let c = st.clone();
                        move || c.set_tab("task")
                    })
                    .flex_none(),
                )
                .child(view().flex_none().child(k::select_pills(
                    &[("template", "模板工坊"), ("instance", "实例编排")],
                    sw.mode.read_only(),
                    {
                        let c = st.clone();
                        move |v| c.studio_request_switch_mode(&v)
                    },
                    "studio-mode-",
                )))
                .child(
                    view()
                        .flex_1()
                        .min_w(k::Space::None.to_points())
                        .overflow_hidden()
                        .flex_col()
                        .gap(Metric::InsetTight.points())
                        .child(
                            text({
                                let s = sw.clone();
                                move || {
                                    if s.mode.get() == "instance" {
                                        let t = s.instance_task_title.get();
                                        if t.is_empty() {
                                            k::sh("未选择实例任务")
                                        } else {
                                            k::sh(t)
                                        }
                                    } else {
                                        let n = s.current_tpl_name.get();
                                        if n.trim().is_empty() {
                                            k::sh("未命名工作流模板")
                                        } else {
                                            k::sh(n)
                                        }
                                    }
                                }
                            })
                            .text_size(Metric::TypeControl.points())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(Paint::Body.color())
                            .truncate()
                            .whitespace_nowrap()
                            .number_of_lines(1),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(k::Space::Sm.to_points())
                                .overflow_hidden()
                                .child(
                                    text({
                                        let s = sw.clone();
                                        move || {
                                            if s.mode.get() == "instance" {
                                                k::sh(format!(
                                                    "图 v{} · {}",
                                                    s.base_graph_version.get(),
                                                    if s.instance_task_id.get().is_empty() {
                                                        "未加载"
                                                    } else {
                                                        "在线实例"
                                                    }
                                                ))
                                            } else if s.current_tpl_builtin.get() {
                                                k::sh("内置模板基准（只读）")
                                            } else if s.current_tpl_id.get().is_empty() {
                                                k::sh("未保存的新蓝图")
                                            } else if s.current_tpl_head_version.get() > 0 {
                                                k::sh(format!(
                                                    "已发布 v{}",
                                                    s.current_tpl_head_version.get()
                                                ))
                                            } else {
                                                k::sh("草稿模板（未发布）")
                                            }
                                        }
                                    })
                                    .text_size(Metric::TypeBadge.points())
                                    .text_color(Paint::Hint.color())
                                    .number_of_lines(1),
                                )
                                .child(
                                    text({
                                        let s = sw.clone();
                                        move || {
                                            if s.graph_dirty.get() || s.draft_dirty.get() {
                                                k::sh(if s.mode.get() == "instance" {
                                                    "● 未应用更改"
                                                } else {
                                                    "● 未发布更改"
                                                })
                                            } else {
                                                k::sh("")
                                            }
                                        }
                                    })
                                    .text_size(Metric::TypeBadge.points())
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(Paint::Warning.color())
                                    .number_of_lines(1),
                                ),
                        ),
                ),
        )
        .child(
            view()
                .flex_none()
                .flex_row()
                .items_center()
                .gap(k::Space::Sm.to_points())
                .child(when(
                    {
                        let sig = sw.mode;
                        move || sig.get() == "template"
                    },
                    {
                        let cb_st = st.clone();
                        let win_id_t = win_id.clone();
                        move || {
                            let c = cb_st.clone();
                            view()
                                .flex_row()
                                .items_center()
                                .gap(k::Space::Sm.to_points())
                                .child(k::btn_small(
                                    "保存草稿",
                                    k::BtnKind::Secondary,
                                    "btn-studio-save-draft",
                                    {
                                        let a = c.clone();
                                        let w = win_id_t.clone();
                                        move || {
                                            a.studio_set_window_hint(&w);
                                            a.studio_request_save_draft_or_save_as()
                                        }
                                    },
                                ))
                                .child(k::btn_small(
                                    "发布 / 另存模板",
                                    k::BtnKind::Primary,
                                    "btn-studio-publish",
                                    {
                                        let a = c.clone();
                                        let w = win_id_t.clone();
                                        move || {
                                            a.studio_set_window_hint(&w);
                                            a.studio_request_publish()
                                        }
                                    },
                                ))
                                .child(k::btn_small(
                                    "以此图新建任务",
                                    k::BtnKind::Secondary,
                                    "btn-studio-open-launch",
                                    {
                                        let a = c.clone();
                                        let w = win_id_t.clone();
                                        move || {
                                            a.studio_set_window_hint(&w);
                                            a.studio_open_launch_modal()
                                        }
                                    },
                                ))
                                .into_element()
                        }
                    },
                ))
                .child(when(
                    {
                        let sig = sw.mode;
                        move || sig.get() == "instance"
                    },
                    {
                        let cb_st = st.clone();
                        let win_id_i = win_id.clone();
                        move || {
                            let c = cb_st.clone();
                            view()
                                .flex_row()
                                .items_center()
                                .gap(k::Space::Sm.to_points())
                                .child(
                                    k::btn_small(
                                        "放弃更改",
                                        k::BtnKind::Ghost,
                                        "btn-studio-discard-edits",
                                        {
                                            let a = c.clone();
                                            move || {
                                                if a.wf_studio.graph_dirty.get()
                                                    || a.wf_studio.draft_dirty.get()
                                                {
                                                    a.studio_request_discard_local_edits();
                                                }
                                            }
                                        },
                                    )
                                    .disabled({
                                        let s = c.wf_studio.clone();
                                        move || !s.graph_dirty.get() && !s.draft_dirty.get()
                                    })
                                    .opacity({
                                        let s = c.wf_studio.clone();
                                        move || {
                                            if s.graph_dirty.get() || s.draft_dirty.get() {
                                                1.0_f32
                                            } else {
                                                0.45_f32
                                            }
                                        }
                                    })
                                    .accessibility_state({
                                        let s = c.wf_studio.clone();
                                        move || AccessibilityState {
                                            disabled: !s.graph_dirty.get() && !s.draft_dirty.get(),
                                            ..Default::default()
                                        }
                                    }),
                                )
                                .child(k::btn_small(
                                    "仅保存图",
                                    k::BtnKind::Secondary,
                                    "btn-studio-apply-save",
                                    {
                                        let a = c.clone();
                                        let w = win_id_i.clone();
                                        move || {
                                            a.studio_set_window_hint(&w);
                                            a.studio_request_apply_instance(false)
                                        }
                                    },
                                ))
                                .child(k::btn_small(
                                    "保存并运行",
                                    k::BtnKind::Primary,
                                    "btn-studio-apply-run",
                                    {
                                        let a = c.clone();
                                        let w = win_id_i.clone();
                                        move || {
                                            a.studio_set_window_hint(&w);
                                            a.studio_request_apply_instance(true)
                                        }
                                    },
                                ))
                                .child(k::btn_small(
                                    "新建任务",
                                    k::BtnKind::Secondary,
                                    "btn-studio-inst-launch",
                                    {
                                        let a = c.clone();
                                        let w = win_id_i.clone();
                                        move || {
                                            a.studio_set_window_hint(&w);
                                            a.studio_open_launch_modal()
                                        }
                                    },
                                ))
                                .into_element()
                        }
                    },
                )),
        )
}
