use super::*;

pub(super) fn apply_confirm_modal(st: Store, win: String) -> AnyElement {
    let st_open = st.clone();
    let win_for_open = win.clone();
    let st_dismiss = st.clone();
    let win_dismiss = win.clone();
    k::modal_card(
        move || st_open.studio_is_modal_open_for(ModalKind::ApplyConfirm, &win_for_open),
        "modal-studio-apply",
        640.0,
        620.0,
        move || st_dismiss.studio_close_modal_in_window(ModalKind::ApplyConfirm, &win_dismiss),
        {
            let cb = st.clone();
            let win_b = win.clone();
            move || apply_body(cb.clone(), win_b.clone()).into_element()
        },
    )
}

fn apply_body(st: Store, win: String) -> View {
    let s = st.wf_studio.clone();
    let close_win = win.clone();
    let cancel_win = win.clone();
    view()
        .flex_col()
        .h(Metric::HeightTallDialog.points())
        .child(k::modal_header("确认应用图变更到实例", ui_copy::STUDIO_MODAL_APPLY_SUBTITLE, {
            let c = st.clone(); move || c.studio_close_modal_in_window(ModalKind::ApplyConfirm, &close_win)
        }, "studio-apply-close"))
        .child(
            view().flex_1().h_full().child(
                scroll().w_full().h_full().child(
                    view()
                        .flex_col()
                        .gap(k::Space::Lg.to_points())
                        .p(k::Space::Xxl.to_points())
                        .child(
                            scroll().h(Metric::HeightPreview.points()).w_full().child(
                                view()
                                    .p(Metric::InsetPanel.points())
                                    .rounded(Metric::CornerInput.points())
                                    .bg(Paint::Recessed.color())
                                    .child(text({
                                        let sig = s.apply_summary_text;
                                        move || k::sh(sig.get())
                                    }).text_size(Metric::TypeSmall.points()).line_height(Metric::LineBody.points()).text_color(Paint::Body.color()).w_full()),
                            ),
                        )
                        .child(
                            view().flex_row().gap(k::Space::Md.to_points())
                                .child(k::toggle_btn("重跑参数已修改的已完成节点", {
                                    let sig = s.apply_reset_changed_done; move || sig.get()
                                }, "studio-apply-reset-done", {
                                    let c = st.clone(); move || c.studio_toggle_form_bool("apply_reset_changed_done")
                                }))
                                .child(k::toggle_btn("连带重跑受影响下游已完成节点", {
                                    let sig = s.apply_reset_downstream; move || sig.get()
                                }, "studio-apply-reset-downstream", {
                                    let c = st.clone(); move || c.studio_toggle_form_bool("apply_reset_downstream")
                                })),
                        )
                        .child(k::text_label("已完成且未勾选重跑的节点会保留成果与摘要（Continue-after-Done）；正在运行的受影响节点仅在你点击确认后才取消并重新调度。", 11.0, Paint::Hint.color())),
                ),
            ),
        )
        .child(footer_row(vec![
            k::btn_small("取消", k::BtnKind::Secondary, "studio-apply-cancel", {
                let c = st.clone(); move || c.studio_close_modal_in_window(ModalKind::ApplyConfirm, &cancel_win)
            }).into_element(),
            k::btn_small("确认应用", k::BtnKind::Primary, "studio-confirm-apply", {
                let c = st.clone(); move || c.studio_confirm_apply_modal()
            }).into_element(),
        ]))
}

pub(super) fn remove_node_modal(st: Store, win: String) -> AnyElement {
    let st_open = st.clone();
    let win_for_open = win.clone();
    let st_dismiss = st.clone();
    let win_dismiss = win.clone();
    k::modal_card(
        move || st_open.studio_is_modal_open_for(ModalKind::RemoveNode, &win_for_open),
        "modal-studio-remove-node",
        600.0,
        520.0,
        move || st_dismiss.studio_close_modal_in_window(ModalKind::RemoveNode, &win_dismiss),
        {
            let cb = st.clone();
            let win_b = win.clone();
            move || remove_body(cb.clone(), win_b.clone()).into_element()
        },
    )
}

fn remove_body(st: Store, win: String) -> View {
    let s = st.wf_studio.clone();
    let close_win = win.clone();
    let cancel_win = win.clone();
    view()
        .flex_col()
        .child(k::modal_header("确认从画布移除节点", "本地画布移除后不会立即改动线上任务；实例模式需点击「保存/运行」、模板模式需「发布」后生效", {
            let c = st.clone(); move || c.studio_close_modal_in_window(ModalKind::RemoveNode, &close_win)
        }, "studio-remove-close"))
        .child(
            view()
                .p(k::Space::Xxl.to_points())
                .child(
                    scroll().max_h(Metric::HeightList.points()).w_full().child(
                        view()
                            .p(k::Space::Lg.to_points())
                            .rounded(Metric::CornerInput.points())
                            .bg(Paint::Recessed.color())
                            .child(text({
                                let sig = s.remove_node_preview;
                                move || k::sh(sig.get())
                            }).text_size(Metric::TypeLabel.points()).line_height(Metric::LineReading.points()).text_color(Paint::Body.color()).w_full()),
                    ),
                ),
        )
        .child(footer_row(vec![
            k::btn_small("取消", k::BtnKind::Secondary, "studio-remove-cancel", {
                let c = st.clone(); move || c.studio_close_modal_in_window(ModalKind::RemoveNode, &cancel_win)
            }).into_element(),
            k::btn_small("确认从画布移除", k::BtnKind::Danger, "studio-confirm-remove-node", {
                let c = st.clone(); move || c.studio_confirm_remove_node()
            }).into_element(),
        ]))
}

pub(super) fn cancel_live_node_modal(st: Store, win: String) -> AnyElement {
    let st_open = st.clone();
    let win_for_open = win.clone();
    let st_dismiss = st.clone();
    let win_dismiss = win.clone();
    k::modal_card(
        move || st_open.studio_is_modal_open_for(ModalKind::CancelLiveNode, &win_for_open),
        "modal-studio-cancel-node",
        540.0,
        420.0,
        move || st_dismiss.studio_close_modal_in_window(ModalKind::CancelLiveNode, &win_dismiss),
        {
            let cb = st.clone();
            let win_b = win.clone();
            move || cancel_live_node_body(cb.clone(), win_b.clone()).into_element()
        },
    )
}

fn cancel_live_node_body(st: Store, win: String) -> View {
    let s = st.wf_studio.clone();
    let close_win = win.clone();
    let cancel_win = win.clone();
    view()
        .flex_col()
        .child(k::modal_header(
            "确认取消运行中的节点",
            "取消操作会立即中止该节点当前执行，节点将进入已取消待恢复态（可随时重新运行）",
            {
                let c = st.clone();
                move || c.studio_close_modal_in_window(ModalKind::CancelLiveNode, &close_win)
            },
            "studio-cancel-node-close",
        ))
        .child(
            view().p(k::Space::Xxl.to_points()).child(
                view()
                    .p(k::Space::Lg.to_points())
                    .rounded(Metric::CornerInput.points())
                    .bg(Paint::Recessed.color())
                    .flex_col()
                    .gap(k::Space::Sm.to_points())
                    .child(
                        text({
                            let title_sig = s.cancel_node_title;
                            move || k::sh(format!("目标节点：{}", title_sig.get()))
                        })
                        .text_size(Metric::TypeControl.points())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(Paint::Body.color()),
                    )
                    .child(k::text_label(
                        "下游依赖该节点的步骤将暂停等待，直至你重新运行或手动调整编排图。",
                        11.5,
                        Paint::Secondary.color(),
                    )),
            ),
        )
        .child(footer_row(vec![
            k::btn_small(
                "返回",
                k::BtnKind::Secondary,
                "studio-cancel-node-cancel",
                {
                    let c = st.clone();
                    move || c.studio_close_modal_in_window(ModalKind::CancelLiveNode, &cancel_win)
                },
            )
            .into_element(),
            k::btn_small(
                "确认取消运行",
                k::BtnKind::Danger,
                "studio-confirm-cancel-node",
                {
                    let c = st.clone();
                    move || c.studio_confirm_cancel_live_node()
                },
            )
            .into_element(),
        ]))
}

pub(super) fn discard_modal(st: Store, win: String) -> AnyElement {
    let st_open = st.clone();
    let win_for_open = win.clone();
    let st_dismiss = st.clone();
    let win_dismiss = win.clone();
    k::modal_card(
        move || st_open.studio_is_modal_open_for(ModalKind::Discard, &win_for_open),
        "modal-studio-discard",
        560.0,
        520.0,
        move || st_dismiss.studio_close_modal_in_window(ModalKind::Discard, &win_dismiss),
        {
            let cb = st.clone();
            let win_b = win.clone();
            move || discard_body(cb.clone(), win_b.clone()).into_element()
        },
    )
}

fn discard_body(st: Store, win: String) -> View {
    let close_win = win.clone();
    let cancel_win = win.clone();
    view()
        .flex_col()
        .child(k::modal_header("存在未保存的画布更改", "切换模板、实例或新建前，请选择如何处理当前画布上的修改", {
            let c = st.clone(); move || c.studio_close_modal_in_window(ModalKind::Discard, &close_win)
        }, "studio-discard-close"))
        .child(
            view()
                .p(k::Space::Xxl.to_points())
                .child(k::text_label("保存草稿会把当前画布写入模板草稿箱（不改动已发布版本，也不影响运行中的任务）；若希望直接丢弃本地更改请选择「放弃更改」。", 12.0, Paint::Secondary.color())),
        )
        .child(footer_row(vec![
            k::btn_small("取消", k::BtnKind::Ghost, "studio-discard-cancel", {
                let c = st.clone(); move || c.studio_close_modal_in_window(ModalKind::Discard, &cancel_win)
            }).into_element(),
            k::btn_small("放弃更改", k::BtnKind::Secondary, "studio-discard-confirm", {
                let c = st.clone(); move || c.run_studio_confirmed_pending_action(false)
            }).into_element(),
            k::btn_small("保存草稿并继续", k::BtnKind::Primary, "studio-discard-save-continue", {
                let c = st.clone(); move || c.run_studio_confirmed_pending_action(true)
            }).into_element(),
        ]))
}
