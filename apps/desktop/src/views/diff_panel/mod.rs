use crate::ui_kit::{Metric, Paint};
mod toolbar;
use crate::state::{DesktopIntent, DiffTarget, Store};

use crate::types::DiffFileEntry;
use crate::ui_kit as k;
use crate::ui_kit::card;
use nsh_base::{DiffHunk, DiffLayout, DiffView, DiffViewApi, diff_view};
use nsh_core::prelude::*;
use std::sync::Arc;
use workstation_desktop_core::{build_single_hunk_patch, format_hunk_header};

mod file_list;
mod hunk_actions;
mod review_drawer;

use file_list::{apply_feedback_banner, file_row};
use hunk_actions::{discard_confirm_modal, hunk_action_bar, resolve_hunk_file};
use review_drawer::review_drawer;

pub(crate) fn select_diff_file_from_arc(
    files: &Arc<Vec<Arc<DiffFileEntry>>>,
    sel: usize,
) -> Option<Arc<DiffFileEntry>> {
    if files.is_empty() {
        return None;
    }
    let i = sel.min(files.len().saturating_sub(1));
    files.get(i).cloned()
}

pub(crate) fn selected_diff_file(
    files_sig: ReadSignal<Arc<Vec<Arc<DiffFileEntry>>>>,
    sel_sig: ReadSignal<usize>,
) -> Option<Arc<DiffFileEntry>> {
    let files = files_sig.get();
    select_diff_file_from_arc(&files, sel_sig.get())
}

#[allow(clippy::too_many_arguments)]
pub fn diff_panel(
    files_sig: ReadSignal<Arc<Vec<Arc<DiffFileEntry>>>>,
    patch_sig: ReadSignal<Arc<String>>,
    summary_sig: ReadSignal<String>,
    sel_sig: ReadSignal<usize>,
    all_sig: ReadSignal<bool>,
    layout_sig: ReadSignal<String>,
    loading_sig: ReadSignal<bool>,
    error_sig: ReadSignal<String>,
    target: DiffTarget,
    empty_title: &str,
    empty_subtitle: &str,
    on_refresh: impl Fn() + 'static,
    on_open_window: Option<fn(Store)>,
    st: Store,
    id_prefix: &str,
    interactive: bool,
) -> View {
    let cref = component_ref::<DiffView>();
    let on_refresh = std::rc::Rc::new(on_refresh);
    let file_list_open = k::DisclosureState::new(true);

    let prefix = id_prefix.to_string();
    let toolbar = toolbar::Toolbar {
        files_sig,
        summary_sig,
        sel_sig,
        all_sig,
        layout_sig,
        loading_sig,
        target,
        on_refresh: on_refresh.clone(),
        on_open_window,
        st: st.clone(),
        prefix: prefix.clone(),
        interactive,
        cref,
        file_list_open,
    }
    .render();
    let st_rows = st.clone();
    let st_all_row = st.clone();
    let prefix_rows = prefix.clone();
    let file_list = scroll().w_full().h_full().child(
        view()
            .flex_col()
            .gap(Metric::InsetCompact.points())
            .p(k::Space::Sm.to_points())
            .child(
                k::interactive_row("", move || {
                    st_all_row.dispatch(DesktopIntent::SetDiffShowAll {
                        target,
                        show_all: true,
                    });
                })
                .w_full()
                .px(k::Space::Md.to_points())
                .py(k::Space::Sm.to_points())
                .rounded(Metric::CornerControl.points())
                .selected(move || all_sig.get())
                .bg(move || {
                    if all_sig.get() {
                        Paint::ActiveSegment.color()
                    } else {
                        Paint::Transparent.color()
                    }
                })
                .child(k::text_label(
                    "全部改动 (Patch)",
                    11.8,
                    Paint::Secondary.color(),
                )),
            )
            .child(each(
                move || files_sig.get().as_ref().clone(),
                |f: &Arc<DiffFileEntry>| f.path.clone(),
                move |item: ReadSignal<Arc<DiffFileEntry>>, idx: ReadSignal<usize>| -> AnyElement {
                    file_row(
                        item,
                        idx,
                        sel_sig,
                        all_sig,
                        target,
                        st_rows.clone(),
                        &prefix_rows,
                        interactive,
                    )
                    .into_element()
                },
            )),
    );

    let list_width = if interactive {
        Metric::WidthInteractiveRail
    } else {
        Metric::WidthReadOnlyRail
    };
    let st_hunk_outer = st.clone();
    let prefix_hunk_outer = prefix.clone();
    let st_drawer_open = st.clone();
    let st_drawer = st.clone();
    let prefix_drawer = prefix.clone();
    let prefix_list = prefix.clone();
    let prefix_load = prefix.clone();
    let prefix_err = prefix.clone();
    let empty_title_s = empty_title.to_string();
    let empty_subtitle_s = empty_subtitle.to_string();
    let on_refresh_err = on_refresh.clone();
    let file_list_slot = std::rc::Rc::new(std::cell::RefCell::new(Some(file_list)));

    let diff_card_body = view()
        .flex_1()
        .w_full()
        .h_full()
        .flex_col()
        .child(when(
            move || loading_sig.get(),
            move || {
                k::loading_state("正在加载文件差异…", &format!("{prefix_load}diff-loading"))
                    .into_element()
            },
        ))
        .child(when(
            move || !loading_sig.get() && !error_sig.get().is_empty(),
            move || {
                let cb = on_refresh_err.clone();
                k::error_state(
                    "加载差异失败",
                    error_sig.get(),
                    "重试",
                    &format!("{prefix_err}btn-retry-diff"),
                    move || cb(),
                )
                .into_element()
            },
        ))
        .child(when(
            move || !loading_sig.get() && error_sig.get().is_empty() && files_sig.get().is_empty(),
            move || k::empty_state("", &empty_title_s, &empty_subtitle_s).into_element(),
        ))
        .child(when(
            move || !loading_sig.get() && error_sig.get().is_empty() && !files_sig.get().is_empty(),
            move || {
                let old_c = move || -> Option<SharedString> {
                    if all_sig.get() {
                        return None;
                    }
                    selected_diff_file(files_sig, sel_sig).map(|f| k::sh(f.old_content.as_str()))
                };
                let new_c = move || -> Option<SharedString> {
                    if all_sig.get() {
                        return None;
                    }
                    selected_diff_file(files_sig, sel_sig).map(|f| k::sh(f.new_content.as_str()))
                };
                let patch_c = move || -> Option<SharedString> {
                    if all_sig.get() {
                        k::some_sh(patch_sig.get().as_str())
                    } else {
                        None
                    }
                };
                let lang_c = move || -> Option<SharedString> {
                    if all_sig.get() {
                        return None;
                    }
                    selected_diff_file(files_sig, sel_sig)
                        .map(|f| k::sh(language_for_path(&f.path)))
                };
                let layout_c = move || {
                    if layout_sig.get() == "unified" {
                        DiffLayout::Unified
                    } else {
                        DiffLayout::Split
                    }
                };
                let dv = diff_view()
                    .w_full()
                    .h_full()
                    .old_value(old_c)
                    .new_value(new_c)
                    .patch(patch_c)
                    .language(lang_c)
                    .layout(layout_c)
                    .component_ref(&cref)
                    .when(interactive, |d| {
                        let st_hunk = st_hunk_outer.clone();
                        let prefix_hunk = prefix_hunk_outer.clone();
                        let cref_hunk = cref;
                        d.render_hunk_actions(move |hunk: &DiffHunk| {
                            let hunk = *hunk;
                            let Some(f) = resolve_hunk_file(
                                files_sig, sel_sig, all_sig, cref_hunk, hunk.file,
                            ) else {
                                return view().into_element();
                            };
                            let header = format_hunk_header(
                                hunk.old_start,
                                hunk.old_lines,
                                hunk.new_start,
                                hunk.new_lines,
                            );
                            let Some(patch) = build_single_hunk_patch(
                                &f.path,
                                &f.old_content,
                                &f.new_content,
                                hunk.old_start,
                                hunk.old_lines,
                                hunk.new_start,
                                hunk.new_lines,
                                3,
                            ) else {
                                return view().into_element();
                            };
                            hunk_action_bar(
                                &f,
                                hunk.index,
                                header,
                                patch,
                                st_hunk.clone(),
                                &prefix_hunk,
                            )
                            .into_element()
                        })
                    })
                    .test_id("nsh-diff-view");

                scroll()
                    .horizontal()
                    .flex_1()
                    .w_full()
                    .h_full()
                    .child(
                        view()
                            .min_w(Metric::WidthWorkspace.points())
                            .w_full()
                            .h_full()
                            .child(dv),
                    )
                    .into_element()
            },
        ));

    let st_list = st.clone();
    let st_fb_cond = st.clone();
    let st_fb_body = st.clone();
    let prefix_fb = prefix.clone();
    let mut root = view()
        .relative()
        .flex_1()
        .h_full()
        .flex_col()
        .gap(Metric::InsetField.points())
        .child(toolbar)
        .child(when(
            move || interactive && st_fb_cond.diff_apply_feedback().get().is_some(),
            move || apply_feedback_banner(st_fb_body.clone(), &prefix_fb).into_element(),
        ))
        .child(
            view()
                .flex_1()
                .h_full()
                .flex_row()
                .gap(Metric::InsetField.points())
                .child(when(
                    move || file_list_open.is_open(),
                    move || {
                        let st_rows2 = st_list.clone();
                        let st_all_row2 = st_list.clone();
                        let prefix_rows2 = prefix_list.clone();
                        let fl = file_list_slot.borrow_mut().take().unwrap_or_else(|| {
                            scroll().w_full().h_full().child(
                                view()
                                    .flex_col()
                                    .gap(Metric::InsetCompact.points())
                                    .p(k::Space::Sm.to_points())
                                    .child(
                                        k::interactive_row("", move || {
                                            st_all_row2.dispatch(DesktopIntent::SetDiffShowAll {
                                                target,
                                                show_all: true,
                                            });
                                        })
                                            .w_full()
                                            .px(k::Space::Md.to_points())
                                            .py(k::Space::Sm.to_points())
                                            .rounded(Metric::CornerControl.points())
                                            .selected(move || all_sig.get())
                                            .bg(move || {
                                                if all_sig.get() {
                                                    Paint::ActiveSegment.color()
                                                } else {
                                                    Paint::Transparent.color()
                                                }
                                            })
                                            .child(k::text_label(
                                                "全部改动 (Patch)",
                                                11.8,
                                                Paint::Secondary.color(),
                                            )),
                                    )
                                    .child(each(
                                        move || files_sig.get().as_ref().clone(),
                                        |f: &Arc<DiffFileEntry>| f.path.clone(),
                                        move |item: ReadSignal<Arc<DiffFileEntry>>,
                                              idx: ReadSignal<usize>|
                                              -> AnyElement {
                                            file_row(
                                                item,
                                                idx,
                                                sel_sig,
                                                all_sig,
                                                target,
                                                st_rows2.clone(),
                                                &prefix_rows2,
                                                interactive,
                                            )
                                            .into_element()
                                        },
                                    )),
                            )
                        });
                        card()
                            .w(list_width.points())
                            .min_w(list_width.points())
                            .h_full()
                            .overflow_hidden()
                            .test_id(&format!("{prefix_list}diff-file-list"))
                            .child(fl)
                            .into_element()
                    },
                ))
                .child(
                    card()
                        .flex_1()
                        .min_w(k::Space::None.to_points())
                        .h_full()
                        .overflow_hidden()
                        .child(diff_card_body),
                )
                .when(interactive, move |v| {
                    v.child(when(
                        move || st_drawer_open.diff_review_open().get(),
                        move || {
                            review_drawer(
                                st_drawer.clone(),
                                files_sig,
                                sel_sig,
                                all_sig,
                                &prefix_drawer,
                            )
                            .into_element()
                        },
                    ))
                }),
        );

    if interactive {
        root = root.child(discard_confirm_modal(st, &prefix));
    }
    root
}

pub fn language_for_path(path: &str) -> String {
    match path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_lowercase()
        .as_str()
    {
        "rs" => "rust",
        "go" => "go",
        "ts" | "tsx" => "typescript",
        "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "py" => "python",
        "swift" => "swift",
        "kt" | "kts" => "kotlin",
        "java" => "java",
        "c" | "h" => "c",
        "cpp" | "cc" | "cxx" | "hpp" => "cpp",
        "m" | "mm" => "objective-c",
        "sh" | "bash" | "zsh" => "bash",
        "json" => "json",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "md" | "markdown" => "markdown",
        "html" => "html",
        "css" | "scss" => "css",
        "sql" => "sql",
        "xml" => "xml",
        "rb" => "ruby",
        "lua" => "lua",
        _ => "text",
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_diff_file_shares_arc_without_cloning_unselected_buffers() {
        let mut raw_files = Vec::new();
        for i in 0..50 {
            raw_files.push(Arc::new(DiffFileEntry {
                path: format!("src/module_{i}.rs"),
                old_path: None,
                old_content: "a".repeat(8192),
                new_content: "b".repeat(8192),
                additions: i as i64,
                deletions: 1,
                status: "modified".to_string(),
                staged: false,
                unstaged: true,
            }));
        }
        let shared = Arc::new(raw_files);

        for target in [0usize, 25, 49, 12] {
            let picked = select_diff_file_from_arc(&shared, target).expect("selected file");
            assert!(
                Arc::ptr_eq(&picked, &shared[target]),
                "selected file must share exact Arc allocation without cloning"
            );
            for (idx, entry) in shared.iter().enumerate() {
                if idx != target {
                    assert_eq!(
                        Arc::strong_count(entry),
                        1,
                        "unselected file #{idx} must never be cloned on selection"
                    );
                }
            }
        }
    }
}
