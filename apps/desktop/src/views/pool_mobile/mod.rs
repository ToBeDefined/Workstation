use crate::state::{DesktopIntent, Store};
use crate::theme as t;
use crate::ui_kit as k;
use crate::ui_kit::card;
use nsh_core::prelude::*;

mod devices;
mod screenshots;
mod slots_worktrees;

use devices::devices_section;
pub use devices::{MobileDeviceCapabilities, derive_mobile_device_capabilities};
use screenshots::mobile_runs_split;
pub use screenshots::{format_screenshot_caption, shot_zoom_modal};
use slots_worktrees::{pool_slots_section, worktrees_section};

pub fn task_verify_tab(st: Store) -> View {
    let st_ios = st.clone();
    let st_and = st.clone();
    let st_ref = st.clone();
    view()
        .flex_1()
        .h_full()
        .flex_col()
        .gap(px(10.0))
        .child(
            card()
                .p(px(12.0))
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    view()
                        .flex_col()
                        .gap(px(3.0))
                        .child(k::heading("当前任务的移动端构建 / 安装 / UI 验证", 13.0))
                        .child(k::text_label(
                            "Server 自动申请设备租约（互斥防冲突），执行验证步骤并留存截图证据",
                            11.2,
                            t::text_muted(),
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(k::btn_small_loading(
                            "iOS 验证",
                            "验证中…",
                            st.mobile_busy(),
                            k::BtnKind::Secondary,
                            "btn-verify-ios",
                            move || {
                                st_ios.dispatch(DesktopIntent::RunMobileVerifyForPlatform(
                                    "ios".to_string(),
                                ));
                            },
                        ))
                        .child(k::btn_small_loading(
                            "Android 验证",
                            "验证中…",
                            st.mobile_busy(),
                            k::BtnKind::Secondary,
                            "btn-verify-android",
                            move || {
                                st_and.dispatch(DesktopIntent::RunMobileVerifyForPlatform(
                                    "android".to_string(),
                                ));
                            },
                        ))
                        .child(k::btn_small(
                            "刷新记录",
                            k::BtnKind::Ghost,
                            "btn-refresh-task-mobile",
                            move || {
                                st_ref.load_mobile_runs_task();
                            },
                        )),
                ),
        )
        .child(mobile_runs_split(st, false))
}

pub fn pool_view(st: Store) -> View {
    let st_sub = st.clone();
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
                .child(k::heading("资源池 · 多工程并行互斥与移动设备", 15.0))
                .child(k::select_pills(
                    &[
                        ("pool", "并行目录池与工作区"),
                        ("worktrees", "Git Worktrees"),
                        ("devices", "移动模拟器与验证"),
                    ],
                    st.pool_subtab(),
                    move |v| st_sub.dispatch(DesktopIntent::SetPoolSubtab(v)),
                    "pool-sub-",
                )),
        )
        .child(pool_router(st))
}

fn pool_router(st: Store) -> AnyElement {
    let subtab = st.pool_subtab();
    let s1 = st.clone();
    let s2 = st.clone();
    let s3 = st.clone();
    view()
        .flex_1()
        .h_full()
        .child(when(
            move || subtab.get() == "pool",
            move || pool_slots_section(s1.clone()).into_element(),
        ))
        .child(when(
            move || subtab.get() == "worktrees",
            move || worktrees_section(s2.clone()).into_element(),
        ))
        .child(when(
            move || subtab.get() == "devices",
            move || devices_section(s3.clone()).into_element(),
        ))
        .into_element()
}

pub(super) fn inline_error_strip(
    detail: String,
    retry_test_id: &'static str,
    on_retry: impl Fn() + 'static,
) -> View {
    view()
        .w_full()
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(8.0))
        .bg(t::bad().opacity(0.08))
        .border(px(1.0))
        .border_color(t::bad().opacity(0.28))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            k::text_label(format!("刷新失败：{detail}"), 11.0, t::tone_color("bad"))
                .flex_1()
                .number_of_lines(2),
        )
        .child(k::btn_small(
            "重试",
            k::BtnKind::Secondary,
            retry_test_id,
            on_retry,
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::MobileDevice;

    fn device(key: &str, state: &str, lease_state: &str, holder: Option<&str>) -> MobileDevice {
        MobileDevice {
            lease_key: key.to_string(),
            state: state.to_string(),
            lease_state: lease_state.to_string(),
            holder_task_id: holder.map(ToString::to_string),
            ..MobileDevice::default()
        }
    }

    #[test]
    fn device_capabilities_gate_boot_and_shutdown_by_platform_state_and_lease() {
        // Non-leased shutdown iOS simulator: can boot, cannot shutdown
        assert_eq!(
            derive_mobile_device_capabilities(&device("ios:UDID-1", "Shutdown", "free", None)),
            MobileDeviceCapabilities {
                can_boot: true,
                can_shutdown: false,
            }
        );

        // Non-leased booted iOS simulator: cannot boot, can shutdown
        assert_eq!(
            derive_mobile_device_capabilities(&device("ios:UDID-1", "Booted", "free", None)),
            MobileDeviceCapabilities {
                can_boot: false,
                can_shutdown: true,
            }
        );

        // Leased booted iOS simulator: neither boot nor shutdown
        assert_eq!(
            derive_mobile_device_capabilities(&device(
                "ios:UDID-1",
                "Booted",
                "leased",
                Some("task_1")
            )),
            MobileDeviceCapabilities {
                can_boot: false,
                can_shutdown: false,
            }
        );

        // Running Android serial device (non-leased): cannot boot, can shutdown
        assert_eq!(
            derive_mobile_device_capabilities(&device(
                "android:emulator-5554",
                "running",
                "free",
                None
            )),
            MobileDeviceCapabilities {
                can_boot: false,
                can_shutdown: true,
            }
        );

        // Android AVD key: never boot or shutdown
        assert_eq!(
            derive_mobile_device_capabilities(&device(
                "android-avd:Pixel_8",
                "shutdown",
                "free",
                None
            )),
            MobileDeviceCapabilities {
                can_boot: false,
                can_shutdown: false,
            }
        );
        assert_eq!(
            derive_mobile_device_capabilities(&device(
                "android-avd:Pixel_8",
                "running",
                "free",
                None
            )),
            MobileDeviceCapabilities {
                can_boot: false,
                can_shutdown: false,
            }
        );
    }
}
