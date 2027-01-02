use crate::state::Store;
use crate::theme as t;
use crate::types::RepoEntry;
use crate::ui_kit as k;
use crate::ui_kit::card;
use nsh_base::editor;
use nsh_core::prelude::*;

pub fn code_view(st: Store) -> View {
    let st_open = st.clone();
    let st_default = st.clone();
    let st_path = st.clone();
    let st_path_toggle = st.clone();
    let st_path_target = st.clone();

    view()
        .flex_1()
        .h_full()
        .flex_col()
        .gap(px(10.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(k::heading(
                    "代码浏览（语法高亮编辑器 · LSP 只读视图）",
                    15.0,
                ))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(crate::views::task_workspace::path_launcher_control(
                            st_path,
                            st.code_path_menu_open(),
                            move || st_path_toggle.toggle_code_path_menu(),
                            move || st_path_target.active_code_target_path(),
                            "code-",
                            44,
                        ))
                        .child(k::btn_small_loading(
                            "打开当前任务目录",
                            "加载中…",
                            st.code_loading(),
                            k::BtnKind::Secondary,
                            "btn-code-task-cwd",
                            move || {
                                st_default.open_code_root("");
                            },
                        )),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    k::labeled_text_field_inline(
                        "工程根目录",
                        st.code.code_root_input,
                        "/Users/you/Git/project",
                        "input-code-root",
                        34.0,
                    )
                    .flex_1(),
                )
                .child(k::btn_loading(
                    "打开工程",
                    "加载中…",
                    st.code_loading(),
                    k::BtnKind::Primary,
                    "btn-code-open-root",
                    move || {
                        let p = st_open.code.code_root_input.get();
                        st_open.open_code_root(&p);
                    },
                )),
        )
        .child(code_breadcrumb(st.clone()))
        .child(
            view()
                .flex_1()
                .h_full()
                .flex_row()
                .gap(px(10.0))
                .child(code_tree_pane(st.clone()))
                .child(code_file_pane(st)),
        )
}

fn code_breadcrumb(st: Store) -> View {
    let st_up = st.clone();
    let st_crumb = st.clone();
    view()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .child(k::btn_small(
            "↑ 上一级",
            k::BtnKind::Secondary,
            "btn-code-up",
            move || {
                let sub = st_up.code_subdir().get();
                if sub.is_empty() {
                    return;
                }
                let parent = sub
                    .rsplit_once('/')
                    .map(|(p, _)| p.to_string())
                    .unwrap_or_default();
                st_up.load_code_tree(&parent);
            },
        ))
        .child(
            text(move || {
                let sub = st_crumb.code_subdir().get();
                k::sh(if sub.is_empty() {
                    "/ (仓库根目录)".to_string()
                } else {
                    format!("/ {sub}")
                })
            })
            .text_size(px(12.0))
            .font_family("Menlo, monospace")
            .text_color(t::accent_soft()),
        )
}

fn code_tree_pane(st: Store) -> View {
    let st_list = st.clone();
    let st_empty = st.clone();
    card().w(px(300.0)).min_w(px(300.0)).h_full().child(
        scroll().w_full().h_full().child(
            view()
                .flex_col()
                .gap(px(2.0))
                .p(px(8.0))
                .child(when(
                    move || {
                        !st_empty.code_loading().get() && st_empty.code_entries().get().is_empty()
                    },
                    || {
                        k::empty_state(
                            "",
                            "暂无文件列表",
                            "输入工程路径并点击「打开工程」，或点击「打开当前任务目录」",
                        )
                        .into_element()
                    },
                ))
                .child(each(
                    move || st_list.code_entries().get(),
                    |e: &RepoEntry| e.path.clone(),
                    {
                        let st_row = st.clone();
                        move |item: ReadSignal<RepoEntry>, _| -> AnyElement {
                            let e = item.get();
                            let icon = if e.is_dir { "▸" } else { "≡" };
                            k::interactive_row("", {
                                let st_c = st_row.clone();
                                let e_cl = e.clone();
                                move || st_c.enter_code_entry(&e_cl)
                            })
                            .w_full()
                            .flex_row()
                            .items_center()
                            .gap(px(7.0))
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(px(7.0))
                            .hover(|s| s.bg(t::hover_tint(0.05)))
                            .child(k::text_label(
                                icon.to_string(),
                                11.0,
                                if e.is_dir {
                                    t::accent_soft()
                                } else {
                                    t::text_muted()
                                },
                            ))
                            .child(k::text_label(
                                e.name.clone(),
                                12.0,
                                if e.is_dir { t::text() } else { t::text_sec() },
                            ))
                            .into_element()
                        }
                    },
                )),
        ),
    )
}

fn code_file_pane(st: Store) -> View {
    let st_path = st.code_sel_path();
    let st_content = st.code_file_content();
    let st_lang = st.code_sel_path();
    let st_info = st.code_file_info();
    let st_err = st.code_err();
    let st_err_txt = st.code_err();

    view()
        .flex_1()
        .h_full()
        .flex_col()
        .gap(px(8.0))
        .child(
            card()
                .px(px(12.0))
                .py(px(8.0))
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text(move || {
                        let p = st_path.get();
                        k::sh(if p.is_empty() {
                            "从左侧选择文件查看代码".to_string()
                        } else {
                            p
                        })
                    })
                    .text_size(px(12.0))
                    .font_family("Menlo, monospace")
                    .text_color(t::text()),
                )
                .child(
                    text(move || k::sh(st_info.get()))
                        .text_size(px(11.0))
                        .text_color(t::text_muted()),
                ),
        )
        .child(
            card()
                .flex_1()
                .h_full()
                .overflow_hidden()
                .child(when(
                    move || !st_err.get().is_empty(),
                    move || {
                        k::text_label_dyn(move || k::sh(st_err_txt.get()), 12.0, t::bad())
                            .into_element()
                    },
                ))
                .child(
                    editor()
                        .w_full()
                        .h_full()
                        .value(move || k::some_sh(st_content.get()))
                        .language(move || {
                            k::some_sh(crate::views::diff_panel::language_for_path(&st_lang.get()))
                        })
                        .read_only(true)
                        .line_numbers(true)
                        .soft_wrap(false)
                        .font_size(px(12.0))
                        .line_height(px(18.0))
                        .test_id("code-file-editor"),
                ),
        )
}
