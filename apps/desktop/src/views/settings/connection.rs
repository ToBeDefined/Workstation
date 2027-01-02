use crate::state::{DesktopIntent, Store};
use crate::theme as t;
use crate::ui_kit as k;
use crate::ui_kit::card;
use nsh_core::prelude::*;

pub(super) fn model_defaults_card(st: Store) -> View {
    let st_drv = st.clone();
    let st_presets = st.clone();
    let st_model_set = st.clone();
    let st_reason_set = st.clone();
    let st_save = st.clone();
    let st_status = st.clone();

    card()
        .p(px(16.0))
        .flex_col()
        .gap(px(11.0))
        .test_id("card-model-defaults")
        .child(k::heading("默认模型与推理强度", 14.0))
        .child(k::text_label(
            "按驱动配置新建任务时的默认模型与推理强度（仅保存非敏感偏好，留空则沿用驱动原生模型角色配置）。",
            11.5,
            t::text_muted(),
        ))
        .child(
            view()
                .flex_col()
                .gap(px(5.0))
                .child(k::text_label("目标驱动", 11.5, t::text_sec()))
                .child(k::select_pills(
                    &[
                        ("omp-rpc", "OMP RPC"),
                        ("codex-acp", "Codex ACP"),
                        ("claude-code-acp", "Claude Code ACP"),
                        ("acp-v1", "ACP v1"),
                    ],
                    st.settings_model_driver(),
                    move |v| st_drv.select_settings_model_driver(v),
                    "settings-model-driver-",
                )),
        )
        .child(
            view()
                .flex_col()
                .gap(px(5.0))
                .child(k::text_label("模型预设", 11.5, t::text_sec()))
                .child(k::select_pills_dynamic(
                    move || {
                        let drv = st_presets.settings_model_driver().get();
                        workstation_desktop_core::model_presets_for_driver(&drv)
                    },
                    st.settings.settings_default_model.read_only(),
                    move |v| st_model_set.set_settings_default_model(v),
                    "settings-default-model-",
                )),
        )
        .child(k::labeled_text_field(
            "默认模型 ID（留空使用驱动默认）",
            st.settings.settings_default_model,
            "例如 anthropic/claude-sonnet-4-5 或 gpt-5.3-codex",
            "input-settings-default-model",
            false,
            34.0,
        ))
        .child(
            view()
                .flex_col()
                .gap(px(5.0))
                .child(k::text_label("默认推理强度", 11.5, t::text_sec()))
                .child(k::select_pills(
                    &[
                        ("", "默认"),
                        ("low", "Low"),
                        ("medium", "Medium"),
                        ("high", "High"),
                    ],
                    st.settings_default_reasoning(),
                    move |v| st_reason_set.set_settings_default_reasoning(v),
                    "settings-default-reasoning-",
                )),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(k::btn(
                    "保存默认配置",
                    k::BtnKind::Primary,
                    "btn-save-model-defaults",
                    move || st_save.save_model_defaults(),
                ))
                .child(k::text_label_dyn(
                    move || k::sh(st_status.settings_model_status().get()),
                    11.3,
                    t::text_sec(),
                )),
        )
}

pub(super) fn connection_card(st: Store) -> View {
    let st_local = st.clone();
    let st_remote = st.clone();
    let st_remote2 = st.clone();
    let st_cb = st.clone();
    let st_cur = st.clone();
    let st_sc = st.clone();
    let st_insec_bg = st.clone();
    let st_insec_lbl = st.clone();
    let st_insec_set = st.clone();
    let st_insec_warn = st.clone();
    let st_err_cond = st.clone();
    let st_err_body = st.clone();
    let st_doc = st.clone();

    card()
        .p(px(16.0))
        .flex_col()
        .gap(px(11.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(k::heading("服务连接与权限", 14.0))
                .child({
                    let st_cb_lbl = st_cb.clone();
                    k::status_badge_dynamic(
                        move || match st_cb.effective_connection_state() {
                            workstation_desktop_core::ConnectionState::Connected => "ok",
                            workstation_desktop_core::ConnectionState::Connecting => "warn",
                            workstation_desktop_core::ConnectionState::Disconnected => "bad",
                        },
                        move || match st_cb_lbl.effective_connection_state() {
                            workstation_desktop_core::ConnectionState::Connected => {
                                "已连接".to_string()
                            }
                            workstation_desktop_core::ConnectionState::Connecting => {
                                "连接中…".to_string()
                            }
                            workstation_desktop_core::ConnectionState::Disconnected => {
                                "未连接".to_string()
                            }
                        },
                    )
                }),
        )
        .child(k::kv_row("当前通道", move || {
            let mode = st_cur.conn_mode().get();
            if st_cur.dev_diagnostics().get() {
                k::sh(format!(
                    "{} · {}",
                    mode.to_uppercase(),
                    st_cur.conn_endpoint().get()
                ))
            } else if mode == "wss" {
                k::sh("远程安全连接")
            } else {
                k::sh("本地服务连接")
            }
        }))
        .child(k::kv_row("有效权限", move || {
            k::sh(st_sc.active_scopes().get())
        }))
        .child(when(
            move || !st_err_cond.last_conn_error().get().is_empty(),
            move || {
                let st_et = st_err_body.clone();
                view()
                    .w_full()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(8.0))
                    .bg(t::bad().opacity(0.11))
                    .border(px(1.0))
                    .border_color(t::bad().opacity(0.35))
                    .test_id("settings-conn-error")
                    .child(
                        text(move || {
                            k::sh(format!("最近连接错误：{}", st_et.last_conn_error().get()))
                        })
                        .text_size(px(11.5))
                        .text_color(t::bad())
                        .select_text(),
                    )
                    .into_element()
            },
        ))
        .child(k::divider())
        .child(k::text_label(
            "本地服务连接（仅本机可用，零网络暴露）",
            12.0,
            t::text_sec(),
        ))
        .child(
            view()
                .flex_row()
                .items_end()
                .gap(px(8.0))
                .child(
                    k::labeled_text_field(
                        "本地服务路径",
                        st.settings.local_socket_input,
                        "~/.workstation/workstation.sock",
                        "input-local-socket",
                        false,
                        34.0,
                    )
                    .flex_1(),
                )
                .child(k::btn(
                    "切换到本地服务",
                    k::BtnKind::Primary,
                    "btn-connect-local",
                    move || {
                        let sock = st_local.settings.local_socket_input.get();
                        st_local.connect_local(&sock);
                    },
                )),
        )
        .child(k::divider())
        .child(k::text_label(
            "远程安全连接（加密通道 + 设备绑定访问令牌）",
            12.0,
            t::text_sec(),
        ))
        .child(k::labeled_text_field(
            "远程服务地址",
            st.settings.remote_url,
            "wss://your-host.example.com/ws（仅填域名自动补 /ws）",
            "input-remote-url",
            false,
            34.0,
        ))
        .child(k::labeled_text_field_with(
            "远程访问令牌",
            st.settings.remote_token,
            "输入访问令牌或点击下方一键签发",
            "input-remote-token",
            false,
            34.0,
            |i| i.masked(true),
        ))
        .child(
            view()
                .flex_row()
                .items_end()
                .gap(px(8.0))
                .child(
                    k::labeled_text_field(
                        "自定义根证书路径（可选）",
                        st.settings.remote_ca_path,
                        "/path/to/ca.pem（留空使用系统根证书）",
                        "input-remote-ca",
                        false,
                        34.0,
                    )
                    .flex_1(),
                )
                .child(k::toggle_btn(
                    move || {
                        if st_insec_lbl.remote_insecure().get() {
                            "已开启跳过证书校验（危险）".to_string()
                        } else {
                            "跳过证书校验（仅自签开发）".to_string()
                        }
                    },
                    move || st_insec_bg.remote_insecure().get(),
                    "btn-remote-insecure",
                    move || {
                        st_insec_set.dispatch(DesktopIntent::ToggleRemoteInsecure);
                    },
                )),
        )
        .child(when(
            move || st_insec_warn.remote_insecure().get(),
            || {
                k::text_label(
                    "警告：跳过证书校验仅用于临时自签联调，生产远程请配置根证书路径。",
                    11.0,
                    t::warn(),
                )
                .into_element()
            },
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(k::btn(
                    "连接远程服务",
                    k::BtnKind::Primary,
                    "btn-connect-remote",
                    move || {
                        st_remote.connect_remote();
                    },
                ))
                .child(k::btn_small(
                    "断开回本地",
                    k::BtnKind::Secondary,
                    "btn-remote-back-local",
                    move || {
                        let p = st_remote2.local_socket_path();
                        st_remote2.connect_local(&p);
                    },
                )),
        )
        .child(k::divider())
        .child(doctor_section(st_doc))
}

pub(super) fn doctor_section(st: Store) -> View {
    let st_run = st.clone();
    let st_busy = st.clone();
    let st_err_c = st.clone();
    let st_err_b = st.clone();
    let st_health_c = st.clone();
    let st_health_b = st.clone();
    let st_cap_summary = st.clone();
    let st_cap_refresh = st.clone();
    let st_rep_c = st.clone();
    let st_rep_items = st.clone();

    view()
        .w_full()
        .flex_col()
        .gap(px(9.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(k::text_label("连接与服务诊断", 12.0, t::text_sec()))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(when(
                            move || st_busy.doctor_busy().get(),
                            || {
                                k::text_label("正在执行诊断…", 11.0, t::accent_soft())
                                    .into_element()
                            },
                        ))
                        .child(k::btn_small(
                            "刷新能力清单",
                            k::BtnKind::Ghost,
                            "btn-refresh-capabilities",
                            move || {
                                st_cap_refresh.refresh_capabilities();
                            },
                        ))
                        .child(k::btn_small_loading(
                            "运行诊断",
                            "诊断中…",
                            st.doctor_busy(),
                            k::BtnKind::Secondary,
                            "btn-run-doctor",
                            move || {
                                st_run.run_doctor();
                            },
                        )),
                ),
        )
        .child(
            k::well()
                .w_full()
                .px(px(10.0))
                .py(px(7.0))
                .test_id("capability-discovery-status")
                .child(
                    text(move || k::sh(st_cap_summary.capabilities().get().summary_line()))
                        .text_size(px(11.2))
                        .font_family("SF Mono, Menlo, monospace")
                        .text_color(t::text_sec()),
                ),
        )
        .child(when(
            move || !st_err_c.doctor_error().get().is_empty(),
            move || {
                let s = st_err_b.clone();
                text(move || k::sh(s.doctor_error().get()))
                    .text_size(px(11.3))
                    .text_color(t::bad())
                    .test_id("doctor-error")
                    .into_element()
            },
        ))
        .child(when(
            move || st_health_c.doctor_health().get().is_some(),
            move || {
                let s = st_health_b.clone();
                k::well()
                    .w_full()
                    .px(px(10.0))
                    .py(px(7.0))
                    .test_id("doctor-health")
                    .child(
                        text(move || {
                            if let Some(h) = s.doctor_health().get() {
                                k::sh(format!(
                                    "Server 健康：{} v{} · PID {} · 客户端 {} · {}",
                                    h.engine, h.version, h.pid, h.connected_clients, h.socket_path
                                ))
                            } else {
                                k::sh(String::new())
                            }
                        })
                        .text_size(px(11.2))
                        .font_family("SF Mono, Menlo, monospace")
                        .text_color(t::text_sec()),
                    )
                    .into_element()
            },
        ))
        .child(when(
            move || st_rep_c.doctor_report().get().is_some(),
            move || {
                let s_items = st_rep_items.clone();
                view()
                    .w_full()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(8.0))
                    .test_id("doctor-checks")
                    .child(each(
                        move || {
                            s_items
                                .doctor_report()
                                .get()
                                .map(|r| r.checks)
                                .unwrap_or_default()
                        },
                        |c: &crate::types::DoctorCheck| c.name.clone(),
                        move |item: ReadSignal<crate::types::DoctorCheck>, _| -> AnyElement {
                            let c = item.get();
                            let tid = format!("doctor-check-{}", c.name);
                            let badge = if c.ok { "PASS" } else { "FAIL" };
                            let tone = if c.ok { "ok" } else { "bad" };
                            let detail = if c.path.is_empty() {
                                format!("{} · {}", c.name, badge)
                            } else {
                                format!("{} · {} ({})", c.name, badge, c.path)
                            };
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .px(px(9.0))
                                .py(px(5.0))
                                .rounded(px(8.0))
                                .bg(t::tone_bg(tone))
                                .border(px(1.0))
                                .border_color(t::tone_color(tone).opacity(0.35))
                                .test_id(&tid)
                                .child(view().size(px(6.5)).rounded_full().bg(t::tone_color(tone)))
                                .child(
                                    text(detail)
                                        .text_size(px(11.2))
                                        .font_family("SF Mono, Menlo, monospace")
                                        .text_color(t::tone_color(tone)),
                                )
                                .into_element()
                        },
                    ))
                    .into_element()
            },
        ))
}
