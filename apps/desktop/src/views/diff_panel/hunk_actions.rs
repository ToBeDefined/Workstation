use super::file_list::row_action_btn;
use super::selected_diff_file;
use crate::state::Store;
use crate::theme as t;
use crate::types::DiffFileEntry;
use crate::ui_kit as k;
use nsh_base::{DiffView, DiffViewApi};
use nsh_core::prelude::*;
use std::sync::Arc;

pub(super) fn resolve_hunk_file(
    files_sig: ReadSignal<Arc<Vec<Arc<DiffFileEntry>>>>,
    sel_sig: ReadSignal<usize>,
    all_sig: ReadSignal<bool>,
    cref: ComponentRef<DiffView>,
    file_index: u32,
) -> Option<Arc<DiffFileEntry>> {
    if !all_sig.get() {
        return selected_diff_file(files_sig, sel_sig);
    }
    let patch_files = cref.api::<DiffViewApi>()?.files();
    let target_path = patch_files.get(file_index as usize)?.path.as_str();
    let files = files_sig.get();
    files.iter().find(|f| f.path == target_path).cloned()
}

pub(super) fn hunk_action_bar(
    file: &DiffFileEntry,
    hunk_index: u32,
    header: String,
    patch: String,
    st: Store,
    prefix: &str,
) -> View {
    let mut bar = view()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .px(px(5.0))
        .py(px(2.0))
        .rounded(px(6.0))
        .bg(t::seg_active())
        .border_1()
        .border_color(t::border())
        .test_id(&format!("{prefix}hunk-actions-{hunk_index}"));

    if !file.staged || file.unstaged {
        let st_s = st.clone();
        let st_op = st.clone();
        let path_s = file.path.clone();
        let patch_s = patch.clone();
        bar = bar.child(
            row_action_btn(
                "暂存块",
                "ok",
                &format!("{prefix}hunk-stage-{hunk_index}"),
                move || st_s.stage_diff_hunk(&path_s, &patch_s),
            )
            .opacity(move || {
                if st_op.diff_mutating().get() {
                    0.45_f32
                } else {
                    1.0_f32
                }
            }),
        );
    }

    if file.staged {
        let st_u = st.clone();
        let st_op = st.clone();
        let path_u = file.path.clone();
        let patch_u = patch.clone();
        bar = bar.child(
            row_action_btn(
                "取消暂存块",
                "muted",
                &format!("{prefix}hunk-unstage-{hunk_index}"),
                move || st_u.unstage_diff_hunk(&path_u, &patch_u),
            )
            .opacity(move || {
                if st_op.diff_mutating().get() {
                    0.45_f32
                } else {
                    1.0_f32
                }
            }),
        );
    }

    let st_d = st.clone();
    let st_op = st;
    let path_d = file.path.clone();
    bar = bar.child(
        row_action_btn(
            "丢弃块",
            "bad",
            &format!("{prefix}hunk-discard-{hunk_index}"),
            move || st_d.request_discard_diff_hunk(&path_d, &header, &patch),
        )
        .opacity(move || {
            if st_op.diff_mutating().get() {
                0.45_f32
            } else {
                1.0_f32
            }
        }),
    );

    bar
}
pub(super) fn discard_confirm_modal(st: Store, prefix: &str) -> AnyElement {
    let st_open = st.clone();
    let st_dismiss = st.clone();
    let st_body = st.clone();
    let prefix_s = prefix.to_string();
    k::modal_card(
        move || !st_open.diff_discard_target().get().is_empty(),
        &format!("{prefix_s}discard-confirm-modal"),
        440.0,
        280.0,
        move || st_dismiss.cancel_discard_diff_file(),
        move || {
            let st_path = st_body.clone();
            let st_hdr_vis = st_body.clone();
            let st_hdr = st_body.clone();
            let st_untr = st_body.clone();
            let st_is_hunk = st_body.clone();
            let st_cancel = st_body.clone();
            let st_cancel_x = st_body.clone();
            let st_confirm = st_body.clone();
            let p_x = prefix_s.clone();
            let p_c = prefix_s.clone();
            let p_ok = prefix_s.clone();
            let is_hunk = !st_body.diff_discard_hunk_header().get().is_empty();
            let modal_title = if is_hunk {
                "确认丢弃代码块改动"
            } else {
                "确认丢弃文件改动"
            };
            let modal_subtitle = if is_hunk {
                "此操作将仅撤销该代码块在工作区的未提交修改，且不可恢复"
            } else {
                "此操作将撤销未提交的工作区修改，且不可恢复"
            };
            view()
                .flex_col()
                .child(k::modal_header(
                    modal_title,
                    modal_subtitle,
                    move || st_cancel_x.cancel_discard_diff_file(),
                    &format!("{p_x}btn-discard-close"),
                ))
                .child(
                    view()
                        .flex_col()
                        .gap(px(10.0))
                        .px(px(22.0))
                        .py(px(16.0))
                        .child(
                            k::well()
                                .px(px(10.0))
                                .py(px(8.0))
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    text(move || k::sh(st_path.diff_discard_target().get()))
                                        .text_size(px(12.0))
                                        .font_family("SF Mono, Menlo, monospace")
                                        .text_color(t::text()),
                                )
                                .child(when(
                                    move || {
                                        !st_hdr_vis.diff_discard_hunk_header().get().is_empty()
                                    },
                                    move || {
                                        let st_h = st_hdr.clone();
                                        text(move || {
                                            k::sh(st_h.diff_discard_hunk_header().get())
                                        })
                                        .text_size(px(11.0))
                                        .font_family("SF Mono, Menlo, monospace")
                                        .text_color(t::accent_soft())
                                        .into_element()
                                    },
                                )),
                        )
                        .child(k::text_label_dyn(
                            move || {
                                if !st_is_hunk.diff_discard_hunk_header().get().is_empty() {
                                    k::sh("确认后将仅撤销该代码块在工作区的修改，同文件其他代码块不受影响。")
                                } else if st_untr.diff_discard_untracked().get() {
                                    k::sh("该文件为未跟踪新文件，确认后将从磁盘永久删除。")
                                } else {
                                    k::sh("确认后将恢复为 HEAD 版本内容，未提交改动将丢失。")
                                }
                            },
                            12.0,
                            t::text_sec(),
                        ))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_end()
                                .gap(px(8.0))
                                .pt(px(4.0))
                                .child(k::btn_small(
                                    "取消",
                                    k::BtnKind::Secondary,
                                    &format!("{p_c}btn-discard-cancel"),
                                    move || st_cancel.cancel_discard_diff_file(),
                                ))
                                .child(k::btn_small(
                                    "确认丢弃",
                                    k::BtnKind::Danger,
                                    &format!("{p_ok}btn-discard-confirm"),
                                    move || st_confirm.confirm_discard_diff_file(),
                                )),
                        ),
                )
                .into_element()
        },
    )
}
