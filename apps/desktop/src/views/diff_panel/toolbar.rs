use super::*;

pub(super) struct Toolbar {
    pub files_sig: ReadSignal<Arc<Vec<Arc<DiffFileEntry>>>>,
    pub summary_sig: ReadSignal<String>,
    pub sel_sig: ReadSignal<usize>,
    pub all_sig: ReadSignal<bool>,
    pub layout_sig: ReadSignal<String>,
    pub loading_sig: ReadSignal<bool>,
    pub target: DiffTarget,
    pub on_refresh: std::rc::Rc<dyn Fn()>,
    pub on_open_window: Option<fn(Store)>,
    pub st: Store,
    pub prefix: String,
    pub interactive: bool,
    pub cref: ComponentRef<DiffView>,
    pub file_list_open: k::DisclosureState,
}
impl Toolbar {
    pub(super) fn render(self) -> View {
        let Self {
            files_sig,
            summary_sig,
            sel_sig,
            all_sig,
            layout_sig,
            loading_sig,
            target,
            on_refresh,
            on_open_window,
            st,
            prefix,
            interactive,
            cref,
            file_list_open,
        } = self;
        let cref_exp = cref;
        let cref_col = cref;
        let mut right_tools: Vec<AnyElement> = Vec::new();

        right_tools.push(
            k::toggle_btn(
                move || {
                    if file_list_open.is_open() {
                        "隐藏文件"
                    } else {
                        "显示文件"
                    }
                },
                move || file_list_open.is_open(),
                &format!("{prefix}btn-toggle-diff-files"),
                move || file_list_open.toggle(),
            )
            .into_element(),
        );

        if interactive {
            let st_stage = st.clone();
            let st_stage_op = st.clone();
            let p_stage = prefix.clone();
            right_tools.push(
                when(
                    move || {
                        selected_diff_file(files_sig, sel_sig)
                            .map(|f| !f.staged || f.unstaged)
                            .unwrap_or(false)
                    },
                    move || {
                        let st_c = st_stage.clone();
                        let st_op = st_stage_op.clone();
                        k::async_action_button_small(
                            "暂存",
                            Some("暂存中…"),
                            move || st_op.diff_mutating().get(),
                            k::BtnKind::Ok,
                            &format!("{p_stage}btn-stage-file"),
                            move || {
                                if let Some(f) = selected_diff_file(files_sig, sel_sig) {
                                    st_c.stage_diff_file(&f.path);
                                }
                            },
                        )
                        .into_element()
                    },
                )
                .into_element(),
            );

            let st_unstage = st.clone();
            let st_unstage_op = st.clone();
            let p_unstage = prefix.clone();
            right_tools.push(
                when(
                    move || {
                        selected_diff_file(files_sig, sel_sig)
                            .map(|f| f.staged)
                            .unwrap_or(false)
                    },
                    move || {
                        let st_c = st_unstage.clone();
                        let st_op = st_unstage_op.clone();
                        k::async_action_button_small(
                            "取消暂存",
                            Some("处理中…"),
                            move || st_op.diff_mutating().get(),
                            k::BtnKind::Secondary,
                            &format!("{p_unstage}btn-unstage-file"),
                            move || {
                                if let Some(f) = selected_diff_file(files_sig, sel_sig) {
                                    st_c.unstage_diff_file(&f.path);
                                }
                            },
                        )
                        .into_element()
                    },
                )
                .into_element(),
            );

            let st_disc = st.clone();
            let st_disc_op = st.clone();
            let p_disc = prefix.clone();
            right_tools.push(
                when(
                    move || selected_diff_file(files_sig, sel_sig).is_some(),
                    move || {
                        let st_c = st_disc.clone();
                        let st_op = st_disc_op.clone();
                        k::async_action_button_small(
                            "丢弃",
                            Some("处理中…"),
                            move || st_op.diff_mutating().get(),
                            k::BtnKind::Danger,
                            &format!("{p_disc}btn-discard-file"),
                            move || {
                                if let Some(f) = selected_diff_file(files_sig, sel_sig) {
                                    let untracked = f.status == "added" && !f.staged;
                                    st_c.request_discard_diff_file(&f.path, untracked);
                                }
                            },
                        )
                        .into_element()
                    },
                )
                .into_element(),
            );

            let st_rev_lbl = st.clone();
            let st_rev_act = st.clone();
            let st_rev_tog = st.clone();
            right_tools.push(
                k::toggle_btn(
                    move || {
                        let n = st_rev_lbl.diff_review_queue().get().len();
                        if n == 0 {
                            k::sh("评审批注")
                        } else {
                            k::sh(format!("评审批注 ({n})"))
                        }
                    },
                    move || st_rev_act.diff_review_open().get(),
                    &format!("{prefix}btn-toggle-review"),
                    move || st_rev_tog.toggle_diff_review(),
                )
                .into_element(),
            );

            let st_apply_vis = st.clone();
            let st_apply_act = st.clone();
            let p_apply = prefix.clone();
            right_tools.push(
                when(
                    move || st_apply_vis.is_active_task_worktree(),
                    move || {
                        let st_c = st_apply_act.clone();
                        k::btn_small_loading(
                            "Apply to Local",
                            "Applying…",
                            st_c.diff_apply_busy(),
                            k::BtnKind::Secondary,
                            &format!("{p_apply}btn-apply-to-local"),
                            move || st_c.apply_worktree_to_base(),
                        )
                        .into_element()
                    },
                )
                .into_element(),
            );

            let st_deliver_cond = st.clone();
            let st_deliver = st.clone();
            let p_deliver = prefix.clone();
            right_tools.push(
                when(
                    move || {
                        st_deliver_cond.supports_feature(
                            workstation_desktop_core::DesktopFeature::GitopsDeliver,
                        )
                    },
                    move || {
                        let st_d = st_deliver.clone();
                        k::btn_small(
                            "提交 & Draft PR/MR",
                            k::BtnKind::Primary,
                            &format!("{p_deliver}btn-open-deliver-modal"),
                            move || st_d.open_draft_pr_modal_from_local(),
                        )
                        .into_element()
                    },
                )
                .into_element(),
            );
        }

        let st_single = st.clone();
        let st_all = st.clone();
        let st_split = st.clone();
        let st_uni = st.clone();
        right_tools.extend([
            k::toggle_btn(
                "单文件",
                move || !all_sig.get(),
                &format!("{prefix}diff-single"),
                move || {
                    st_single.dispatch(DesktopIntent::SetDiffShowAll {
                        target,
                        show_all: false,
                    });
                },
            )
            .into_element(),
            k::toggle_btn(
                "全量 Patch",
                move || all_sig.get(),
                &format!("{prefix}diff-all"),
                move || {
                    st_all.dispatch(DesktopIntent::SetDiffShowAll {
                        target,
                        show_all: true,
                    });
                },
            )
            .into_element(),
            k::toggle_btn(
                "Split",
                move || layout_sig.get() == "split",
                &format!("{prefix}diff-split"),
                move || {
                    st_split.dispatch(DesktopIntent::SetDiffLayout {
                        target,
                        layout: "split".to_string(),
                    });
                },
            )
            .into_element(),
            k::toggle_btn(
                "Unified",
                move || layout_sig.get() == "unified",
                &format!("{prefix}diff-unified"),
                move || {
                    st_uni.dispatch(DesktopIntent::SetDiffLayout {
                        target,
                        layout: "unified".to_string(),
                    });
                },
            )
            .into_element(),
            k::btn_small(
                "展开全部",
                k::BtnKind::Ghost,
                &format!("{prefix}diff-expand-all"),
                move || {
                    if let Some(api) = cref_exp.api::<DiffViewApi>() {
                        api.expand_all();
                    }
                },
            )
            .into_element(),
            k::btn_small(
                "折叠全部",
                k::BtnKind::Ghost,
                &format!("{prefix}diff-collapse-all"),
                move || {
                    if let Some(api) = cref_col.api::<DiffViewApi>() {
                        api.collapse_all();
                    }
                },
            )
            .into_element(),
        ]);

        {
            let cb = on_refresh.clone();
            right_tools.push(
                k::btn_small_loading(
                    "刷新",
                    "刷新中…",
                    loading_sig,
                    k::BtnKind::Secondary,
                    &format!("{prefix}btn-refresh-diff"),
                    move || {
                        cb();
                    },
                )
                .into_element(),
            );
        }
        if let Some(win_fn) = on_open_window {
            let st_w = st.clone();
            right_tools.push(
                k::btn_small(
                    "独立窗口 ↗",
                    k::BtnKind::Secondary,
                    &format!("{prefix}btn-diff-window"),
                    move || {
                        win_fn(st_w.clone());
                    },
                )
                .into_element(),
            );
        }

        card()
            .rounded(Metric::CornerCard.points())
            .px(k::Space::Lg.to_points())
            .py(k::Space::Md.to_points())
            .flex_row()
            .items_center()
            .justify_between()
            .gap(Metric::InsetField.points())
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(Metric::InsetField.points())
                    .flex_shrink(1.0)
                    .child(
                        text(move || k::sh(format!("{} 个文件", files_sig.get().len())))
                            .text_size(Metric::TypeControl.points())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(Paint::Body.color())
                            .flex_none(),
                    )
                    .child(
                        text(move || k::sh(summary_sig.get()))
                            .text_size(Metric::TypeCaption.points())
                            .text_color(Paint::Hint.color())
                            .number_of_lines(1),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(Metric::InsetDense.points())
                    .children(right_tools),
            )
    }
}
