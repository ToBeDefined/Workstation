use super::*;

pub(super) fn merge_conflict_modal(st: Store, win: String) -> AnyElement {
    let st_open = st.clone();
    let win_open = win.clone();
    let st_dismiss = st.clone();
    k::modal_card(
        move || st_open.studio_is_modal_open_for(ModalKind::MergeConflict, &win_open),
        "modal-studio-merge-conflict",
        700.0,
        620.0,
        move || st_dismiss.studio_close_modal_core(ModalKind::MergeConflict),
        {
            let cb = st.clone();
            move || merge_conflict_body(cb.clone()).into_element()
        },
    )
}

fn merge_conflict_body(st: Store) -> View {
    let rows = each(
        {
            let c = st.clone();
            move || c.studio_merge_conflict_rows()
        },
        |r: &crate::state::studio_bridge::StudioMergeRowVm| r.key.clone(),
        {
            let c = st.clone();
            move |item: ReadSignal<crate::state::studio_bridge::StudioMergeRowVm>,
                  _|
                  -> AnyElement {
                let r = item.get();
                let key_l = r.key.clone();
                let key_r = r.key.clone();
                let key_k = r.key.clone();
                let key_d = r.key.clone();
                let conflict_kind = r.kind;
                let card_body = view()
                    .w_full()
                    .p(k::Space::Lg.to_points())
                    .rounded(Metric::CornerPanel.points())
                    .bg(Paint::Recessed.color())
                    .border(Metric::StrokeOutline.points())
                    .border_color(Paint::Outline.color())
                    .flex_col()
                    .gap(k::Space::Sm.to_points())
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                text(k::sh(r.title.clone()))
                                    .text_size(Metric::TypeControl.points())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(Paint::Body.color()),
                            )
                            .child(k::text_label(
                                r.kind_label.clone(),
                                10.5,
                                Paint::Warning.color(),
                            )),
                    )
                    .child(
                        text(k::sh(r.detail_text.clone()))
                            .text_size(Metric::TypeAnnotation.points())
                            .text_color(Paint::Secondary.color())
                            .w_full(),
                    );
                let buttons = match conflict_kind {
                    crate::state::studio_bridge::MergeConflictKind::Field => view()
                        .flex_row()
                        .gap(k::Space::Md.to_points())
                        .mt(k::Space::Xs.to_points())
                        .child(k::btn_small(
                            "采用本地",
                            k::BtnKind::Primary,
                            &format!("studio-merge-local-{}", safe_key(&key_l)),
                            {
                                let c = c.clone();
                                move || c.studio_resolve_merge(&key_l, MergeResolution::UseLocal)
                            },
                        ))
                        .child(k::btn_small(
                            "采用线上",
                            k::BtnKind::Secondary,
                            &format!("studio-merge-remote-{}", safe_key(&key_r)),
                            {
                                let c = c.clone();
                                move || c.studio_resolve_merge(&key_r, MergeResolution::UseRemote)
                            },
                        )),
                    crate::state::studio_bridge::MergeConflictKind::DeleteEdit => view()
                        .flex_row()
                        .gap(k::Space::Md.to_points())
                        .mt(k::Space::Xs.to_points())
                        .child(k::btn_small(
                            "保留节点（不删）",
                            k::BtnKind::Ok,
                            &format!("studio-merge-keep-{}", safe_key(&key_k)),
                            {
                                let c = c.clone();
                                move || c.studio_resolve_merge(&key_k, MergeResolution::KeepNode)
                            },
                        ))
                        .child(k::btn_small(
                            "确认删除",
                            k::BtnKind::Danger,
                            &format!("studio-merge-del-{}", safe_key(&key_d)),
                            {
                                let c = c.clone();
                                move || c.studio_resolve_merge(&key_d, MergeResolution::DeleteNode)
                            },
                        )),
                    crate::state::studio_bridge::MergeConflictKind::GraphValidation => view()
                        .flex_row()
                        .gap(k::Space::Md.to_points())
                        .mt(k::Space::Xs.to_points())
                        .child(k::btn_small(
                            "采用本地连线",
                            k::BtnKind::Primary,
                            &format!("studio-merge-deps-local-{}", safe_key(&key_l)),
                            {
                                let c = c.clone();
                                move || c.studio_resolve_merge(&key_l, MergeResolution::UseLocal)
                            },
                        ))
                        .child(k::btn_small(
                            "采用线上连线",
                            k::BtnKind::Secondary,
                            &format!("studio-merge-deps-remote-{}", safe_key(&key_r)),
                            {
                                let c = c.clone();
                                move || c.studio_resolve_merge(&key_r, MergeResolution::UseRemote)
                            },
                        )),
                };
                card_body.child(buttons).into_element()
            }
        },
    );

    view()
        .flex_col()
        .h(Metric::HeightTallDialog.points())
        .child(k::modal_header(
            "三方合并冲突裁决",
            ui_copy::STUDIO_MODAL_MERGE_SUBTITLE,
            {
                let c = st.clone();
                move || c.studio_close_modal_core(ModalKind::MergeConflict)
            },
            "studio-merge-close",
        ))
        .child(
            view()
                .flex_1()
                .h_full()
                .w_full()
                .p(Metric::InsetBlock.points())
                .child(
                    scroll().w_full().h_full().child(
                        view()
                            .flex_col()
                            .gap(Metric::InsetField.points())
                            .w_full()
                            .child(rows),
                    ),
                ),
        )
        .child(footer_row(vec![
            k::btn_small(
                "暂不合并，保留本地画布",
                k::BtnKind::Secondary,
                "studio-merge-cancel",
                {
                    let c = st.clone();
                    move || c.studio_close_modal_core(ModalKind::MergeConflict)
                },
            )
            .into_element(),
        ]))
}

fn safe_key(k: &str) -> String {
    k.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}
