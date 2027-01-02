use super::capability_unavailable_card;
use super::chrome::toast_overlay;
use crate::state::{DesktopIntent, DiffTarget, Store};
use crate::theme as t;
use nsh_core::element::desktop::window as app_window;
use nsh_core::prelude::*;

pub(super) fn detached_windows(st: Store) -> AnyElement {
    let st_d_c = st.clone();
    let st_d_b = st.clone();
    let st_d_sync = st.clone();
    let st_d_ref = st.clone();

    let st_t_c = st.clone();
    let st_t_b = st.clone();
    let st_t_sync = st.clone();

    let st_b_c = st.clone();
    let st_b_b = st.clone();
    let st_b_sync = st.clone();

    let st_ws_c = st.clone();
    let st_ws_sync = st.clone();
    let st_ws_b = st.clone();

    view()
        .child(when(
            move || st_d_c.diff_window_open().get(),
            move || {
                app_window()
                    .id("nsh-detached-diff")
                    .title("Workstation · 独立 Diff 审阅")
                    .default_size(size(px(1240.0), px(840.0)))
                    .open(true)
                    .on_open_change({
                        let s = st_d_sync.clone();
                        move |e| s.dispatch(DesktopIntent::SetDiffWindowOpen(e.open))
                    })
                    .content({
                        let st_ref_cb = st_d_ref.clone();
                        let st_d_body_local = st_d_b.clone();
                        move || {
                            let st_cb = st_ref_cb.clone();
                            let st_arg = st_ref_cb.clone();
                            let st_s = st_d_body_local.clone();
                            view()
                                .flex_1()
                                .bg(t::bg())
                                .p(px(12.0))
                                .child(crate::views::diff_panel::diff_panel(
                                    st_s.diff_files(),
                                    st_s.diff_patch(),
                                    st_s.diff_summary(),
                                    st_s.diff_sel(),
                                    st_s.diff_all_files(),
                                    st_s.diff_layout(),
                                    st_s.diff_loading(),
                                    st_s.diff_error(),
                                    DiffTarget::Task,
                                    "工作区干净 · 暂无文件差异",
                                    "任务产生代码改动或修改文件后，可在此查看 Split / Unified Diff 并执行暂存与评审",
                                    move || st_cb.load_diff(),
                                    None,
                                    st_arg,
                                    "win-",
                                    true,
                                ))
                                .into_element()
                        }
                    })
                    .into_element()
            },
        ))
        .child(when(
            move || st_t_c.term_window_open().get(),
            move || {
                app_window()
                    .id("nsh-detached-term")
                    .title("Workstation · 交互式终端")
                    .default_size(size(px(1000.0), px(680.0)))
                    .open(true)
                    .on_open_change({
                        let s = st_t_sync.clone();
                        move |e| s.dispatch(DesktopIntent::SetTermWindowOpen(e.open))
                    })
                    .content({
                        let st_b = st_t_b.clone();
                        move || {
                            view()
                                .flex_1()
                                .bg(t::bg())
                                .p(px(10.0))
                                .child(crate::views::terminal_view::terminal_panel(
                                    st_b.clone(),
                                    None,
                                    true,
                                ))
                                .into_element()
                        }
                    })
                    .into_element()
            },
        ))
        .child(when(
            move || st_b_c.board_window_open().get(),
            move || {
                app_window()
                    .id("nsh-detached-board")
                    .title("Workstation · 任务看板")
                    .default_size(size(px(1080.0), px(780.0)))
                    .open(true)
                    .on_open_change({
                        let s = st_b_sync.clone();
                        move |e| s.dispatch(DesktopIntent::SetBoardWindowOpen(e.open))
                    })
                    .content({
                        let st_bb = st_b_b.clone();
                        move || {
                            view()
                                .flex_1()
                                .bg(t::bg())
                                .p(px(14.0))
                                .child(crate::views::board::board_view(st_bb.clone()))
                                .into_element()
                        }
                    })
                    .into_element()
            },
        ))
        .child(when(
            {
                let c = st_ws_c.clone();
                move || c.wf_studio.window_open.get()
            },
            {
                let c_sync = st_ws_sync.clone();
                let c_b = st_ws_b.clone();
                move || {
                    app_window()
                        .id("nsh-detached-studio")
                        .title("Workstation · 工作流编排工坊")
                        .default_size(size(px(1460.0), px(920.0)))
                        .open(true)
                        .on_open_change({
                            let s = c_sync.clone();
                            move |e| s.dispatch(DesktopIntent::SetStudioWindowOpen(e.open))
                        })
                        .content({
                            let sb = c_b.clone();
                            move || {
                                let win_id = "studio-detached";
                                let st_esc = sb.clone();
                                on_key_with(
                                    "escape",
                                    KeyOptions {
                                        scope: KeyScope::Window,
                                        when: nsh_core::keymap::When::Always,
                                        ..Default::default()
                                    },
                                    move |_| {
                                        st_esc.studio_escape_action_in_window("studio-detached");
                                    },
                                );
                                register_studio_shortcuts(
                                    sb.clone(),
                                    "studio-detached",
                                    KeyScope::Window,
                                );

                                let sb_cap_c = sb.clone();
                                let sb_cap_n = sb.clone();
                                let sb_ok = sb.clone();
                                let sb_unavail = sb.clone();
                                let mut root = view()
                                    .test_id("studio-detached-window-root")
                                    .relative()
                                    .flex_1()
                                    .w_full()
                                    .h_full()
                                    .bg(t::bg())
                                    .child(when(
                                        move || {
                                            sb_cap_c.supports_feature(
                                                workstation_desktop_core::DesktopFeature::WorkflowStudio,
                                            )
                                        },
                                        move || {
                                            crate::views::workflow_studio::studio_root_in_window(
                                                sb_ok.clone(),
                                                win_id,
                                            )
                                            .into_element()
                                        },
                                    ))
                                    .child(when(
                                        move || {
                                            !sb_cap_n.supports_feature(
                                                workstation_desktop_core::DesktopFeature::WorkflowStudio,
                                            )
                                        },
                                        move || {
                                            capability_unavailable_card(
                                                sb_unavail.clone(),
                                                workstation_desktop_core::DesktopFeature::WorkflowStudio,
                                            )
                                            .into_element()
                                        },
                                    ));
                                for m in crate::views::studio_modals::studio_modals_for_window(
                                    sb.clone(),
                                    win_id,
                                ) {
                                    root = root.child(m);
                                }
                                root = root.child(toast_overlay(sb.clone()));
                                root.into_element()
                            }
                        })
                        .into_element()
                }
            },
        ))
        .into_element()
}

fn can_handle_studio_shortcut(st: &Store, window_id: &str) -> bool {
    let active = if window_id == "main" {
        st.active_tab().get() == "workflow_studio"
    } else {
        st.wf_studio.window_open.get()
    };
    active && !st.studio_has_blocking_modal_in_window(window_id)
}

pub(super) fn register_studio_shortcuts(st: Store, window_id: &'static str, scope: KeyScope) {
    let key_opts_ne = move || KeyOptions {
        scope,
        when: nsh_core::keymap::When::NotEditing,
        ..Default::default()
    };

    let st_k = st.clone();
    on_key_with("mod+z", key_opts_ne(), move |_| {
        if can_handle_studio_shortcut(&st_k, window_id) {
            st_k.studio_undo();
        }
    });
    let st_k = st.clone();
    on_key_with("mod+shift+z", key_opts_ne(), move |_| {
        if can_handle_studio_shortcut(&st_k, window_id) {
            st_k.studio_redo();
        }
    });
    let st_k = st.clone();
    on_key_with("backspace", key_opts_ne(), move |_| {
        if can_handle_studio_shortcut(&st_k, window_id) {
            st_k.studio_shortcut_delete_in_window(window_id);
        }
    });
    let st_k = st.clone();
    on_key_with("delete", key_opts_ne(), move |_| {
        if can_handle_studio_shortcut(&st_k, window_id) {
            st_k.studio_shortcut_delete_in_window(window_id);
        }
    });

    const PAN_STEP: f64 = 64.0;
    const PAN_FINE: f64 = 16.0;
    const NUDGE_FINE: f64 = 2.0;

    // Directional arrows: nudge selected node by GRID_SNAP, or pan viewport when no node selected.
    for (key, dx, dy) in [
        ("left", -1.0_f64, 0.0_f64),
        ("right", 1.0_f64, 0.0_f64),
        ("up", 0.0_f64, -1.0_f64),
        ("down", 0.0_f64, 1.0_f64),
    ] {
        let st_k = st.clone();
        on_key_with(key, key_opts_ne(), move |_| {
            if !can_handle_studio_shortcut(&st_k, window_id) {
                return;
            }
            if !st_k.wf_studio.selected_node.get().is_empty() {
                let step = crate::studio_model::GRID_SNAP;
                st_k.studio_nudge_selected_node(dx * step, dy * step, true);
            } else {
                st_k.studio_pan_by(-dx * PAN_STEP, -dy * PAN_STEP);
            }
        });
    }

    // Shift + arrows: fine nudge (unsnapped) when node selected, or fine pan otherwise.
    for (key, dx, dy) in [
        ("shift+left", -1.0_f64, 0.0_f64),
        ("shift+right", 1.0_f64, 0.0_f64),
        ("shift+up", 0.0_f64, -1.0_f64),
        ("shift+down", 0.0_f64, 1.0_f64),
    ] {
        let st_k = st.clone();
        on_key_with(key, key_opts_ne(), move |_| {
            if !can_handle_studio_shortcut(&st_k, window_id) {
                return;
            }
            if !st_k.wf_studio.selected_node.get().is_empty() {
                st_k.studio_nudge_selected_node(dx * NUDGE_FINE, dy * NUDGE_FINE, false);
            } else {
                st_k.studio_pan_by(-dx * PAN_FINE, -dy * PAN_FINE);
            }
        });
    }

    // Alt + arrows: always pan the viewport even while a node is selected.
    for (key, dx, dy) in [
        ("alt+left", -1.0_f64, 0.0_f64),
        ("alt+right", 1.0_f64, 0.0_f64),
        ("alt+up", 0.0_f64, -1.0_f64),
        ("alt+down", 0.0_f64, 1.0_f64),
    ] {
        let st_k = st.clone();
        on_key_with(key, key_opts_ne(), move |_| {
            if can_handle_studio_shortcut(&st_k, window_id) {
                st_k.studio_pan_by(-dx * PAN_STEP, -dy * PAN_STEP);
            }
        });
    }

    // Node cycling: '[' (previous) and ']' (next).
    let st_k = st.clone();
    on_key_with("[", key_opts_ne(), move |_| {
        if can_handle_studio_shortcut(&st_k, window_id) {
            st_k.studio_cycle_node(-1);
        }
    });
    let st_k = st.clone();
    on_key_with("]", key_opts_ne(), move |_| {
        if can_handle_studio_shortcut(&st_k, window_id) {
            st_k.studio_cycle_node(1);
        }
    });

    // Edge cycling: 'shift+[' (previous) and 'shift+]' (next).
    let st_k = st.clone();
    on_key_with("shift+[", key_opts_ne(), move |_| {
        if can_handle_studio_shortcut(&st_k, window_id) {
            st_k.studio_cycle_edge(-1);
        }
    });
    let st_k = st.clone();
    on_key_with("shift+]", key_opts_ne(), move |_| {
        if can_handle_studio_shortcut(&st_k, window_id) {
            st_k.studio_cycle_edge(1);
        }
    });

    // Zoom & fit shortcuts.
    for key in ["=", "mod+="] {
        let st_k = st.clone();
        on_key_with(key, key_opts_ne(), move |_| {
            if can_handle_studio_shortcut(&st_k, window_id) {
                st_k.studio_zoom_step(1.1);
            }
        });
    }
    for key in ["-", "mod+-"] {
        let st_k = st.clone();
        on_key_with(key, key_opts_ne(), move |_| {
            if can_handle_studio_shortcut(&st_k, window_id) {
                st_k.studio_zoom_step(0.9);
            }
        });
    }
    for key in ["0", "mod+0"] {
        let st_k = st.clone();
        on_key_with(key, key_opts_ne(), move |_| {
            if can_handle_studio_shortcut(&st_k, window_id) {
                st_k.studio_zoom_reset();
            }
        });
    }
    let st_k = st.clone();
    on_key_with("f", key_opts_ne(), move |_| {
        if can_handle_studio_shortcut(&st_k, window_id) {
            st_k.studio_fit_canvas();
        }
    });
}
