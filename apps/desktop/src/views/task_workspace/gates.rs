use crate::state::Store;
use crate::theme as t;
use crate::types::GateRecord;
use crate::ui_kit as k;
use crate::ui_kit::card;
use nsh_core::prelude::*;

pub(super) fn gate_strip(st: Store) -> AnyElement {
    let st_cond = st.clone();
    when(
        move || {
            let l = st_cond.ledger().get();
            !l.open_gates.is_empty() || !l.child_open_gates.is_empty()
        },
        move || {
            let st_items = st.clone();
            let st_rows = st.clone();
            let st_child_cond = st.clone();
            let st_child_items = st.clone();
            let st_child_rows = st.clone();
            view()
                .px(px(20.0))
                .pt(px(10.0))
                .flex_col()
                .gap(px(8.0))
                .child(each(
                    move || st_items.ledger().get().open_gates.clone(),
                    |g: &GateRecord| g.id.clone(),
                    move |g: ReadSignal<GateRecord>, _| -> AnyElement {
                        gate_card(st_rows.clone(), g).into_element()
                    },
                ))
                .child(when(
                    move || !st_child_cond.ledger().get().child_open_gates.is_empty(),
                    move || {
                        let st_ci = st_child_items.clone();
                        let st_cr = st_child_rows.clone();
                        view()
                            .flex_col()
                            .gap(px(8.0))
                            .pt(px(4.0))
                            .child(
                                k::text_label(
                                    "子任务门禁 · 可直接在此裁决，无需进入子任务",
                                    11.5,
                                    t::warn(),
                                )
                                .test_id("child-gates-banner"),
                            )
                            .child(each(
                                move || st_ci.ledger().get().child_open_gates.clone(),
                                |g: &GateRecord| g.id.clone(),
                                move |g: ReadSignal<GateRecord>, _| -> AnyElement {
                                    gate_card(st_cr.clone(), g).into_element()
                                },
                            ))
                            .into_element()
                    },
                ))
        },
    )
    .into_element()
}

pub fn gate_card(st: Store, gate: ReadSignal<GateRecord>) -> View {
    let m = motion().entering(MotionPreset::FadeInDown);
    let st_badge = st.clone();
    let st_note = st.clone();
    let st_err_c = st.clone();
    let st_err_b = st.clone();
    let st_btns = st.clone();
    let st_for_more = st.clone();

    let tech_open = k::DisclosureState::new(false);
    let more_open = k::DisclosureState::new(false);

    let g_init = gate.get();
    let gid_init = g_init.id;
    let _ = st.gate_note_signal_with_prefill(
        &gid_init,
        if g_init.is_secret == Some(true) {
            None
        } else {
            g_init.prefill.as_deref()
        },
    );
    let gid_for_tech_tid = gid_init.clone();
    let gid_for_tech_panel = gid_init.clone();
    let gid_for_more_tid = gid_init.clone();
    let gid_for_more_menu = gid_init;

    card()
        .w_full()
        .bg(t::gate_card_bg())
        .border_color(t::warn().opacity(0.36))
        .p(px(14.0))
        .flex_col()
        .gap(px(10.0))
        .bind_motion(&m)
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    view()
                        .flex_1()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(k::pill_dynamic(
                            move || k::sh(crate::ui_copy::risk_class_label(&gate.get().risk_class)),
                            move || crate::ui_copy::risk_class_tone(&gate.get().risk_class),
                        ))
                        .child(
                            text(move || {
                                let t = gate.get().title;
                                k::sh(if t.is_empty() {
                                    "门禁审批请求".to_string()
                                } else {
                                    t
                                })
                            })
                            .text_size(px(13.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(t::text()),
                        ),
                )
                .child(
                    k::interactive_row(
                        &format!("gate-{gid_for_tech_tid}-tech-toggle"),
                        move || {
                            tech_open.toggle();
                        },
                    )
                    .px(px(6.0))
                    .py(px(3.0))
                    .rounded(px(6.0))
                    .expanded(move || Some(tech_open.is_open()))
                    .hover(|s| s.bg(t::hover_tint(0.05)))
                    .child(
                        text(move || {
                            if tech_open.is_open() {
                                "技术详情 ▾"
                            } else {
                                "技术详情 ▸"
                            }
                        })
                        .text_size(px(11.0))
                        .text_color(t::text_muted()),
                    ),
                ),
        )
        .child(when(
            move || {
                let g = gate.get();
                !crate::ui_copy::format_gate_summary(&g.summary, &g.risk_class).is_empty()
            },
            move || {
                text(move || {
                    let g = gate.get();
                    k::sh(crate::ui_copy::format_gate_summary(
                        &g.summary,
                        &g.risk_class,
                    ))
                })
                .text_size(px(12.2))
                .line_height(px(18.0))
                .text_color(t::text_sec())
                .select_text()
                .into_element()
            },
        ))
        .child(when(
            move || tech_open.is_open(),
            move || {
                k::well()
                    .w_full()
                    .px(px(11.0))
                    .py(px(8.0))
                    .flex_col()
                    .gap(px(4.0))
                    .test_id(&format!("gate-{gid_for_tech_panel}-tech-panel"))
                    .child(
                        text(move || k::sh(format!("修订版本：rev {}", gate.get().revision)))
                            .text_size(px(10.8))
                            .font_family("SF Mono, Menlo, monospace")
                            .text_color(t::text_muted())
                            .select_text(),
                    )
                    .child(
                        text(move || {
                            k::sh(format!(
                                "操作摘要：{}",
                                workstation_desktop_core::short_digest(&gate.get().action_digest)
                            ))
                        })
                        .text_size(px(10.8))
                        .font_family("SF Mono, Menlo, monospace")
                        .text_color(t::text_muted())
                        .select_text(),
                    )
                    .child(
                        text(move || {
                            let g = gate.get();
                            k::sh(format!(
                                "门禁 ID：{} · 风险等级：{}",
                                g.id,
                                if g.risk_class.is_empty() {
                                    "default"
                                } else {
                                    g.risk_class.as_str()
                                }
                            ))
                        })
                        .text_size(px(10.5))
                        .font_family("SF Mono, Menlo, monospace")
                        .text_color(t::text_muted())
                        .select_text(),
                    )
                    .into_element()
            },
        ))
        .child(when(
            move || {
                matches!(
                    gate.get().kind.as_str(),
                    "input_request" | "verify_required" | "plan_approval"
                )
            },
            move || {
                let g = gate.get();
                let spec = workstation_desktop_core::derive_gate_input_spec(
                    &g.kind,
                    g.is_secret,
                    g.multiline,
                    g.prefill.as_deref(),
                );
                let prefill = if spec.use_prefill {
                    g.prefill.as_deref()
                } else {
                    None
                };
                let note_sig_field = st_note.gate_note_signal_with_prefill(&g.id, prefill);
                let is_secret = spec.is_secret;
                let should_focus = st_note.focused_gate_id().get_untracked() == g.id;
                k::labeled_text_field_with(
                    spec.label,
                    note_sig_field,
                    spec.placeholder,
                    &format!("input-gate-note-{}", g.id),
                    spec.is_multiline,
                    spec.height,
                    move |i| {
                        let i = if is_secret { i.masked(true) } else { i };
                        if should_focus { i.auto_focus(true) } else { i }
                    },
                )
                .into_element()
            },
        ))
        .child(when(
            move || {
                let g = gate.get();
                st_err_c.gate_input_error_id().get() == g.id
                    && !st_err_c.gate_input_error().get().is_empty()
            },
            move || {
                let g = gate.get();
                let st_msg = st_err_b.clone();
                text(move || k::sh(st_msg.gate_input_error().get()))
                    .test_id(&format!("gate-input-error-{}", g.id))
                    .text_size(px(11.5))
                    .text_color(t::bad())
                    .into_element()
            },
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(each(
                            move || {
                                let g = gate.get();
                                crate::ui_copy::partition_gate_choices(
                                    &g.risk_class,
                                    &g.choices,
                                    g.recommended.as_deref(),
                                )
                                .immediate
                            },
                            |act: &crate::ui_copy::GateChoiceAction| act.id.clone(),
                            move |act: ReadSignal<crate::ui_copy::GateChoiceAction>,
                                  _|
                                  -> AnyElement {
                                let a0 = act.get();
                                let g0 = gate.get();
                                let st_b = st_btns.clone();
                                let tid = format!("gate-{}-{}", g0.id, a0.id);
                                k::btn(a0.label, a0.kind, &tid, move || {
                                    let g = gate.get();
                                    let choice_id = act.get().id;
                                    if st_b.busy_gate().get() == g.id {
                                        return;
                                    }
                                    let note = st_b.gate_note_signal(&g.id).get();
                                    st_b.resolve_gate_with_note(
                                        &g.id,
                                        &choice_id,
                                        &g.action_digest,
                                        g.revision,
                                        &note,
                                    );
                                })
                                .into_element()
                            },
                        ))
                        .child(k::live_status().child(when(
                            move || st_badge.busy_gate().get() == gate.get().id,
                            || k::text_label("正在提交裁决…", 11.5, t::warn()).into_element(),
                        ))),
                )
                .child(when(
                    move || {
                        let g = gate.get();
                        !crate::ui_copy::partition_gate_choices(
                            &g.risk_class,
                            &g.choices,
                            g.recommended.as_deref(),
                        )
                        .disclosure
                        .is_empty()
                    },
                    move || {
                        k::interactive_row(
                            &format!("gate-{gid_for_more_tid}-more-options"),
                            move || {
                                more_open.toggle();
                            },
                        )
                        .px(px(11.0))
                        .py(px(6.5))
                        .rounded(px(9.0))
                        .bg(t::btn_sec())
                        .border(px(1.0))
                        .border_color(t::border())
                        .expanded(move || Some(more_open.is_open()))
                        .hover(|s| s.bg(t::btn_sec_hover()))
                        .child(
                            text(move || {
                                if more_open.is_open() {
                                    "更多授权选项 ▴"
                                } else {
                                    "更多授权选项 ▾"
                                }
                            })
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t::text_sec()),
                        )
                        .into_element()
                    },
                )),
        )
        .child(when(
            move || {
                if !more_open.is_open() {
                    return false;
                }
                let g = gate.get();
                !crate::ui_copy::partition_gate_choices(
                    &g.risk_class,
                    &g.choices,
                    g.recommended.as_deref(),
                )
                .disclosure
                .is_empty()
            },
            move || {
                let st_m_outer = st_for_more.clone();
                k::well()
                    .w_full()
                    .p(px(8.0))
                    .flex_col()
                    .gap(px(6.0))
                    .test_id(&format!("gate-{gid_for_more_menu}-more-menu"))
                    .child(k::text_label(
                        "更宽泛的自动授权选项（请确认影响范围后选择）",
                        11.0,
                        t::text_muted(),
                    ))
                    .child(each(
                        move || {
                            let g = gate.get();
                            crate::ui_copy::partition_gate_choices(
                                &g.risk_class,
                                &g.choices,
                                g.recommended.as_deref(),
                            )
                            .disclosure
                        },
                        |act: &crate::ui_copy::GateChoiceAction| act.id.clone(),
                        move |act: ReadSignal<crate::ui_copy::GateChoiceAction>, _| -> AnyElement {
                            let a0 = act.get();
                            let g0 = gate.get();
                            let st_m = st_m_outer.clone();
                            let tid = format!("gate-{}-{}", g0.id, a0.id);
                            let hint = a0.scope_hint.unwrap_or("扩大当前门禁的自动授权范围");
                            let prefixes = a0.rule_prefixes.clone();
                            let prefix_tid = format!("gate-{}-{}-prefixes", g0.id, a0.id);
                            let mut info_col = view()
                                .flex_1()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    view()
                                        .flex_row()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(k::text_label(a0.label.clone(), 12.0, t::text())),
                                )
                                .child(k::text_label(hint, 10.8, t::text_muted()));
                            if !prefixes.is_empty() {
                                let preview_text = format!("将放行前缀：{}", prefixes.join(" · "));
                                info_col = info_col.child(
                                    view()
                                        .test_id(&prefix_tid)
                                        .self_start()
                                        .px(px(8.0))
                                        .py(px(2.5))
                                        .rounded(px(6.0))
                                        .bg(t::warn().opacity(0.14))
                                        .border(px(1.0))
                                        .border_color(t::warn().opacity(0.35))
                                        .child(
                                            text(preview_text)
                                                .text_size(px(11.0))
                                                .font_family("SF Mono, Menlo, monospace")
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(t::warn()),
                                        ),
                                );
                            }
                            view()
                                .w_full()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(10.0))
                                .px(px(10.0))
                                .py(px(8.0))
                                .rounded(px(8.0))
                                .bg(t::card())
                                .border(px(1.0))
                                .border_color(t::hairline())
                                .child(info_col)
                                .child(k::btn_small(a0.label, a0.kind, &tid, move || {
                                    let g = gate.get();
                                    let choice_id = act.get().id;
                                    if st_m.busy_gate().get() == g.id {
                                        return;
                                    }
                                    more_open.close();
                                    let note = st_m.gate_note_signal(&g.id).get();
                                    st_m.resolve_gate_with_note(
                                        &g.id,
                                        &choice_id,
                                        &g.action_digest,
                                        g.revision,
                                        &note,
                                    );
                                }))
                                .into_element()
                        },
                    ))
                    .into_element()
            },
        ))
}
