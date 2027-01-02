use super::inline_error_strip;
use super::screenshots::mobile_runs_split;
use crate::state::Store;
use crate::theme as t;
use crate::types::{MobileDevice, status_label_zh, status_tone};
use crate::ui_kit as k;
use crate::ui_kit::card;
use nsh_core::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MobileDeviceCapabilities {
    pub can_boot: bool,
    pub can_shutdown: bool,
}

pub fn derive_mobile_device_capabilities(d: &MobileDevice) -> MobileDeviceCapabilities {
    let key = device_key(d);
    let is_leased = d.lease_state.eq_ignore_ascii_case("leased")
        || d.lease_state.eq_ignore_ascii_case("busy")
        || d.holder_task_id
            .as_deref()
            .is_some_and(|h| !h.trim().is_empty());
    if is_leased {
        return MobileDeviceCapabilities {
            can_boot: false,
            can_shutdown: false,
        };
    }

    let state = d.state.trim().to_ascii_lowercase();
    let is_booted = matches!(state.as_str(), "booted" | "running" | "online" | "device");
    let is_shutdown = matches!(
        state.as_str(),
        "shutdown" | "shut_down" | "stopped" | "offline" | "off"
    );

    let is_ios = key.starts_with("ios:");
    let is_android_serial = key.starts_with("android:") && !key.starts_with("android-avd:");

    MobileDeviceCapabilities {
        can_boot: is_ios && is_shutdown,
        can_shutdown: is_booted && (is_ios || is_android_serial),
    }
}

pub(super) fn devices_section(st: Store) -> View {
    let st_pf = st.clone();
    let st_dev_load = st.clone();
    let st_dev_err_c = st.clone();
    let st_dev_err_b = st.clone();
    let st_dev_inline_c = st.clone();
    let st_dev_inline_b = st.clone();
    let st_dev_empty = st.clone();
    let st_dev_empty_act = st.clone();
    let st_dev_ref = st.clone();
    let st_ref_dev = st.clone();
    let st_ref_runs = st.clone();

    view()
        .flex_1()
        .h_full()
        .flex_col()
        .gap(px(12.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(k::select_pills(
                            &[("ios", "iOS"), ("android", "Android"), ("all", "全部")],
                            st.mobile_platform_filter(),
                            move |v| st_pf.set_mobile_platform_filter(&v),
                            "mob-pf-",
                        ))
                        .child(k::btn_small(
                            "刷新设备",
                            k::BtnKind::Secondary,
                            "btn-refresh-devices",
                            move || {
                                st_ref_dev.load_mobile_devices();
                            },
                        )),
                )
                .child(k::btn_small(
                    "刷新验证记录",
                    k::BtnKind::Ghost,
                    "btn-refresh-mobile-runs",
                    move || {
                        st_ref_runs.load_recent_mobile_runs();
                    },
                )),
        )
        .child(
            card()
                .max_h(px(230.0))
                .p(px(10.0))
                .child(
                    scroll()
                        .w_full()
                        .h_full()
                        .child(
                            view()
                                .flex_col()
                                .gap(px(6.0))
                                .child(when(
                                    move || {
                                        st_dev_load.mobile_devices_state().get().is_loading()
                                            && st_dev_load.mobile_devices().get().is_empty()
                                    },
                                    || {
                                        k::loading_state(
                                            "正在加载移动设备…",
                                            "mobile-devices-loading",
                                        )
                                        .into_element()
                                    },
                                ))
                                .child(when(
                                    move || {
                                        st_dev_err_c.mobile_devices_state().get().is_error()
                                            && st_dev_err_c.mobile_devices().get().is_empty()
                                    },
                                    move || {
                                        let msg = st_dev_err_b
                                            .mobile_devices_state()
                                            .get()
                                            .error_message()
                                            .unwrap_or("加载失败")
                                            .to_string();
                                        let st_retry = st_dev_err_b.clone();
                                        k::error_state(
                                            "无法加载移动设备",
                                            msg,
                                            "重试",
                                            "btn-mobile-devices-retry",
                                            move || st_retry.load_mobile_devices(),
                                        )
                                        .into_element()
                                    },
                                ))
                                .child(when(
                                    move || {
                                        st_dev_inline_c.mobile_devices_state().get().is_error()
                                            && !st_dev_inline_c.mobile_devices().get().is_empty()
                                    },
                                    move || {
                                        let msg = st_dev_inline_b
                                            .mobile_devices_state()
                                            .get()
                                            .error_message()
                                            .unwrap_or("加载失败")
                                            .to_string();
                                        let st_retry = st_dev_inline_b.clone();
                                        inline_error_strip(
                                            msg,
                                            "btn-mobile-devices-inline-retry",
                                            move || st_retry.load_mobile_devices(),
                                        )
                                        .into_element()
                                    },
                                ))
                                .child(when(
                                    move || {
                                        !st_dev_empty.mobile_devices_state().get().is_loading()
                                            && !st_dev_empty.mobile_devices_state().get().is_error()
                                            && st_dev_empty.mobile_devices().get().is_empty()
                                    },
                                    move || {
                                        let st_r = st_dev_empty_act.clone();
                                        k::empty_state_with_action(
                                            "",
                                            "未检测到可用移动设备或模拟器",
                                            "确认本机已安装 Xcode Simulator 或 Android AVD，然后点击「刷新设备」",
                                            "刷新设备",
                                            k::BtnKind::Secondary,
                                            "btn-mobile-devices-empty-refresh",
                                            move || st_r.load_mobile_devices(),
                                        )
                                        .into_element()
                                    },
                                ))
                                .child(each(
                                    move || st_dev_ref.mobile_devices().get(),
                                    |d: &MobileDevice| device_key(d),
                                    {
                                        let st_row = st.clone();
                                        move |item: ReadSignal<MobileDevice>, _| -> AnyElement {
                                            device_row(&item.get(), st_row.clone()).into_element()
                                        }
                                    },
                                )),
                        ),
                ),
        )
        .child(view().flex_1().h_full().child(mobile_runs_split(st, true)))
}

fn device_key(d: &MobileDevice) -> String {
    if !d.lease_key.is_empty() {
        d.lease_key.clone()
    } else if !d.id.is_empty() {
        d.id.clone()
    } else {
        d.udid.clone()
    }
}

fn device_action_btn(
    st: Store,
    key: String,
    action: &'static str,
    label: &'static str,
    busy_label: &'static str,
    kind: k::BtnKind,
    on_press: impl Fn(Store, String) + 'static,
) -> nsh_base::ButtonElement {
    let (base_bg, hover_bg, fg, border) = match kind {
        k::BtnKind::Ok => (
            t::ok().opacity(0.12),
            t::ok().opacity(0.21),
            t::tone_color("ok"),
            t::ok().opacity(0.28),
        ),
        _ => (
            t::hover_tint(0.0),
            t::hover_tint(0.065),
            t::text_sec(),
            t::hover_tint(0.0),
        ),
    };
    let k_dis = key.clone();
    let k_op = key.clone();
    let k_a11y = key.clone();
    let k_hov = key.clone();
    let k_press = key.clone();
    let k_dot = key.clone();
    let k_txt = key;

    let st_dis = st.clone();
    let st_op = st.clone();
    let st_a11y = st.clone();
    let st_hov = st.clone();
    let st_press = st.clone();
    let st_dot = st.clone();
    let st_txt = st;

    nsh_base::button()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(5.0))
        .px(px(10.0))
        .py(px(5.0))
        .rounded(px(8.0))
        .border_curve(BorderCurve::Continuous)
        .bg(base_bg)
        .border(px(1.0))
        .border_color(border)
        .cursor_pointer()
        .disabled(move || st_dis.mobile_device_busy_action(&k_dis).is_some())
        .opacity(move || {
            if st_op.mobile_device_busy_action(&k_op).is_some() {
                0.45_f32
            } else {
                1.0_f32
            }
        })
        .accessibility_state(move || {
            let active = st_a11y.mobile_device_busy_action(&k_a11y);
            nsh_core::AccessibilityState {
                busy: active == Some(action),
                disabled: active.is_some(),
                ..Default::default()
            }
        })
        .hover(move |s| {
            if st_hov.mobile_device_busy_action(&k_hov).is_some() {
                s
            } else {
                s.bg(hover_bg)
            }
        })
        .focus_visible(|s| {
            s.ring(px(2.0))
                .ring_color(t::focus_ring())
                .border_color(t::focus_ring())
        })
        .on_press(move || {
            if st_press.mobile_device_busy_action(&k_press).is_none() {
                on_press(st_press.clone(), k_press.clone());
            }
        })
        .child(when(
            move || st_dot.mobile_device_busy_action(&k_dot) == Some(action),
            move || {
                view()
                    .size(px(6.0))
                    .rounded_full()
                    .bg(fg)
                    .animate_pulse()
                    .flex_none()
                    .into_element()
            },
        ))
        .child(
            text(move || {
                if st_txt.mobile_device_busy_action(&k_txt) == Some(action) {
                    k::sh(busy_label)
                } else {
                    k::sh(label)
                }
            })
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(fg)
            .number_of_lines(1),
        )
}

fn device_row(d: &MobileDevice, st: Store) -> View {
    let s = d.clone();
    let key = device_key(d);
    let caps = derive_mobile_device_capabilities(d);
    let lease_label = status_label_zh(&s.lease_state);
    let key_boot_cond = key.clone();
    let key_boot_btn = key.clone();
    let key_down_cond = key.clone();
    let key_down_btn = key;
    let st_boot_cond = st.clone();
    let st_boot_btn = st.clone();
    let st_down_cond = st.clone();
    let st_down_btn = st;

    card()
        .px(px(12.0))
        .py(px(8.0))
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            view()
                .flex_col()
                .gap(px(2.0))
                .child(k::text_label(s.name, 12.2, t::text()))
                .child(k::text_label(
                    format!("{} · {} · 租约 {}", s.platform, s.runtime, lease_label),
                    10.8,
                    t::text_muted(),
                )),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(when(
                    move || {
                        caps.can_boot
                            || st_boot_cond.mobile_device_busy_action(&key_boot_cond)
                                == Some("boot")
                    },
                    move || {
                        device_action_btn(
                            st_boot_btn.clone(),
                            key_boot_btn.clone(),
                            "boot",
                            "无头启动",
                            "启动中…",
                            k::BtnKind::Ok,
                            |store, dev_key| store.boot_mobile(&dev_key),
                        )
                        .into_element()
                    },
                ))
                .child(when(
                    move || {
                        caps.can_shutdown
                            || st_down_cond.mobile_device_busy_action(&key_down_cond)
                                == Some("shutdown")
                    },
                    move || {
                        device_action_btn(
                            st_down_btn.clone(),
                            key_down_btn.clone(),
                            "shutdown",
                            "关闭",
                            "关闭中…",
                            k::BtnKind::Ghost,
                            |store, dev_key| store.shutdown_mobile(&dev_key),
                        )
                        .into_element()
                    },
                ))
                .child(k::pill(status_label_zh(&s.state), status_tone(&s.state))),
        )
}
