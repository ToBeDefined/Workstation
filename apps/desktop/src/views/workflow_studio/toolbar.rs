use crate::ui_kit::{Metric, Paint};
mod primary;
use crate::state::Store;
use primary::primary_row;

use crate::ui_kit as k;
use nsh_core::AccessibilityState;
use nsh_core::prelude::*;

pub(super) fn studio_toolbar_in_window(st: Store, window_id: &str) -> View {
    let row_primary = primary_row(st.clone(), window_id);
    let sw = st.wf_studio.clone();

    let preflight_label = {
        let s = sw.clone();
        move || {
            let v = s.validation.get();
            if !v.ok {
                format!("预检 · {} 错误", v.errors.len())
            } else if !v.warnings.is_empty() {
                format!("预检 · {} 警告", v.warnings.len())
            } else {
                "预检通过".to_string()
            }
        }
    };

    let row_tools = view()
        .w_full()
        .h(Metric::HeightToolbar.points())
        .flex_none()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(k::Space::Md.to_points())
        .px(k::Space::Lg.to_points())
        .border_t(Metric::StrokeOutline.points())
        .border_color(Paint::Divider.color())
        .child(
            view()
                .flex_none()
                .flex_row()
                .items_center()
                .gap(k::Space::Xs.to_points())
                .child(
                    k::icon_button(
                        Some(k::icon_glyph("↶", Paint::Secondary.color(), 12.0).into_element()),
                        "撤销",
                        "撤销画布编辑",
                        k::BtnKind::Ghost,
                        "btn-studio-undo",
                        {
                            let c = st.clone();
                            move || {
                                if c.studio_can_undo() {
                                    c.studio_undo();
                                }
                            }
                        },
                    )
                    .disabled({
                        let c = st.clone();
                        let ep = sw.undo_epoch;
                        move || {
                            let _ = ep.get();
                            !c.studio_can_undo()
                        }
                    })
                    .opacity({
                        let c = st.clone();
                        let ep = sw.undo_epoch;
                        move || {
                            let _ = ep.get();
                            if c.studio_can_undo() {
                                1.0_f32
                            } else {
                                0.45_f32
                            }
                        }
                    })
                    .accessibility_state({
                        let c = st.clone();
                        let ep = sw.undo_epoch;
                        move || {
                            let _ = ep.get();
                            AccessibilityState {
                                disabled: !c.studio_can_undo(),
                                ..Default::default()
                            }
                        }
                    }),
                )
                .child(
                    k::icon_button(
                        Some(k::icon_glyph("↷", Paint::Secondary.color(), 12.0).into_element()),
                        "重做",
                        "重做画布编辑",
                        k::BtnKind::Ghost,
                        "btn-studio-redo",
                        {
                            let c = st.clone();
                            move || {
                                if c.studio_can_redo() {
                                    c.studio_redo();
                                }
                            }
                        },
                    )
                    .disabled({
                        let c = st.clone();
                        let ep = sw.undo_epoch;
                        move || {
                            let _ = ep.get();
                            !c.studio_can_redo()
                        }
                    })
                    .opacity({
                        let c = st.clone();
                        let ep = sw.undo_epoch;
                        move || {
                            let _ = ep.get();
                            if c.studio_can_redo() {
                                1.0_f32
                            } else {
                                0.45_f32
                            }
                        }
                    })
                    .accessibility_state({
                        let c = st.clone();
                        let ep = sw.undo_epoch;
                        move || {
                            let _ = ep.get();
                            AccessibilityState {
                                disabled: !c.studio_can_redo(),
                                ..Default::default()
                            }
                        }
                    }),
                )
                .child(k::btn_small(
                    "自动排版",
                    k::BtnKind::Secondary,
                    "btn-studio-auto-layout",
                    {
                        let c = st.clone();
                        move || c.studio_auto_layout_nodes()
                    },
                ))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(Metric::InsetThin.points())
                        .p(k::Space::Xxs.to_points())
                        .rounded(Metric::CornerInput.points())
                        .bg(Paint::Track.color())
                        .border(Metric::StrokeOutline.points())
                        .border_color(Paint::Divider.color())
                        .child(
                            k::icon_button(
                                Some(
                                    k::icon_glyph("-", Paint::Secondary.color(), 12.5)
                                        .into_element(),
                                ),
                                "",
                                "缩小画布",
                                k::BtnKind::Ghost,
                                "btn-studio-zoom-out",
                                {
                                    let c = st.clone();
                                    move || c.studio_zoom_step(0.9)
                                },
                            )
                            .px(Metric::InsetRowPlus.points())
                            .py(k::Space::Xs.to_points()),
                        )
                        .child(
                            k::interactive_row("btn-studio-zoom-reset", {
                                let c = st.clone();
                                move || c.studio_zoom_reset()
                            })
                            .accessibility_label({
                                let sig = sw.viewport;
                                move || {
                                    Some(k::sh(format!(
                                        "重置画布缩放，当前 {}%",
                                        (sig.get().zoom * 100.0).round() as i32
                                    )))
                                }
                            })
                            .px(k::Space::Sm.to_points())
                            .child(
                                text({
                                    let sig = sw.viewport;
                                    move || {
                                        k::sh(format!(
                                            "{}%",
                                            (sig.get().zoom * 100.0).round() as i32
                                        ))
                                    }
                                })
                                .text_size(Metric::TypeCaption.points())
                                .font_family("SF Mono, Menlo, monospace")
                                .text_color(Paint::Secondary.color()),
                            ),
                        )
                        .child(
                            k::icon_button(
                                Some(
                                    k::icon_glyph("+", Paint::Secondary.color(), 12.5)
                                        .into_element(),
                                ),
                                "",
                                "放大画布",
                                k::BtnKind::Ghost,
                                "btn-studio-zoom-in",
                                {
                                    let c = st.clone();
                                    move || c.studio_zoom_step(1.1)
                                },
                            )
                            .px(Metric::InsetRowPlus.points())
                            .py(k::Space::Xs.to_points()),
                        )
                        .child(k::btn_small(
                            "适应",
                            k::BtnKind::Ghost,
                            "btn-studio-fit",
                            {
                                let c = st.clone();
                                move || c.studio_fit_canvas()
                            },
                        )),
                ),
        )
        .child(
            view()
                .flex_none()
                .flex_row()
                .items_center()
                .gap(k::Space::Sm.to_points())
                .child(k::btn_small_dyn(
                    preflight_label,
                    k::BtnKind::Secondary,
                    "btn-studio-preflight-jump",
                    {
                        let c = st.clone();
                        move || c.studio_select_right_tab("check")
                    },
                ))
                .child(k::btn_small(
                    "历史",
                    k::BtnKind::Secondary,
                    "btn-studio-history-tab",
                    {
                        let c = st.clone();
                        move || c.studio_select_right_tab("history")
                    },
                ))
                .child(k::btn_small(
                    "独立窗口",
                    k::BtnKind::Ghost,
                    "btn-studio-detach-window",
                    {
                        let c = st.clone();
                        move || c.studio_toggle_window_open()
                    },
                )),
        );

    view()
        .w_full()
        .h(Metric::HeightToolbarStack.points())
        .flex_none()
        .flex_col()
        .bg(Paint::Sidebar.color())
        .border_b(Metric::StrokeOutline.points())
        .border_color(Paint::Divider.color())
        .child(row_primary)
        .child(row_tools)
}

pub(super) fn studio_banner(st: Store, window_id: &str) -> View {
    let banner_sig = st.wf_studio.banner;
    let st_close = st.clone();
    let st_rebase = st.clone();
    let win_rb = window_id.to_string();
    view()
        .w_full()
        .flex_none()
        .flex_row()
        .items_center()
        .gap(k::Space::Md.to_points())
        .px(Metric::InsetSection.points())
        .py(k::Space::Md.to_points())
        .bg(Paint::Warning.color().opacity(0.12))
        .border_b(Metric::StrokeOutline.points())
        .border_color(Paint::Warning.color().opacity(0.35))
        .child(
            view().flex_1().child(
                text(move || k::sh(banner_sig.get()))
                    .text_size(Metric::TypeSmall.points())
                    .text_color(Paint::Body.color())
                    .number_of_lines(3),
            ),
        )
        .child(when(
            {
                let k_sig = st.wf_studio.banner_kind;
                move || {
                    let k = k_sig.get();
                    k == "instance_conflict" || k == "instance_remote_ahead"
                }
            },
            move || {
                k::btn_small(
                    "三方合并线上新版本",
                    k::BtnKind::Secondary,
                    "btn-studio-rebase-server",
                    {
                        let a = st_rebase.clone();
                        let w = win_rb.clone();
                        move || a.studio_rebase_to_latest_server_in_window(&w)
                    },
                )
                .into_element()
            },
        ))
        .child(when(
            {
                let k_sig = st.wf_studio.banner_kind;
                move || k_sig.get() == "draft_conflict"
            },
            {
                let c = st.clone();
                move || {
                    k::btn_small(
                        "强制覆盖草稿",
                        k::BtnKind::Secondary,
                        "btn-studio-force-draft",
                        {
                            let a = c.clone();
                            move || a.studio_force_save_draft()
                        },
                    )
                    .into_element()
                }
            },
        ))
        .child(when(
            {
                let s = st.wf_studio.clone();
                move || s.banner_kind.get() == "template_head_conflict"
            },
            {
                move || {
                    view()
                        .flex_row()
                        .gap(k::Space::Sm.to_points())
                        .child(k::btn_small(
                            "同步版本号",
                            k::BtnKind::Secondary,
                            "btn-studio-sync-head",
                            {
                                let a = st.clone();
                                move || a.studio_refresh_head_version_only()
                            },
                        ))
                        .into_element()
                }
            },
        ))
        .child(k::btn_small(
            "知道了",
            k::BtnKind::Ghost,
            "btn-studio-banner-close",
            move || st_close.studio_dismiss_banner(),
        ))
}
