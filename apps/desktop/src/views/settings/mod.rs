mod connection;
mod integrations;
mod mcp_rules;
mod security;

pub use security::step_up_modal;

use connection::{connection_card, model_defaults_card};
use integrations::{appearance_card, developer_diagnostics_card, gitlab_card};
use mcp_rules::{allowlist_rules_card, mcp_servers_card};
use security::dpop_card;

use crate::state::Store;
use crate::theme as t;
use crate::ui_kit as k;
use crate::ui_kit::card;
use nsh_core::prelude::*;

pub fn settings_view(st: Store) -> View {
    let sections: [(&str, &str); 7] = [
        ("appearance", "外观与快捷键"),
        ("models", "模型与推理"),
        ("connection", "服务连接"),
        ("mcp", "MCP 工具服务"),
        ("allowlist", "命令白名单"),
        ("gitlab", "GitLab 集成"),
        ("diagnostics", "高级与诊断"),
    ];

    let mut nav_items: Vec<AnyElement> = Vec::new();
    for (id, label) in sections {
        let st_bg = st.clone();
        let st_tx = st.clone();
        let st_sel = st.clone();
        let st_press = st.clone();
        let id_bg = id.to_string();
        let id_tx = id.to_string();
        let id_sel = id.to_string();
        let id_press = id.to_string();
        nav_items.push(
            k::interactive_row(&format!("settings-nav-{id}"), move || {
                st_press.select_settings_section(&id_press);
            })
            .w_full()
            .px(px(11.0))
            .py(px(8.0))
            .rounded(px(8.0))
            .selected(move || st_sel.settings_section().get() == id_sel)
            .bg(move || {
                if st_bg.settings_section().get() == id_bg {
                    t::accent_tint(0.12)
                } else {
                    t::hover_tint(0.0)
                }
            })
            .hover(|s| s.bg(t::hover_tint(0.05)))
            .child(
                text(label)
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(move || {
                        if st_tx.settings_section().get() == id_tx {
                            t::accent_soft()
                        } else {
                            t::text_sec()
                        }
                    }),
            )
            .into_element(),
        );
    }

    let left_rail = card()
        .test_id("settings-nav-rail")
        .w(px(204.0))
        .min_w(px(204.0))
        .p(px(10.0))
        .flex_col()
        .gap(px(4.0))
        .child(
            view()
                .px(px(10.0))
                .pt(px(4.0))
                .pb(px(8.0))
                .child(k::heading("连接与设置", 15.0)),
        )
        .children(nav_items);

    let st_app_c = st.clone();
    let st_app = st.clone();
    let st_models_c = st.clone();
    let st_models = st.clone();
    let st_conn_c = st.clone();
    let st_conn = st.clone();
    let st_mcp_c = st.clone();
    let st_mcp = st.clone();
    let st_allow_c = st.clone();
    let st_allow = st.clone();
    let st_gl_c = st.clone();
    let st_gl = st.clone();
    let st_diag_c = st.clone();
    let st_diag = st;

    let right_pane = scroll().flex_1().h_full().child(
        view()
            .flex_col()
            .gap(px(12.0))
            .pb(px(20.0))
            .child(when(
                move || st_app_c.settings_section().get() == "appearance",
                move || appearance_card(st_app.clone()).into_element(),
            ))
            .child(when(
                move || st_models_c.settings_section().get() == "models",
                move || model_defaults_card(st_models.clone()).into_element(),
            ))
            .child(when(
                move || st_conn_c.settings_section().get() == "connection",
                move || {
                    view()
                        .flex_col()
                        .gap(px(12.0))
                        .child(connection_card(st_conn.clone()))
                        .child(dpop_card(st_conn.clone()))
                        .into_element()
                },
            ))
            .child(when(
                move || st_mcp_c.settings_section().get() == "mcp",
                move || mcp_servers_card(st_mcp.clone()).into_element(),
            ))
            .child(when(
                move || st_allow_c.settings_section().get() == "allowlist",
                move || allowlist_rules_card(st_allow.clone()).into_element(),
            ))
            .child(when(
                move || st_gl_c.settings_section().get() == "gitlab",
                move || gitlab_card(st_gl.clone()).into_element(),
            ))
            .child(when(
                move || st_diag_c.settings_section().get() == "diagnostics",
                move || developer_diagnostics_card(st_diag.clone()).into_element(),
            )),
    );

    view()
        .flex_1()
        .h_full()
        .w_full()
        .flex_row()
        .items_start()
        .gap(px(14.0))
        .child(left_rail)
        .child(right_pane)
}
