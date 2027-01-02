use super::*;

pub(crate) fn omni_quick_dispatch_body(st: Store) -> View {
    let st_c = st.clone();
    let st_back = st.clone();
    let st_cancel = st.clone();
    let st_go = st.clone();
    let st_w_bg = st.clone();
    let st_w_lbl = st.clone();
    let st_w_set = st.clone();
    let st_m = st.clone();
    let st_repos = st.clone();
    view()
        .flex_1()
        .flex_col()
        .h_full()
        .child(k::modal_header(
            "⌘K 快速派发",
            "一句话交给 Super-agent，自动进入自主验收闭环（Esc 返回命令面板）",
            move || st_c.dispatch(DesktopIntent::CloseOmni),
            "btn-close-omni",
        ))
        .child(
            scroll().flex_1().w_full().child(
                view()
                    .flex_col()
                    .gap(k::Space::Lg.to_points())
                    .p(k::Space::Xxl.to_points())
                    .child(crate::views::attachments::composer_attachment_chips(
                        st.clone(),
                        workstation_desktop_core::ComposerTarget::Omni,
                    ))
                    .child(crate::views::attachments::composer_mention_picker(
                        st.clone(),
                        workstation_desktop_core::ComposerTarget::Omni,
                    ))
                    .child(k::labeled_text_field_with(
                        "任务目标",
                        st.omni.omni_goal,
                        "例如：把结算模块超时重试逻辑修好并通过所有测试…",
                        "input-omni-goal",
                        true,
                        74.0,
                        |i| i.auto_focus(true),
                    ))
                    .child(crate::views::attachments::composer_attachment_toolbar(
                        st.clone(),
                        workstation_desktop_core::ComposerTarget::Omni,
                    ))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(k::field_label("模式"))
                            .child(k::select_pills(
                                &[
                                    ("autonomy", "自主闭环"),
                                    ("workflow", "工作流"),
                                    ("session", "会话"),
                                ],
                                st.omni_mode(),
                                move |v| st_m.dispatch(DesktopIntent::SetOmniMode(v)),
                                "omni-mode-",
                            )),
                    )
                    .child(k::labeled_text_field(
                        "工程目录（可选）",
                        st.launch.launch_cwd,
                        "留空继承当前任务或默认目录",
                        "input-omni-cwd",
                        false,
                        34.0,
                    ))
                    .child(recent_repo_picker(st_repos, "omni-repo-"))
                    .child(view().flex_row().child(k::toggle_btn(
                        move || {
                            if st_w_lbl.omni_warroom().get() {
                                "✓ 同时提示 Tern 作战室命令".to_string()
                            } else {
                                "＋ 同时提示 Tern 作战室命令".to_string()
                            }
                        },
                        move || st_w_bg.omni_warroom().get(),
                        "toggle-omni-warroom",
                        move || {
                            st_w_set.dispatch(DesktopIntent::ToggleOmniWarroom);
                        },
                    )))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(k::Space::Md.to_points())
                            .child(k::btn_small(
                                "← 返回命令面板",
                                k::BtnKind::Secondary,
                                "btn-omni-back-palette",
                                move || {
                                    st_back.exit_omni_dispatch_mode();
                                },
                            ))
                            .child(
                                view()
                                    .flex_row()
                                    .gap(k::Space::Md.to_points())
                                    .child(k::btn_small(
                                        "取消",
                                        k::BtnKind::Secondary,
                                        "btn-cancel-omni",
                                        move || {
                                            st_cancel.dispatch(DesktopIntent::CloseOmni);
                                        },
                                    ))
                                    .child(k::btn_loading(
                                        "立即派发 (⌘↵)",
                                        "派发中…",
                                        st.launch_busy(),
                                        k::BtnKind::Primary,
                                        "btn-launch-omni",
                                        move || {
                                            st_go.launch_omni();
                                        },
                                    )),
                            ),
                    ),
            ),
        )
}
