use crate::ui_kit::{Metric, Paint};
mod templates;
use templates::launch_modal;
use templates::publish_modal;
use templates::save_as_modal;
mod confirm;
use confirm::apply_confirm_modal;
use confirm::cancel_live_node_modal;
use confirm::discard_modal;
use confirm::remove_node_modal;
mod merge;
use crate::state::Store;
use crate::state::studio_bridge::StudioTextInput;
use merge::merge_conflict_modal;

use crate::ui_copy;
use crate::ui_kit as k;
use nsh_core::prelude::*;
use workstation_desktop_core::ModalKind;
use workstation_domain::MergeResolution;

pub fn studio_modals(st: Store) -> Vec<AnyElement> {
    studio_modals_for_window(st, "main")
}

pub fn studio_modals_for_window(st: Store, window_id: &str) -> Vec<AnyElement> {
    let win = window_id.to_string();
    vec![
        save_as_modal(st.clone(), win.clone()),
        publish_modal(st.clone(), win.clone()),
        launch_modal(st.clone(), win.clone()),
        apply_confirm_modal(st.clone(), win.clone()),
        remove_node_modal(st.clone(), win.clone()),
        cancel_live_node_modal(st.clone(), win.clone()),
        discard_modal(st.clone(), win.clone()),
        merge_conflict_modal(st, win),
    ]
}

fn footer_row(children: Vec<AnyElement>) -> View {
    view()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(k::Space::Md.to_points())
        .px(k::Space::Xxl.to_points())
        .py(Metric::InsetSection.points())
        .border_t(Metric::StrokeOutline.points())
        .border_color(Paint::Divider.color())
        .children(children)
}

pub fn composer_workflow_tpl_picker(st: Store) -> View {
    let s = st.wf_studio.clone();
    let chips = each(
        {
            let sig = s.templates;
            move || sig.get().into_iter().take(8).collect::<Vec<_>>()
        },
        |t: &crate::types::WorkflowTemplateSummary| t.id.clone(),
        {
            let cb = st.clone();
            move |item: ReadSignal<crate::types::WorkflowTemplateSummary>, _| -> AnyElement {
                let t = item.get();
                let tid = t.id.clone();
                let tid_cmp = t.id.clone();
                let name = if t.name.chars().count() > 8 {
                    format!("{}…", t.name.chars().take(8).collect::<String>())
                } else {
                    t.name.clone()
                };
                let sig_choice = cb.launch_tpl_choice();
                let tid_sel = t.id.clone();
                let tid_press = tid.clone();
                k::interactive_row(&format!("studio-composer-tpl-{}", tid), {
                    let c = cb.clone();
                    move || c.studio_pick_composer_tpl(&tid_press)
                })
                .px(k::Space::Md.to_points())
                .py(k::Space::Xs.to_points())
                .rounded(Metric::CornerButton.points())
                .border(Metric::StrokeOutline.points())
                .selected(move || sig_choice.get() == tid_sel)
                .bg(move || {
                    if sig_choice.get() == tid_cmp {
                        Paint::Action.color().opacity(0.2)
                    } else {
                        Paint::Panel.color()
                    }
                })
                .border_color(move || {
                    if sig_choice.get() == t.id {
                        Paint::Action.color()
                    } else {
                        Paint::Outline.color()
                    }
                })
                .child(
                    text(name)
                        .text_size(Metric::TypeTimestamp.points())
                        .text_color(Paint::Secondary.color())
                        .number_of_lines(1),
                )
                .into_element()
            }
        },
    );

    view()
        .flex_col()
        .gap(Metric::InsetRowPlus.points())
        .p(Metric::InsetPanel.points())
        .rounded(Metric::CornerPanel.points())
        .bg(Paint::Recessed.color())
        .border(Metric::StrokeOutline.points())
        .border_color(Paint::Outline.color())
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(k::field_label(
                    "工作流蓝图（选择模板或在编排工坊自定义 DAG）",
                ))
                .child(k::btn_small(
                    "在编排工坊设计 DAG →",
                    k::BtnKind::Secondary,
                    "btn-composer-open-studio-design",
                    {
                        let c = st.clone();
                        move || c.studio_design_from_composer()
                    },
                )),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap(Metric::InsetDense.points())
                .items_center()
                .child(k::toggle_btn(
                    "标准双阶段默认",
                    {
                        let sig = st.launch_tpl_choice();
                        move || sig.get().is_empty()
                    },
                    "studio-composer-tpl-default",
                    {
                        let c = st.clone();
                        move || c.studio_clear_launch_tpl_choice()
                    },
                ))
                .child(chips),
        )
}
