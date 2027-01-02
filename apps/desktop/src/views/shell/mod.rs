use crate::state::{DesktopIntent, Store};
use crate::theme as t;
use crate::ui_kit as k;
use crate::ui_kit::card;
use nsh_core::prelude::*;

mod chrome;
mod windows;

use chrome::{disconnected_banner, status_strip, toast_overlay};
use windows::{detached_windows, register_studio_shortcuts};

pub fn app_shell(st: Store) -> AnyElement {
    let st_k = st.clone();
    let st_b = st.clone();
    let st_n = st.clone();
    let st_esc = st.clone();
    let st_enter = st.clone();

    on_key_with(
        "mod+enter",
        nsh_core::element::KeyOptions {
            when: nsh_core::keymap::When::Always,
            ..Default::default()
        },
        move |_| {
            st_enter.dispatch(DesktopIntent::HandleShellModEnter);
        },
    );

    on_key("mod+k", move |_| {
        st_k.dispatch(DesktopIntent::ToggleOmni);
    });
    on_key("mod+b", move |_| {
        st_b.dispatch(DesktopIntent::ToggleSidebar);
    });
    on_key("mod+n", move |_| {
        st_n.open_composer();
    });
    {
        let st_settings = st.clone();
        on_key("mod+,", move |_| {
            st_settings.set_tab("settings");
        });
        let st_find = st.clone();
        on_key("mod+shift+f", move |_| {
            st_find.focus_sidebar_search();
        });
        let st_help_mod = st.clone();
        on_key("mod+/", move |_| {
            st_help_mod.toggle_shortcuts_modal();
        });
    }
    on_key_with(
        "escape",
        nsh_core::element::KeyOptions {
            when: nsh_core::keymap::When::Always,
            ..Default::default()
        },
        move |_| {
            st_esc.dispatch(DesktopIntent::HandleShellEscape);
        },
    );

    register_studio_shortcuts(st.clone(), "main", KeyScope::default());

    {
        let key_opts_ne = || nsh_core::element::KeyOptions {
            when: nsh_core::keymap::When::NotEditing,
            ..Default::default()
        };
        let st_help_q = st.clone();
        on_key_with("shift+/", key_opts_ne(), move |_| {
            if !st_help_q.shell_modal_state().has_blocking_modal() {
                st_help_q.open_shortcuts_modal();
            }
        });
        for key in ["1", "2", "3", "4", "5"] {
            let st_d = st.clone();
            on_key_with(key, key_opts_ne(), move |_| {
                if let Some(detail_tab) = crate::store_logic::resolve_detail_tab_shortcut(
                    key,
                    &st_d.effective_tab(),
                    !st_d.selected_id().get().is_empty(),
                    st_d.shell_modal_state(),
                ) {
                    st_d.set_detail_tab(detail_tab);
                }
            });
        }
    }

    let st_sb_cond = st.clone();
    let st_sb_body = st.clone();

    let main_col = view()
        .flex_1()
        .w_full()
        .h_full()
        .flex_col()
        .bg(t::bg())
        .child(
            view()
                .w_full()
                .flex_none()
                .child(super::titlebar::unified_titlebar(st.clone())),
        )
        .child(disconnected_banner(st.clone()))
        .child(
            view()
                .flex_1()
                .w_full()
                .flex_row()
                .overflow_hidden()
                .child(when(
                    move || {
                        st_sb_cond.sidebar_open().get()
                            && st_sb_cond.active_tab().get() != "workflow_studio"
                    },
                    move || {
                        let m = motion().entering(MotionPreset::FadeInLeft);
                        view()
                            .h_full()
                            .bind_motion(&m)
                            .child(super::task_nav::task_sidebar(st_sb_body.clone()))
                            .into_element()
                    },
                ))
                .child(
                    view()
                        .flex_1()
                        .h_full()
                        .flex_col()
                        .overflow_hidden()
                        .child(main_router(st.clone())),
                ),
        )
        .child(status_strip(st.clone()));

    let mut root = view()
        .relative()
        .flex_1()
        .w_full()
        .h_full()
        .overflow_hidden()
        .bg(t::bg())
        .child(main_col);

    for m in super::modals::all_modals(st.clone()) {
        root = root.child(m);
    }
    root = root.child(toast_overlay(st.clone()));
    root = root.child(detached_windows(st));
    root.into_element()
}

fn main_router(st: Store) -> AnyElement {
    let st_task_cond = st.clone();
    let st_task_body = st.clone();
    let st_board_cond = st.clone();
    let st_board_body = st.clone();
    let st_pool_c = st.clone();
    let st_pool = st.clone();
    let st_mr_c = st.clone();
    let st_mr = st.clone();
    let st_code_c = st.clone();
    let st_code = st.clone();
    let st_settings_c = st.clone();
    let st_settings = st.clone();
    let st_studio_c = st.clone();
    let st_studio_b = st.clone();

    view()
        .flex_1()
        .h_full()
        .w_full()
        .child(when(
            move || st_task_cond.effective_tab() == "task",
            move || super::task_workspace::task_workspace(st_task_body.clone()).into_element(),
        ))
        .child(when(
            move || st_board_cond.effective_tab() == "board",
            move || {
                view()
                    .flex_1()
                    .h_full()
                    .p(px(14.0))
                    .child(super::board::board_view(st_board_body.clone()))
                    .into_element()
            },
        ))
        .child(when(
            move || st_pool_c.effective_tab() == "pool",
            move || {
                view()
                    .flex_1()
                    .h_full()
                    .p(px(14.0))
                    .child(super::pool_mobile::pool_view(st_pool.clone()))
                    .into_element()
            },
        ))
        .child(when(
            move || st_mr_c.effective_tab() == "mr",
            move || {
                let st_cap_c = st_mr.clone();
                let st_ok = st_mr.clone();
                let st_unavail = st_mr.clone();
                view()
                    .flex_1()
                    .h_full()
                    .p(px(14.0))
                    .child(when(
                        move || {
                            st_cap_c.supports_feature(workstation_desktop_core::DesktopFeature::Mr)
                        },
                        move || super::mr_code::mr_view(st_ok.clone()).into_element(),
                    ))
                    .child(when(
                        {
                            let s = st_mr.clone();
                            move || {
                                !s.supports_feature(workstation_desktop_core::DesktopFeature::Mr)
                            }
                        },
                        move || {
                            capability_unavailable_card(
                                st_unavail.clone(),
                                workstation_desktop_core::DesktopFeature::Mr,
                            )
                            .into_element()
                        },
                    ))
                    .into_element()
            },
        ))
        .child(when(
            move || st_code_c.effective_tab() == "code",
            move || {
                let st_cap_c = st_code.clone();
                let st_ok = st_code.clone();
                let st_unavail = st_code.clone();
                view()
                    .flex_1()
                    .h_full()
                    .p(px(14.0))
                    .child(when(
                        move || {
                            st_cap_c
                                .supports_feature(workstation_desktop_core::DesktopFeature::Code)
                        },
                        move || super::mr_code::code_view(st_ok.clone()).into_element(),
                    ))
                    .child(when(
                        {
                            let s = st_code.clone();
                            move || {
                                !s.supports_feature(workstation_desktop_core::DesktopFeature::Code)
                            }
                        },
                        move || {
                            capability_unavailable_card(
                                st_unavail.clone(),
                                workstation_desktop_core::DesktopFeature::Code,
                            )
                            .into_element()
                        },
                    ))
                    .into_element()
            },
        ))
        .child(when(
            move || st_settings_c.effective_tab() == "settings",
            move || {
                view()
                    .flex_1()
                    .h_full()
                    .p(px(14.0))
                    .child(super::settings::settings_view(st_settings.clone()))
                    .into_element()
            },
        ))
        .child(when(
            move || st_studio_c.effective_tab() == "workflow_studio",
            move || {
                let st_cap_c = st_studio_b.clone();
                let st_ok = st_studio_b.clone();
                let st_unavail = st_studio_b.clone();
                view()
                    .flex_1()
                    .h_full()
                    .w_full()
                    .child(when(
                        move || {
                            st_cap_c.supports_feature(
                                workstation_desktop_core::DesktopFeature::WorkflowStudio,
                            )
                        },
                        move || super::workflow_studio::studio_root(st_ok.clone()).into_element(),
                    ))
                    .child(when(
                        {
                            let s = st_studio_b.clone();
                            move || {
                                !s.supports_feature(
                                    workstation_desktop_core::DesktopFeature::WorkflowStudio,
                                )
                            }
                        },
                        move || {
                            view()
                                .flex_1()
                                .h_full()
                                .p(px(14.0))
                                .child(capability_unavailable_card(
                                    st_unavail.clone(),
                                    workstation_desktop_core::DesktopFeature::WorkflowStudio,
                                ))
                                .into_element()
                        },
                    ))
                    .into_element()
            },
        ))
        .into_element()
}

pub(crate) fn capability_unavailable_card(
    st: Store,
    feature: workstation_desktop_core::DesktopFeature,
) -> View {
    let st_btn = st.clone();
    view()
        .flex_1()
        .w_full()
        .h_full()
        .items_center()
        .justify_center()
        .p(px(24.0))
        .child(
            card()
                .test_id("capability-unavailable-card")
                .max_w(px(520.0))
                .w_full()
                .p(px(24.0))
                .flex_col()
                .gap(px(12.0))
                .child(k::pill("当前服务未启用此能力", "warn"))
                .child(k::heading(format!("{} 暂不可用", feature.title_zh()), 16.0))
                .child(
                    text(feature.unavailable_description_zh())
                        .text_size(px(12.5))
                        .text_color(t::text_sec())
                        .line_height(px(19.0)),
                )
                .child(view().pt(px(4.0)).flex_row().gap(px(8.0)).child(k::btn(
                    "前往连接与设置",
                    k::BtnKind::Primary,
                    "btn-capability-open-settings",
                    move || {
                        st_btn.open_settings_section("connection");
                    },
                ))),
        )
}

pub(crate) fn driver_picker(
    st: Store,
    options_fn: impl Fn() -> Vec<workstation_desktop_core::DriverOption> + Clone + 'static,
    selected: ReadSignal<String>,
    on_select: impl Fn(String) + 'static,
    prefix: &str,
) -> View {
    let opts_for_pills = options_fn.clone();
    let opts_for_hint_cond = options_fn.clone();
    let opts_for_hint_txt = options_fn;
    let hint_tid = format!("{prefix}unavailable-hint");
    let btn_tid = format!("{prefix}open-settings");
    let st_btn = st.clone();

    view()
        .flex_col()
        .gap(px(6.0))
        .child(k::select_pills_dynamic_rich(
            move || {
                opts_for_pills()
                    .into_iter()
                    .map(|opt| {
                        if opt.available {
                            k::SelectPillOption::available(opt.value, opt.label)
                        } else {
                            k::SelectPillOption::unavailable(opt.value, opt.label)
                        }
                    })
                    .collect()
            },
            selected,
            on_select,
            prefix,
        ))
        .child(when(
            move || opts_for_hint_cond().iter().any(|o| !o.available),
            move || {
                let opts_t = opts_for_hint_txt.clone();
                let st_nav = st_btn.clone();
                let h_tid = hint_tid.clone();
                let b_tid = btn_tid.clone();
                view()
                    .test_id(&h_tid)
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        text(move || {
                            let reasons: Vec<String> = opts_t()
                                .into_iter()
                                .filter(|o| !o.available)
                                .map(|o| {
                                    o.unavailable_reason
                                        .unwrap_or_else(|| format!("{} 未就绪", o.label))
                                })
                                .collect();
                            k::sh(format!(
                                "部分驱动不可用：{}，请先检查服务端配置。",
                                reasons.join("；")
                            ))
                        })
                        .text_size(px(11.0))
                        .text_color(t::text_muted()),
                    )
                    .child(k::btn_small(
                        "前往连接与设置",
                        k::BtnKind::Ghost,
                        &b_tid,
                        move || {
                            st_nav.close_composer();
                            st_nav.open_settings_section("connection");
                        },
                    ))
                    .into_element()
            },
        ))
}
