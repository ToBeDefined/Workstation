use super::*;

pub(crate) fn path_launcher_control(
    st: Store,
    open_sig: ReadSignal<bool>,
    on_toggle: impl Fn() + 'static,
    target_path: impl Fn() -> String + 'static,
    id_prefix: &str,
    max_chars: usize,
) -> View {
    let target_rc = std::rc::Rc::new(target_path);
    let target_pill = target_rc.clone();
    let target_ed = target_rc.clone();
    let target_finder = target_rc.clone();
    let target_copy = target_rc.clone();

    let st_ed_list = st.clone();
    let st_ed_has = st.clone();
    let st_ed_click = st.clone();
    let st_finder = st.clone();
    let st_copy = st.clone();
    let prefix = id_prefix.to_string();
    let prefix_menu = prefix.clone();

    view()
        .relative()
        .flex_col()
        .gap(k::Space::Xs.to_points())
        .child(
            k::interactive_row(&format!("{prefix}btn-path-menu"), on_toggle)
                .flex_row()
                .items_center()
                .gap(k::Space::Sm.to_points())
                .px(k::Space::Md.to_points())
                .py(Metric::InsetCompactPlus.points())
                .rounded(Metric::CornerButton.points())
                .bg(Paint::Recessed.color())
                .border(Metric::StrokeOutline.points())
                .border_color(Paint::Outline.color())
                .hover(|s| s.bg(Paint::HoverStrong.color()))
                .child(
                    text(move || {
                        let raw = target_pill();
                        let display = if raw.trim().is_empty() {
                            "未选择目录".to_string()
                        } else {
                            crate::timeline::truncate_chars(&raw, max_chars)
                        };
                        k::sh(format!("📁 {display} ▾"))
                    })
                    .text_size(Metric::TypeCaption.points())
                    .font_family("SF Mono, Menlo, monospace")
                    .text_color(Paint::Secondary.color())
                    .number_of_lines(1),
                ),
        )
        .child(when(
            move || open_sig.get(),
            move || {
                let st_el = st_ed_list.clone();
                let st_eh = st_ed_has.clone();
                let st_ec = st_ed_click.clone();
                let st_f = st_finder.clone();
                let st_c = st_copy.clone();
                let t_ed = target_ed.clone();
                let t_f = target_finder.clone();
                let t_c = target_copy.clone();
                let p_ed = prefix_menu.clone();
                let p_f = prefix_menu.clone();
                let p_c = prefix_menu.clone();

                view()
                    .w(Metric::WidthCompactRail.points())
                    .flex_col()
                    .gap(k::Space::Xxs.to_points())
                    .p(Metric::InsetDense.points())
                    .rounded(Metric::CornerPanel.points())
                    .bg(Paint::Dialog.color())
                    .border(Metric::StrokeOutline.points())
                    .border_color(Paint::DialogEdge.color())
                    .test_id(&format!("{prefix_menu}path-menu-popover"))
                    .child(each(
                        move || st_el.detected_editors().get(),
                        |ed: &crate::editor::DetectedEditor| ed.id.to_string(),
                        move |item: ReadSignal<crate::editor::DetectedEditor>, _| -> AnyElement {
                            let ed = item.get();
                            let ed_id = ed.id;
                            let ed_name = ed.name;
                            let st_click = st_ec.clone();
                            let t_click = t_ed.clone();
                            k::interactive_row(&format!("{p_ed}menu-open-{ed_id}"), move || {
                                let p = t_click();
                                st_click.open_path_in_editor(ed_id, &p);
                            })
                            .w_full()
                            .flex_row()
                            .items_center()
                            .gap(Metric::InsetRowPlus.points())
                            .px(k::Space::Md.to_points())
                            .py(Metric::InsetDensePlus.points())
                            .rounded(Metric::CornerCompact.points())
                            .hover(|s| s.bg(Paint::HoverStrong.color()))
                            .child(k::text_label(
                                format!("Open in {ed_name}"),
                                11.8,
                                Paint::Body.color(),
                            ))
                            .into_element()
                        },
                    ))
                    .child(when(
                        move || !st_eh.detected_editors().get().is_empty(),
                        || {
                            view()
                                .w_full()
                                .h(Metric::HeightDivider.points())
                                .my(k::Space::Xxs.to_points())
                                .bg(Paint::Divider.color())
                                .into_element()
                        },
                    ))
                    .child(
                        k::interactive_row(&format!("{p_f}menu-reveal-finder"), move || {
                            let p = t_f();
                            st_f.reveal_path_in_finder(&p);
                        })
                        .w_full()
                        .flex_row()
                        .items_center()
                        .gap(Metric::InsetRowPlus.points())
                        .px(k::Space::Md.to_points())
                        .py(Metric::InsetDensePlus.points())
                        .rounded(Metric::CornerCompact.points())
                        .hover(|s| s.bg(Paint::HoverStrong.color()))
                        .child(k::text_label(
                            "Reveal in Finder",
                            11.8,
                            Paint::Body.color(),
                        )),
                    )
                    .child(
                        k::interactive_row(&format!("{p_c}menu-copy-path"), move || {
                            let p = t_c();
                            st_c.copy_path_to_clipboard(&p);
                        })
                        .w_full()
                        .flex_row()
                        .items_center()
                        .gap(Metric::InsetRowPlus.points())
                        .px(k::Space::Md.to_points())
                        .py(Metric::InsetDensePlus.points())
                        .rounded(Metric::CornerCompact.points())
                        .hover(|s| s.bg(Paint::HoverStrong.color()))
                        .child(k::text_label(
                            "Copy Path",
                            11.8,
                            Paint::Body.color(),
                        )),
                    )
                    .into_element()
            },
        ))
}
