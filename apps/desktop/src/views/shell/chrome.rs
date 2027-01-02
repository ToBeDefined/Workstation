use crate::state::Store;
use crate::theme as t;
use crate::ui_kit as k;
use crate::ui_kit::card;
use nsh_core::prelude::*;

pub(super) fn disconnected_banner(st: Store) -> AnyElement {
    let st_cond = st.clone();
    let st_body = st.clone();
    k::live_alert()
        .w_full()
        .flex_none()
        .test_id("banner-disconnected-live")
        .child(when(
            move || {
                st_cond.effective_connection_state()
                    == workstation_desktop_core::ConnectionState::Disconnected
            },
            move || {
                let st_title = st_body.clone();
                let st_ep = st_body.clone();
                let st_err_cond = st_body.clone();
                let st_err_txt = st_body.clone();
                let st_local_btn_cond = st_body.clone();
                let st_remote_btn_cond = st_body.clone();
                let st_cmd_cond = st_body.clone();
                let st_cmd_txt = st_body.clone();
                let st_copy = st_body.clone();
                let st_retry = st_body.clone();
                let st_switch_local = st_body.clone();
                let st_settings = st_body.clone();

                view()
                    .w_full()
                    .flex_none()
                    .px(px(14.0))
                    .py(px(9.0))
                    .bg(t::bad().opacity(0.11))
                    .border_b(px(1.0))
                    .border_color(t::bad().opacity(0.35))
                    .test_id("banner-disconnected")
                    .child(
                        view()
                            .w_full()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                view()
                                    .w_full()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(12.0))
                                    .child(
                                        view()
                                            .flex_1()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                view()
                                                    .size(px(8.0))
                                                    .rounded_full()
                                                    .bg(t::bad())
                                                    .flex_none(),
                                            )
                                            .child(
                                                text(move || {
                                                    if st_title.conn_mode().get() == "wss" {
                                                        k::sh(crate::ui_copy::STATUS_REMOTE_DISCONNECTED)
                                                    } else {
                                                        k::sh(crate::ui_copy::STATUS_LOCAL_DISCONNECTED)
                                                    }
                                                })
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(t::bad())
                                                .flex_none(),
                                            )
                                            .child(
                                                text(move || {
                                                    let mode_lbl = if st_ep.conn_mode().get() == "wss" {
                                                        "远程"
                                                    } else {
                                                        "本地"
                                                    };
                                                    k::sh(format!(
                                                        "{mode_lbl} · {}",
                                                        st_ep.conn_endpoint().get()
                                                    ))
                                                })
                                                .text_size(px(11.5))
                                                .font_family("SF Mono, Menlo, monospace")
                                                .text_color(t::text_sec())
                                                .number_of_lines(1),
                                            ),
                                    )
                                    .child(
                                        view()
                                            .flex_none()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(when(
                                                move || st_local_btn_cond.conn_mode().get() != "wss",
                                                move || {
                                                    let sc = st_copy.clone();
                                                    k::btn_small(
                                                        "复制启动命令",
                                                        k::BtnKind::Secondary,
                                                        "btn-banner-copy-cmd",
                                                        move || {
                                                            let sock = sc.local_socket_path();
                                                            let cmd = format!(
                                                                "workstation-server serve --socket {sock}"
                                                            );
                                                            spawn(async move {
                                                                let _ = set_clipboard_text(cmd).await;
                                                            });
                                                            sc.set_notice(
                                                                "已复制本地服务启动命令到剪贴板",
                                                                "ok",
                                                            );
                                                        },
                                                    )
                                                    .into_element()
                                                },
                                            ))
                                            .child(when(
                                                move || st_remote_btn_cond.conn_mode().get() == "wss",
                                                move || {
                                                    let sl = st_switch_local.clone();
                                                    k::btn_small(
                                                        "切换到本地服务",
                                                        k::BtnKind::Secondary,
                                                        "btn-banner-switch-local",
                                                        move || {
                                                            let sock = sl.local_socket_path();
                                                            sl.connect_local(&sock);
                                                        },
                                                    )
                                                    .into_element()
                                                },
                                            ))
                                            .child(k::btn_small(
                                                "重试连接",
                                                k::BtnKind::Primary,
                                                "btn-banner-retry",
                                                move || {
                                                    st_retry.retry_connection();
                                                },
                                            ))
                                            .child(k::btn_small(
                                                "打开设置",
                                                k::BtnKind::Ghost,
                                                "btn-banner-open-settings",
                                                move || {
                                                    st_settings.open_settings_section("connection");
                                                },
                                            )),
                                    ),
                            )
                            .child(
                                view()
                                    .w_full()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(12.0))
                                    .child(view().flex_1().child(when(
                                        move || !st_err_cond.last_conn_error().get().is_empty(),
                                        move || {
                                            let st_et = st_err_txt.clone();
                                            text(move || {
                                                k::sh(format!(
                                                    "错误详情：{}",
                                                    st_et.last_conn_error().get()
                                                ))
                                            })
                                            .text_size(px(11.2))
                                            .text_color(t::bad())
                                            .test_id("banner-conn-error")
                                            .into_element()
                                        },
                                    )))
                                    .child(when(
                                        move || st_cmd_cond.conn_mode().get() != "wss",
                                        move || {
                                            let st_c = st_cmd_txt.clone();
                                            text(move || {
                                                let sock = st_c.local_socket_path();
                                                k::sh(format!(
                                                    "启动命令：workstation-server serve --socket {sock}"
                                                ))
                                            })
                                            .text_size(px(10.8))
                                            .font_family("SF Mono, Menlo, monospace")
                                            .text_color(t::text_muted())
                                            .flex_none()
                                            .into_element()
                                        },
                                    )),
                            ),
                    )
                    .into_element()
            },
        ))
        .into_element()
}

pub(super) fn status_strip(st: Store) -> View {
    let st_txt = st.clone();
    let st_col_dot = st.clone();
    let st_col_txt = st.clone();
    let st_diag_cond = st.clone();
    let st_diag_body = st.clone();
    view()
        .w_full()
        .h(px(26.0))
        .flex_row()
        .items_center()
        .justify_between()
        .px(px(14.0))
        .bg(t::bg_side())
        .border_t(px(1.0))
        .border_color(t::hairline())
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(14.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(view().size(px(6.0)).rounded_full().bg(move || {
                            match st_col_dot.effective_connection_state() {
                                workstation_desktop_core::ConnectionState::Connected => t::ok(),
                                workstation_desktop_core::ConnectionState::Connecting => t::warn(),
                                workstation_desktop_core::ConnectionState::Disconnected => t::bad(),
                            }
                        }))
                        .child(
                            text(move || {
                                let is_remote = st_txt.conn_mode().get() == "wss";
                                match st_txt.effective_connection_state() {
                                    workstation_desktop_core::ConnectionState::Connected => {
                                        if is_remote {
                                            k::sh(crate::ui_copy::STATUS_REMOTE_CONNECTED)
                                        } else {
                                            k::sh(crate::ui_copy::STATUS_LOCAL_CONNECTED)
                                        }
                                    }
                                    workstation_desktop_core::ConnectionState::Connecting => {
                                        if is_remote {
                                            k::sh(crate::ui_copy::STATUS_REMOTE_CONNECTING)
                                        } else {
                                            k::sh(crate::ui_copy::STATUS_LOCAL_CONNECTING)
                                        }
                                    }
                                    workstation_desktop_core::ConnectionState::Disconnected => {
                                        if is_remote {
                                            k::sh(crate::ui_copy::STATUS_REMOTE_DISCONNECTED)
                                        } else {
                                            k::sh(crate::ui_copy::STATUS_LOCAL_DISCONNECTED)
                                        }
                                    }
                                }
                            })
                            .test_id("status-connection-label")
                            .text_size(px(10.8))
                            .text_color(move || {
                                match st_col_txt.effective_connection_state() {
                                    workstation_desktop_core::ConnectionState::Connected => {
                                        t::text_sec()
                                    }
                                    workstation_desktop_core::ConnectionState::Connecting => {
                                        t::warn()
                                    }
                                    workstation_desktop_core::ConnectionState::Disconnected => {
                                        t::bad()
                                    }
                                }
                            }),
                        ),
                )
                .child(k::text_label(
                    crate::ui_copy::STATUS_SHORTCUTS,
                    10.5,
                    t::text_muted(),
                )),
        )
        .child(when(
            move || st_diag_cond.dev_diagnostics().get(),
            move || {
                let s = st_diag_body.clone();
                text(move || {
                    k::sh(format!(
                        "{} · {}",
                        s.conn_mode().get().to_uppercase(),
                        s.conn_endpoint().get()
                    ))
                })
                .text_size(px(10.2))
                .font_family("SF Mono, Menlo, monospace")
                .text_color(t::text_muted())
                .test_id("status-dev-endpoint")
                .into_element()
            },
        ))
}

pub(super) fn toast_overlay(st: Store) -> AnyElement {
    let st_cond = st.clone();
    let st_txt = st.clone();
    let st_close = st.clone();
    let st_col = st.clone();
    let st_tone = st.clone();
    let st_top = st.clone();
    k::live_region_for_tone(move || k::is_assertive_tone(&st_tone.notice_tone().get()))
        .absolute()
        .top(move || {
            if st_top.effective_connection_state()
                == workstation_desktop_core::ConnectionState::Disconnected
            {
                px(148.0)
            } else if matches!(st_top.effective_tab().as_str(), "workflow_studio" | "task") {
                px(164.0)
            } else {
                px(54.0)
            }
        })
        .right(px(20.0))
        .z_index(3000)
        .max_w(px(560.0))
        .test_id("toast-live-region")
        .child(when(
            move || st_cond.toast_visible().get(),
            move || {
                let st_t = st_txt.clone();
                let st_c = st_close.clone();
                let st_d = st_col.clone();
                let st_badge_bg = st_col.clone();
                let st_badge_bd = st_col.clone();
                let st_badge_txt = st_col.clone();
                let st_badge_col = st_col.clone();
                let m = motion().entering(MotionPreset::SlideInDown);
                view()
                    .max_w(px(560.0))
                    .test_id("toast-overlay")
                    .bind_motion(&m)
                    .child(
                        card()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .px(px(14.0))
                            .py(px(9.0))
                            .bg(t::modal_bg())
                            .border_color(move || {
                                t::tone_color(&st_d.notice_tone().get()).opacity(0.45)
                            })
                            .shadow_lg()
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .px(px(7.0))
                                    .py(px(2.0))
                                    .rounded_full()
                                    .bg(move || t::tone_bg(&st_badge_bg.notice_tone().get()))
                                    .border(px(1.0))
                                    .border_color(move || {
                                        t::tone_color(&st_badge_bd.notice_tone().get())
                                            .opacity(0.28)
                                    })
                                    .flex_none()
                                    .child(
                                        text(move || {
                                            k::sh(k::notice_tone_prefix(
                                                &st_badge_txt.notice_tone().get(),
                                            ))
                                        })
                                        .text_size(px(10.8))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || {
                                            t::tone_color(&st_badge_col.notice_tone().get())
                                        })
                                        .number_of_lines(1),
                                    ),
                            )
                            .child(
                                text(move || k::sh(st_t.notice().get()))
                                    .text_size(px(12.0))
                                    .text_color(t::text())
                                    .max_w(px(400.0)),
                            )
                            .child(k::icon_button(
                                Some(k::icon_glyph("×", t::text_sec(), 12.5).into_element()),
                                "关闭",
                                "关闭提示",
                                k::BtnKind::Ghost,
                                "btn-dismiss-toast",
                                move || {
                                    st_c.dismiss_toast();
                                },
                            )),
                    )
                    .into_element()
            },
        ))
        .into_element()
}
