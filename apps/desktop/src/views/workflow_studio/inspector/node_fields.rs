use super::card_section;
use crate::state::Store;
use crate::theme as t;
use crate::ui_copy;
use crate::ui_kit as k;
use nsh_core::prelude::*;

pub(super) fn agent_fields(st: Store) -> View {
    let s = st.wf_studio.clone();
    card_section()
        .child(
            view()
                .flex_col()
                .gap(px(5.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(k::field_label(ui_copy::STUDIO_FIELD_NODE_GOAL))
                        .child(k::btn_small(
                            "插入 {{goal}}",
                            k::BtnKind::Ghost,
                            "studio-insert-goal-var",
                            {
                                let c = st.clone();
                                move || c.studio_insert_goal_placeholder()
                            },
                        )),
                )
                .child(k::text_field_on_change(
                    ui_copy::STUDIO_FIELD_NODE_GOAL,
                    s.sel_goal,
                    "描述本节点要交付什么、边界与验收标准",
                    "studio-ins-goal",
                    true,
                    96.0,
                    {
                        let c = st.clone();
                        move |v| c.studio_set_sel_goal(v)
                    },
                )),
        )
        .child(k::labeled_text_field_on_change(
            ui_copy::STUDIO_FIELD_NODE_NOTES,
            s.sel_notes,
            "补充约束、重点文件或验收要点",
            "studio-ins-notes",
            true,
            52.0,
            {
                let c = st.clone();
                move |v| c.studio_set_sel_notes(v)
            },
        ))
        .child(k::labeled_text_field_on_change(
            ui_copy::STUDIO_FIELD_VERIFY_COMMANDS,
            s.sel_verify,
            "cargo test\n./verify.sh",
            "studio-ins-verify",
            true,
            60.0,
            {
                let c = st.clone();
                move |v| c.studio_set_sel_verify(v)
            },
        ))
        .child(
            view()
                .flex_col()
                .gap(px(5.0))
                .child(k::field_label(ui_copy::STUDIO_FIELD_DRIVER))
                .child(crate::views::shell::driver_picker(
                    st.clone(),
                    {
                        let c = st.clone();
                        move || c.studio_driver_options(true)
                    },
                    s.sel_driver_kind.read_only(),
                    {
                        let c = st.clone();
                        move |v| c.studio_set_sel_driver(&v)
                    },
                    "studio-drv-",
                ))
                .child(k::text_field_on_change(
                    ui_copy::STUDIO_FIELD_DRIVER_CUSTOM,
                    s.sel_driver_kind,
                    ui_copy::STUDIO_FIELD_DRIVER_PLACEHOLDER,
                    "studio-ins-driver",
                    false,
                    31.0,
                    {
                        let c = st.clone();
                        move |v| c.studio_set_sel_driver(v)
                    },
                )),
        )
        .child(
            view()
                .flex_col()
                .gap(px(5.0))
                .child(k::field_label(ui_copy::STUDIO_FIELD_AUTONOMY))
                .child(k::select_pills(
                    &[
                        ("", "继承"),
                        ("A1", "A1 受控"),
                        ("A2", "A2 标准"),
                        ("A3", "A3 自主"),
                    ],
                    s.sel_autonomy.read_only(),
                    {
                        let c = st.clone();
                        move |v| c.studio_set_sel_autonomy(&v)
                    },
                    "studio-auto-",
                )),
        )
}

pub(super) fn command_fields(st: Store) -> View {
    let s = st.wf_studio.clone();
    card_section()
        .child(k::labeled_text_field_on_change(
            ui_copy::STUDIO_FIELD_COMMAND,
            s.sel_command,
            "例如 cargo test --workspace 或 ./verify.sh",
            "studio-ins-command",
            true,
            72.0,
            {
                let c = st.clone();
                move |v| c.studio_set_sel_command(v)
            },
        ))
        .child(k::labeled_text_field_on_change(
            ui_copy::STUDIO_FIELD_FALLBACK_VERIFY,
            s.sel_verify,
            ui_copy::STUDIO_FIELD_FALLBACK_VERIFY_PLACEHOLDER,
            "studio-ins-verify",
            true,
            56.0,
            {
                let c = st.clone();
                move |v| c.studio_set_sel_verify(v)
            },
        ))
        .child(k::text_label(
            ui_copy::STUDIO_FIELD_COMMAND_ORDER_HINT,
            10.3,
            t::text_muted(),
        ))
}

pub(super) fn mobile_fields(st: Store) -> View {
    let s = st.wf_studio.clone();
    card_section()
        .child(
            view().flex_col().gap(px(5.0))
                .child(k::field_label(ui_copy::STUDIO_FIELD_MOBILE_PLATFORM))
                .child(k::select_pills(
                    &[("ios", "iOS"), ("android", "Android")],
                    s.sel_mobile_platform.read_only(),
                    {
                        let c = st.clone(); move |v| c.studio_set_sel_mobile_platform(&v)
                    },
                    "studio-mplat-",
                )),
        )
        .child(when(
            {
                let sig = s.sel_mobile_platform; move || sig.get() == "ios"
            },
            {
                let cb = st.clone();
                let sig = s.sel_mobile_scheme;
                move || k::labeled_text_field_on_change(
                    "Xcode Scheme",
                    sig,
                    ui_copy::WORKFLOW_SCHEME_PLACEHOLDER,
                    "studio-ins-mscheme",
                    false,
                    32.0,
                    {
                        let c = cb.clone();
                        move |v| c.studio_set_sel_mobile_scheme(v)
                    },
                ).into_element()
            },
        ))
        .child(
            view().flex_col().gap(px(5.0))
                .child(text({
                    let sig = s.sel_mobile_platform;
                    move || {
                        if sig.get() == "android" {
                            k::sh(ui_copy::STUDIO_FIELD_MOBILE_ID_ANDROID)
                        } else {
                            k::sh(ui_copy::STUDIO_FIELD_MOBILE_ID_IOS)
                        }
                    }
                }).text_size(px(11.0)).font_weight(FontWeight::MEDIUM).text_color(t::text_sec()))
                .child(k::text_field_on_change(
                    {
                        let sig = s.sel_mobile_platform;
                        move || {
                            if sig.get() == "android" {
                                k::sh(ui_copy::STUDIO_FIELD_MOBILE_ID_ANDROID)
                            } else {
                                k::sh(ui_copy::STUDIO_FIELD_MOBILE_ID_IOS)
                            }
                        }
                    },
                    s.sel_mobile_id,
                    ui_copy::STUDIO_FIELD_MOBILE_ID_PLACEHOLDER,
                    "studio-ins-mid",
                    false,
                    32.0,
                    {
                        let c = st.clone();
                        move |v| c.studio_set_sel_mobile_id(v)
                    },
                )),
        )
        .child(k::labeled_text_field_on_change(
            ui_copy::STUDIO_FIELD_MOBILE_BUILD,
            s.sel_mobile_build,
            "例如 xcodebuild -scheme ... / ./gradlew assembleDebug",
            "studio-ins-mbuild",
            true,
            50.0,
            {
                let c = st.clone();
                move |v| c.studio_set_sel_mobile_build(v)
            },
        ))
        .child(k::labeled_text_field_on_change(
            ui_copy::STUDIO_FIELD_MOBILE_STEPS,
            s.sel_mobile_steps,
            "tap_text: 登录\nassert_text: 登录成功\nscreenshot: done",
            "studio-ins-msteps",
            true,
            108.0,
            {
                let c = st.clone();
                move |v| c.studio_set_sel_mobile_steps(v)
            },
        ))
        .child(k::text_label("支持语法：tap_text: / type_text: / assert_text: / assert_not_text: / screenshot: / wait: ms，或直接写一行 JSON（如 {\"action\":\"swipe\",...}）。", 10.2, t::text_muted()))
}

pub(super) fn gate_fields(st: Store) -> View {
    let s = st.wf_studio.clone();
    card_section()
        .child(k::labeled_text_field_on_change(
            ui_copy::STUDIO_FIELD_GATE_GOAL,
            s.sel_goal,
            "请确认……后放行",
            "studio-ins-goal",
            true,
            88.0,
            {
                let c = st.clone();
                move |v| c.studio_set_sel_goal(v)
            },
        ))
        .child(k::text_label(
            ui_copy::STUDIO_FIELD_GATE_HINT,
            10.8,
            t::text_sec(),
        ))
}

pub(super) fn policy_fields(st: Store) -> View {
    let s = st.wf_studio.clone();
    card_section()
        .child(
            view()
                .flex_col()
                .gap(px(5.0))
                .child(k::field_label(ui_copy::STUDIO_FIELD_AUTO_RETRY))
                .child(k::select_pills(
                    &[("0", "0 次"), ("1", "1 次"), ("2", "2 次"), ("3", "3 次")],
                    s.sel_auto_retry.read_only(),
                    {
                        let c = st.clone();
                        move |v| c.studio_set_sel_auto_retry(&v)
                    },
                    "studio-ar-",
                )),
        )
        .child(
            view()
                .flex_col()
                .gap(px(5.0))
                .child(k::field_label(ui_copy::STUDIO_FIELD_ON_FAILURE))
                .child(k::select_pills(
                    &[("gate", "人工门禁"), ("skip", "跳过"), ("fail", "终止")],
                    s.sel_on_failure.read_only(),
                    {
                        let c = st.clone();
                        move |v| c.studio_set_sel_on_failure(&v)
                    },
                    "studio-of-",
                ))
                .child(k::text_label(
                    ui_copy::STUDIO_FIELD_ON_FAILURE_HINT,
                    10.2,
                    t::text_muted(),
                )),
        )
        .child(
            view()
                .flex_row()
                .gap(px(6.0))
                .child(k::toggle_btn(
                    ui_copy::STUDIO_TOGGLE_OPTIONAL,
                    {
                        let sig = s.sel_optional;
                        move || sig.get()
                    },
                    "studio-opt-toggle",
                    {
                        let c = st.clone();
                        move || {
                            let n = !c.wf_studio.sel_optional.get();
                            c.studio_set_sel_optional(n);
                        }
                    },
                ))
                .child(k::toggle_btn(
                    "锁定锚点",
                    {
                        let sig = s.sel_locked;
                        move || sig.get()
                    },
                    "studio-locked-toggle",
                    {
                        let c = st.clone();
                        move || {
                            let n = !c.wf_studio.sel_locked.get();
                            c.studio_set_sel_locked(n);
                        }
                    },
                )),
        )
}

pub(super) fn deps_fields(st: Store) -> View {
    let s = st.wf_studio.clone();
    let chips_each = each(
        {
            let s = s.clone();
            move || {
                let cur = s.selected_node.get();
                s.nodes
                    .get()
                    .into_iter()
                    .filter(|n| n.id != cur)
                    .map(|n| (n.id.clone(), n.title.clone()))
                    .collect::<Vec<(String, String)>>()
            }
        },
        |pair: &(String, String)| pair.0.clone(),
        {
            let st_items = st.clone();
            move |item: ReadSignal<(String, String)>, _| -> AnyElement {
                let dep_id = item.get().0.clone();
                let dep_lbl = item.get().1.clone();
                let dep_sel = dep_id.clone();
                let s = st_items.wf_studio.clone();
                k::toggle_chip(
                    format!("{} ({})", dep_lbl, dep_id),
                    move || {
                        let cur = s.selected_node.get();
                        s.nodes
                            .get()
                            .iter()
                            .any(|n| n.id == cur && n.depends_on.contains(&dep_sel))
                    },
                    &format!("studio-dep-chip-{}", dep_id),
                    {
                        let stc = st_items.clone();
                        move || stc.studio_toggle_selected_dep(&item.get().0)
                    },
                )
                .into_element()
            }
        },
    );

    card_section()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(k::field_label("前置依赖（点击连线/切换，自动防环）"))
                .child(
                    view()
                        .flex_row()
                        .gap(px(4.0))
                        .child(k::btn_small(
                            "接末端",
                            k::BtnKind::Ghost,
                            "studio-deps-tail",
                            {
                                let c = st.clone();
                                move || c.studio_deps_preset("tail")
                            },
                        ))
                        .child(k::btn_small(
                            "起点",
                            k::BtnKind::Ghost,
                            "studio-deps-root",
                            {
                                let c = st.clone();
                                move || c.studio_deps_preset("root")
                            },
                        )),
                ),
        )
        .child(view().flex_row().flex_wrap().gap(px(5.0)).child(chips_each))
}
