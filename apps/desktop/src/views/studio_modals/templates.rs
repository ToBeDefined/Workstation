use super::*;

pub(super) fn save_as_modal(st: Store, win: String) -> AnyElement {
    let st_open = st.clone();
    let win_for_open = win.clone();
    let st_dismiss = st.clone();
    let win_dismiss = win.clone();
    k::modal_card(
        move || st_open.studio_is_modal_open_for(ModalKind::SaveAs, &win_for_open),
        "modal-studio-save-as",
        600.0,
        620.0,
        move || st_dismiss.studio_close_modal_in_window(ModalKind::SaveAs, &win_dismiss),
        {
            let cb = st.clone();
            let win_b = win.clone();
            move || save_as_body(cb.clone(), win_b.clone()).into_element()
        },
    )
}

fn save_as_body(st: Store, win: String) -> View {
    let s = st.wf_studio.clone();
    let close_win = win.clone();
    let cancel_win = win.clone();
    view()
        .flex_col()
        .h(Metric::HeightTallDialog.points())
        .child(k::modal_header("保存为工作流模板", "模板与具体任务解耦，保存后可在新建任务或编排画布中复用", {
            let c = st.clone(); move || c.studio_close_modal_in_window(ModalKind::SaveAs, &close_win)
        }, "studio-save-as-close"))
        .child(
            view().flex_1().h_full().child(
                scroll().w_full().h_full().child(
                    view()
                        .flex_col()
                        .gap(Metric::InsetPanel.points())
                        .p(k::Space::Xxl.to_points())
                        .child(k::labeled_text_field(
                            "模板名称 *",
                            s.save_as_name,
                            "例如：iOS 特性交付标准流水线",
                            "studio-input-save-name",
                            false,
                            35.0,
                        ))
                        .child(
                            view().flex_col().gap(Metric::InsetDense.points())
                                .child(k::field_label(ui_copy::STUDIO_MODAL_SAVE_CATEGORY))
                                .child(k::select_pills(
                                    &[("custom", "自定义"), ("delivery", "交付"), ("ios", "iOS"), ("android", "Android"), ("fullstack", "多仓"), ("review", "审查")],
                                    s.save_as_cat.read_only(),
                                    {
                                        let c = st.clone(); move |v| c.studio_set_text_input(StudioTextInput::SaveAsCat, &v.to_string())
                                    },
                                    "studio-save-cat-",
                                )),
                        )
                        .child(k::labeled_text_field(
                            ui_copy::STUDIO_MODAL_SAVE_DESC,
                            s.save_as_desc,
                            "说明这条工作流适合什么场景、节点如何协作、有哪些前置约定",
                            "studio-input-save-desc",
                            true,
                            60.0,
                        ))
                        .child(k::labeled_text_field(
                            ui_copy::STUDIO_MODAL_SAVE_TAGS,
                            s.save_as_tags,
                            "例如：iOS, 独立验收, 并行审查",
                            "studio-input-save-tags",
                            false,
                            34.0,
                        ))
                        .child(
                            k::toggle_btn(
                                {
                                    let sig = s.save_as_publish;
                                    move || if sig.get() { "立即发布为不可变 v1（需预检无错误）" } else { "仅保存草稿（稍后再发布）" }
                                },
                                {
                                    let sig = s.save_as_publish; move || sig.get()
                                },
                                "studio-save-publish-toggle",
                                {
                                    let c = st.clone(); move || c.studio_toggle_form_bool("save_as_publish")
                                },
                            )
                            .self_start(),
                        )
                        .child(k::text_label("内置模板为只读基准：在内置模板上修改后保存，会自动另存为你的专属模板，绝不污染内置默认配置。", 11.0, Paint::Hint.color())),
                ),
            ),
        )
        .child(footer_row(vec![
            k::btn_small("取消", k::BtnKind::Secondary, "studio-save-as-cancel", {
                let c = st.clone(); move || c.studio_close_modal_in_window(ModalKind::SaveAs, &cancel_win)
            }).into_element(),
            k::btn_small_dyn(
                {
                    let sig = s.save_as_publish;
                    move || if sig.get() { k::sh("保存并发布 v1") } else { k::sh("保存为草稿") }
                },
                k::BtnKind::Primary,
                "studio-confirm-save-as",
                {
                    let c = st.clone(); move || c.studio_confirm_save_as()
                },
            )
            .into_element(),
        ]))
}

pub(super) fn publish_modal(st: Store, win: String) -> AnyElement {
    let st_open = st.clone();
    let win_for_open = win.clone();
    let st_dismiss = st.clone();
    let win_dismiss = win.clone();
    k::modal_card(
        move || st_open.studio_is_modal_open_for(ModalKind::Publish, &win_for_open),
        "modal-studio-publish",
        580.0,
        620.0,
        move || st_dismiss.studio_close_modal_in_window(ModalKind::Publish, &win_dismiss),
        {
            let cb = st.clone();
            let win_b = win.clone();
            move || publish_body(cb.clone(), win_b.clone()).into_element()
        },
    )
}

fn publish_body(st: Store, win: String) -> View {
    let s = st.wf_studio.clone();
    let close_win = win.clone();
    let cancel_win = win.clone();
    view()
        .flex_col()
        .h(Metric::HeightTallDialog.points())
        .child(k::modal_header(
            "发布模板新版本",
            "生成不可变版本快照（每模板保留最近 50 版）；已运行任务不会被改动",
            {
                let c = st.clone();
                move || c.studio_close_modal_in_window(ModalKind::Publish, &close_win)
            },
            "studio-publish-close",
        ))
        .child(
            view().flex_1().h_full().child(
                scroll().w_full().h_full().child(
                    view()
                        .flex_col()
                        .gap(k::Space::Lg.to_points())
                        .p(k::Space::Xxl.to_points())
                        .child(
                            text({
                                let s = s.clone();
                                move || {
                                    k::sh(format!(
                                        "即将发布版本：v{}（当前已发布版本：v{}）",
                                        s.current_tpl_head_version.get() + 1,
                                        s.current_tpl_head_version.get()
                                    ))
                                }
                            })
                            .text_size(Metric::TypeBody.points())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(Paint::ActionSurface.color()),
                        )
                        .child(
                            view()
                                .flex_col()
                                .gap(Metric::InsetDense.points())
                                .p(Metric::InsetPanel.points())
                                .rounded(Metric::CornerInput.points())
                                .bg(Paint::Recessed.color())
                                .child(k::field_label("相对上一发布版本的差异"))
                                .child(each(
                                    {
                                        let c = st.clone();
                                        move || c.studio_publish_diff_lines()
                                    },
                                    |l: &String| l.clone(),
                                    |item: ReadSignal<String>, _| -> AnyElement {
                                        text(move || k::sh(item.get()))
                                            .text_size(Metric::TypeAnnotation.points())
                                            .text_color(Paint::Secondary.color())
                                            .into_element()
                                    },
                                )),
                        )
                        .child(k::labeled_text_field(
                            ui_copy::STUDIO_MODAL_PUBLISH_NOTE,
                            s.publish_note,
                            "例如：增加安全扫描并行分支，调整验收自动重试为 2 次",
                            "studio-input-publish-note",
                            true,
                            64.0,
                        )),
                ),
            ),
        )
        .child(footer_row(vec![
            k::btn_small("取消", k::BtnKind::Secondary, "studio-publish-cancel", {
                let c = st.clone();
                move || c.studio_close_modal_in_window(ModalKind::Publish, &cancel_win)
            })
            .into_element(),
            k::btn_small(
                "确认发布版本",
                k::BtnKind::Primary,
                "studio-confirm-publish",
                {
                    let c = st.clone();
                    move || c.studio_confirm_publish()
                },
            )
            .into_element(),
        ]))
}

pub(super) fn launch_modal(st: Store, win: String) -> AnyElement {
    let st_open = st.clone();
    let win_for_open = win.clone();
    let st_dismiss = st.clone();
    let win_dismiss = win.clone();
    k::modal_card(
        move || st_open.studio_is_modal_open_for(ModalKind::Launch, &win_for_open),
        "modal-studio-launch",
        660.0,
        620.0,
        move || st_dismiss.studio_close_modal_in_window(ModalKind::Launch, &win_dismiss),
        {
            let cb = st.clone();
            let win_b = win.clone();
            move || launch_body(cb.clone(), win_b.clone()).into_element()
        },
    )
}

fn launch_body(st: Store, win: String) -> View {
    let s = st.wf_studio.clone();
    let close_win = win.clone();
    let cancel_win = win.clone();
    view()
        .flex_col()
        .h(Metric::HeightTallDialog.points())
        .child(k::modal_header("以此图新建工作流任务", ui_copy::STUDIO_MODAL_LAUNCH_SUBTITLE, {
            let c = st.clone(); move || c.studio_close_modal_in_window(ModalKind::Launch, &close_win)
        }, "studio-launch-close"))
        .child(
            view().flex_1().h_full().child(
                scroll().w_full().h_full().child(
                    view()
                        .flex_col()
                        .gap(Metric::InsetPanel.points())
                        .p(k::Space::Xxl.to_points())
                        .child(k::labeled_text_field(
                            ui_copy::STUDIO_MODAL_LAUNCH_GOAL,
                            s.launch_goal,
                            "例如：为订单详情页新增优惠券叠加计算并通过 iOS 模拟器验收",
                            "studio-launch-goal",
                            true,
                            74.0,
                        ))
                        .child(
                            view().flex_row().gap(k::Space::Lg.to_points())
                                .child(
                                    k::labeled_text_field(
                                        ui_copy::STUDIO_MODAL_LAUNCH_CWD,
                                        s.launch_cwd,
                                        "/Users/you/Git/project",
                                        "studio-launch-cwd",
                                        false,
                                        34.0,
                                    )
                                    .flex_1(),
                                )
                                .child(
                                    k::labeled_text_field(
                                        "预算上限 USD（可选）",
                                        s.launch_budget,
                                        "例如 20",
                                        "studio-launch-budget",
                                        false,
                                        34.0,
                                    )
                                    .w(Metric::WidthLabel.points()),
                                ),
                        )
                        .child(k::labeled_text_field(
                            ui_copy::STUDIO_MODAL_LAUNCH_VERIFY,
                            s.launch_verify,
                            "cargo test\n./verify.sh",
                            "studio-launch-verify",
                            true,
                            58.0,
                        ))
                        .child(
                            view().flex_col().gap(Metric::InsetDense.points())
                                .child(k::field_label("父工作区隔离模式（子节点默认 in-place 共享父集成目录以传递代码成果）"))
                                .child(k::select_pills(
                                    &[("in-place", "原地/共享"), ("auto", "自动"), ("worktree", "独立 worktree"), ("pool", "目录池")],
                                    s.launch_iso.read_only(),
                                    { let c = st.clone(); move |v| c.studio_set_text_input(StudioTextInput::LaunchIso, &v.to_string()) },
                                    "studio-liso-",
                                )),
                        )
                        .child(
                            view().flex_row().gap(Metric::InsetSection.points()).items_end()
                                .child(view().flex_col().gap(Metric::InsetDense.points())
                                    .child(k::field_label("自治档位"))
                                    .child(k::select_pills(
                                        &[("A1", "A1"), ("A2", "A2"), ("A3", "A3")],
                                        s.launch_auto.read_only(),
                                        { let c = st.clone(); move |v| c.studio_set_text_input(StudioTextInput::LaunchAuto, &v.to_string()) },
                                        "studio-lauto-",
                                    )))
                                .child(view().flex_col().gap(Metric::InsetDense.points())
                                    .child(k::field_label("父级 Harness"))
                                    .child(crate::views::shell::driver_picker(
                                        st.clone(),
                                        { let c = st.clone(); move || c.studio_driver_options(false) },
                                        s.launch_driver.read_only(),
                                        { let c = st.clone(); move |v| c.studio_set_text_input(StudioTextInput::LaunchDriver, &v.to_string()) },
                                        "studio-ldrv-",
                                    ))),
                        )
                        .child(
                            k::toggle_btn(
                                { let sig = s.launch_autostart; move || if sig.get() { "创建后立即启动执行（推荐）" } else { "仅创建任务，暂不启动" } },
                                { let sig = s.launch_autostart; move || sig.get() },
                                "studio-launch-autostart",
                                { let c = st.clone(); move || c.studio_toggle_form_bool("launch_autostart") },
                            )
                            .self_start(),
                        ),
                ),
            ),
        )
        .child(footer_row(vec![
            k::btn_small("取消", k::BtnKind::Secondary, "studio-launch-cancel", {
                let c = st.clone(); move || c.studio_close_modal_in_window(ModalKind::Launch, &cancel_win)
            }).into_element(),
            k::btn_small_dyn(
                { let sig = s.launch_autostart; move || if sig.get() { k::sh("创建并启动任务") } else { k::sh("创建任务") } },
                k::BtnKind::Primary,
                "studio-confirm-launch",
                { let c = st.clone(); move || c.studio_confirm_launch() },
            ).into_element(),
        ]))
}
