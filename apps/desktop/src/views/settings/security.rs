use crate::state::{DesktopIntent, Store};
use crate::theme as t;
use crate::ui_kit as k;
use crate::ui_kit::card;
use nsh_core::prelude::*;

pub(super) fn dpop_card(st: Store) -> View {
    let st_mint = st.clone();
    let st_copy_jwk = st.clone();
    let st_jkt = st.clone();
    let st_mstat = st.clone();
    let st_tok_cond = st.clone();
    let st_tok_body = st.clone();
    let st_adv_lbl = st.clone();
    let st_adv_bg = st.clone();
    let st_adv_tog = st.clone();
    let st_adv_cond = st.clone();

    card()
        .p(px(16.0))
        .flex_col()
        .gap(px(10.0))
        .child(k::heading("远程访问令牌签发", 14.0))
        .child(k::text_label(
            "为远程连接签发与本机设备绑定的访问令牌，仅需在本机连接下操作。",
            11.3,
            t::text_muted(),
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(k::select_pills(
                    &[
                        ("operator", "操作员（读+任务+审批）"),
                        ("readonly", "只读观察"),
                    ],
                    st.mint_preset(),
                    move |v| st_mint.dispatch(DesktopIntent::SetMintPreset(v)),
                    "mint-preset-",
                ))
                .child(k::btn_loading(
                    "一键签发 7 天远程令牌",
                    "签发中…",
                    st.mint_busy(),
                    k::BtnKind::Primary,
                    "btn-mint-token",
                    {
                        let s = st.clone();
                        move || s.mint_remote_token()
                    },
                )),
        )
        .child(k::text_label_dyn(
            move || k::sh(st_mstat.mint_status().get()),
            11.3,
            t::text_sec(),
        ))
        .child(when(
            move || !st_tok_cond.minted_token().get().is_empty(),
            move || {
                let st_c = st_tok_body.clone();
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(k::mono_label(
                        "访问令牌已生成并填入上方输入框（点击复制）",
                        11.0,
                        t::ok(),
                    ))
                    .child(k::btn_small(
                        "复制令牌",
                        k::BtnKind::Secondary,
                        "btn-copy-minted-token",
                        move || {
                            let tok = st_c.minted_token().get();
                            spawn(async move {
                                let _ = set_clipboard_text(tok).await;
                            });
                            st_c.set_notice("远程访问令牌已复制（请妥善保存）", "ok");
                        },
                    ))
                    .into_element()
            },
        ))
        .child(k::divider())
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(k::text_label("高级协议与设备密钥详情", 12.0, t::text_sec()))
                .child(k::toggle_btn(
                    move || {
                        if st_adv_lbl.settings_advanced_protocol_open().get() {
                            "收起协议详情 ▴".to_string()
                        } else {
                            "展开协议详情 ▾".to_string()
                        }
                    },
                    move || st_adv_bg.settings_advanced_protocol_open().get(),
                    "btn-toggle-protocol-details",
                    move || {
                        st_adv_tog.toggle_settings_advanced_protocol();
                    },
                )),
        )
        .child(when(
            move || st_adv_cond.settings_advanced_protocol_open().get(),
            move || {
                let st_jkt_inner = st_jkt.clone();
                let st_copy_inner = st_copy_jwk.clone();
                k::well()
                    .test_id("settings-protocol-details")
                    .w_full()
                    .p(px(10.0))
                    .flex_col()
                    .gap(px(8.0))
                    .child(k::text_label(
                        crate::ui_copy::DPOP_DESCRIPTION,
                        11.2,
                        t::text_muted(),
                    ))
                    .child(k::kv_row("公钥指纹 JKT", move || {
                        k::sh(st_jkt_inner.dpop_jkt().get())
                    }))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(k::text_label("设备公钥 JWK", 12.0, t::text_muted()))
                            .child(k::btn_small(
                                "复制公钥 JWK",
                                k::BtnKind::Ghost,
                                "btn-copy-jwk",
                                move || {
                                    let jwk = st_copy_inner.dpop_jwk().get();
                                    spawn(async move {
                                        let _ = set_clipboard_text(jwk).await;
                                    });
                                    st_copy_inner.set_notice("设备公钥 JWK 已复制到剪贴板", "ok");
                                },
                            )),
                    )
                    .child(k::mono_label(
                        "底层协议：Unix Domain Socket (UDS) · WSS + TLS + DPoP · RPC: doctor / system.health / system.capabilities",
                        10.6,
                        t::text_muted(),
                    ))
                    .into_element()
            },
        ))
}

pub fn step_up_modal(st: Store) -> AnyElement {
    let st_open = st.step_up_open();
    let st_dismiss = st.clone();
    let st_close = st.clone();
    let st_close2 = st.clone();
    let st_submit = st.clone();
    let st_code = st.clone();
    let st_err = st.clone();
    k::modal_card(
        st_open,
        "modal-step-up",
        440.0,
        420.0,
        move || st_dismiss.dispatch(DesktopIntent::CloseStepUp),
        move || {
            let st_c1 = st_close.clone();
            let st_c2 = st_close2.clone();
            let st_s = st_submit.clone();
            let st_cd = st_code.clone();
            let st_e = st_err.clone();
            view()
                .flex_col()
                .child(k::modal_header(
                    "安全二次提权 (TOTP)",
                    "高危门禁需要 6 位动态验证码换取 5 分钟提权凭证",
                    move || {
                        st_c1.dispatch(DesktopIntent::CloseStepUp);
                    },
                    "btn-close-step-up",
                ))
                .child(
                    view()
                        .flex_col()
                        .gap(px(12.0))
                        .p(px(20.0))
                        .child(k::labeled_text_field_with(
                            "6 位 TOTP 验证码",
                            st_cd.settings.step_up_code,
                            "例如 123456",
                            "input-step-up-code",
                            false,
                            40.0,
                            |i| i.auto_focus(true),
                        ))
                        .child(
                            k::live_text_alert(
                                move || k::sh(st_e.step_up_error().get()),
                                11.5,
                                t::bad(),
                            )
                            .test_id("step-up-error"),
                        )
                        .child(
                            view()
                                .flex_row()
                                .justify_end()
                                .gap(px(8.0))
                                .child(k::btn_small(
                                    "取消",
                                    k::BtnKind::Secondary,
                                    "btn-cancel-step-up",
                                    move || {
                                        st_c2.dispatch(DesktopIntent::CloseStepUp);
                                    },
                                ))
                                .child(k::btn(
                                    "提权并继续审批",
                                    k::BtnKind::Primary,
                                    "btn-submit-step-up",
                                    move || {
                                        st_s.submit_step_up();
                                    },
                                )),
                        ),
                )
                .into_element()
        },
    )
}
