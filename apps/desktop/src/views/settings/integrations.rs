use crate::state::Store;
use crate::theme as t;
use crate::ui_kit as k;
use crate::ui_kit::card;
use nsh_core::prelude::*;

pub(super) fn gitlab_card(st: Store) -> View {
    let st_save = st.clone();
    let st_test = st.clone();
    let st_glstat = st.clone();
    card()
        .p(px(16.0))
        .flex_col()
        .gap(px(10.0))
        .child(k::heading("GitLab 集成配置", 14.0))
        .child(k::text_label(
            crate::ui_copy::GITLAB_DESCRIPTION,
            11.2,
            t::text_muted(),
        ))
        .child(k::labeled_text_field(
            "GitLab 服务地址",
            st.settings.gl_base_url,
            "https://gitlab.example.com",
            "input-gl-base",
            false,
            34.0,
        ))
        .child(k::labeled_text_field_with(
            "GitLab 个人访问令牌",
            st.settings.gl_token,
            "glpat-…（输入后点保存，不回显）",
            "input-gl-token",
            false,
            34.0,
            |i| i.masked(true),
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(k::btn_loading(
                    "保存 GitLab 配置",
                    "保存中…",
                    st.gl_busy(),
                    k::BtnKind::Primary,
                    "btn-save-gitlab",
                    move || st_save.save_gitlab_settings(),
                ))
                .child(k::btn_loading(
                    "测试连接",
                    "测试中…",
                    st.gl_busy(),
                    k::BtnKind::Secondary,
                    "btn-test-gitlab",
                    move || st_test.test_gitlab_connection(),
                )),
        )
        .child(k::text_label_dyn(
            move || k::sh(st_glstat.gl_status().get()),
            11.3,
            t::text_sec(),
        ))
}

pub(super) fn appearance_card(st: Store) -> View {
    let st_cur_t = st.clone();
    card()
        .p(px(16.0))
        .flex_col()
        .gap(px(10.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(k::heading("外观主题", 14.0))
                .child(
                    text(move || {
                        let tid = st_cur_t.theme_id().get();
                        let name = t::palette_by_id(&tid).map(|p| p.name).unwrap_or("冰川青蓝");
                        k::sh(format!("当前主题：{name}"))
                    })
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t::accent_soft()),
                ),
        )
        .child(k::text_label(
            crate::ui_copy::APPEARANCE_DESCRIPTION,
            11.5,
            t::text_sec(),
        ))
        .child(crate::views::theme_picker::theme_picker_list(
            st.clone(),
            false,
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .pt(px(4.0))
                .border_t(px(1.0))
                .border_color(t::hairline())
                .child(k::text_label(
                    "键盘快捷键：支持命令面板、任务子标签 1–5、侧栏搜索与快捷速查表",
                    11.5,
                    t::text_sec(),
                ))
                .child(k::btn_small(
                    "查看快捷键速查表 (?)",
                    k::BtnKind::Secondary,
                    "btn-open-shortcuts",
                    move || st.open_shortcuts_modal(),
                )),
        )
}

pub(super) fn developer_diagnostics_card(st: Store) -> View {
    let st_lbl = st.clone();
    let st_bg = st.clone();
    let st_set = st.clone();
    let st_cond = st.clone();
    let st_body = st.clone();

    card()
        .p(px(16.0))
        .flex_col()
        .gap(px(10.0))
        .test_id("card-dev-diagnostics")
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(k::heading("开发者诊断 (Developer Diagnostics)", 14.0))
                .child(k::toggle_btn(
                    move || {
                        if st_lbl.dev_diagnostics().get() {
                            "已开启开发者诊断".to_string()
                        } else {
                            "开启开发者诊断".to_string()
                        }
                    },
                    move || st_bg.dev_diagnostics().get(),
                    "btn-toggle-dev-diagnostics",
                    move || {
                        let next = !st_set.dev_diagnostics().get();
                        st_set.set_dev_diagnostics(next);
                    },
                )),
        )
        .child(k::text_label(
            crate::ui_copy::DEV_DIAGNOSTICS_DESCRIPTION,
            11.3,
            t::text_muted(),
        ))
        .child(when(
            move || st_cond.dev_diagnostics().get(),
            move || {
                let st_ep = st_body.clone();
                view()
                    .w_full()
                    .flex_col()
                    .gap(px(8.0))
                    .test_id("dev-diagnostics-panel")
                    .child(k::divider())
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(k::btn_small(
                                "开启 FPS 性能面板",
                                k::BtnKind::Secondary,
                                "btn-fps-on",
                                || {
                                    set_fps_enabled(true);
                                },
                            ))
                            .child(k::btn_small(
                                "关闭 FPS 面板",
                                k::BtnKind::Ghost,
                                "btn-fps-off",
                                || {
                                    set_fps_enabled(false);
                                },
                            )),
                    )
                    .child(k::kv_row("本地 UDS 路径", move || {
                        k::sh(st_ep.local_socket_path())
                    }))
                    .child(k::mono_label(
                        crate::ui_copy::ENGINE_BUILD_DETAILS,
                        11.0,
                        t::text_muted(),
                    ))
                    .into_element()
            },
        ))
}
