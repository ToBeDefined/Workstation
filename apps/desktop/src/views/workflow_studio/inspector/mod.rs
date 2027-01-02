use super::diagnostics::{check_view, history_view};
use crate::state::Store;
use crate::theme as t;
use crate::ui_copy;
use crate::ui_kit as k;
use crate::views::workflow_studio::format_min_sec;
use nsh_core::prelude::*;

mod edge_props;
mod node_fields;
mod node_props;
mod runtime_card;

use edge_props::{edge_picker_card, edge_props_view};
use node_props::node_props_view;

pub(in super::super) fn right_inspector(st: Store, window_id: &str) -> View {
    let tabs = k::select_pills(
        &[("props", "属性"), ("check", "预检"), ("history", "历史")],
        st.wf_studio.right_tab.read_only(),
        {
            let c = st.clone();
            move |val| c.studio_select_right_tab(&val.to_string())
        },
        "studio-right-tab-",
    );

    view()
        .w(px(296.0))
        .min_w(px(296.0))
        .h_full()
        .flex_col()
        .bg(t::bg_side())
        .border_l(px(1.0))
        .border_color(t::hairline())
        .child(view().p(px(10.0)).pb(px(8.0)).child(tabs))
        .child(
            view()
                .flex_1()
                .w_full()
                .overflow_hidden()
                .child(when(
                    {
                        let sig = st.wf_studio.right_tab;
                        move || sig.get() == "props"
                    },
                    {
                        let cb = st.clone();
                        {
                            let w = window_id.to_string();
                            move || {
                                scroll()
                                    .w_full()
                                    .h_full()
                                    .child(props_router(cb.clone(), &w))
                                    .into_element()
                            }
                        }
                    },
                ))
                .child(when(
                    {
                        let sig = st.wf_studio.right_tab;
                        move || sig.get() == "check"
                    },
                    {
                        let cb = st.clone();
                        move || {
                            scroll()
                                .w_full()
                                .h_full()
                                .child(check_view(cb.clone()))
                                .into_element()
                        }
                    },
                ))
                .child(when(
                    {
                        let sig = st.wf_studio.right_tab;
                        move || sig.get() == "history"
                    },
                    {
                        let cb = st.clone();
                        move || {
                            scroll()
                                .w_full()
                                .h_full()
                                .child(history_view(cb.clone()))
                                .into_element()
                        }
                    },
                )),
        )
}

fn props_router(st: Store, window_id: &str) -> View {
    let win_node = window_id.to_string();
    let win_global = window_id.to_string();
    let sel_edge = st.wf_studio.selected_edge;
    let sel_node = st.wf_studio.selected_node;
    view()
        .w_full()
        .flex_col()
        .child(when(move || sel_edge.get().is_some(), {
            let cb = st.clone();
            move || edge_props_view(cb.clone()).into_element()
        }))
        .child(when(
            {
                let es = sel_edge;
                move || es.get().is_none() && !sel_node.get().is_empty()
            },
            {
                let cb = st.clone();
                move || node_props_view(cb.clone(), &win_node).into_element()
            },
        ))
        .child(when(
            {
                let es = sel_edge;
                move || es.get().is_none() && sel_node.get().is_empty()
            },
            {
                let cb = st.clone();
                move || global_props_view(cb.clone(), &win_global).into_element()
            },
        ))
}

pub(in super::super) fn card_section() -> View {
    k::flat_card().flex_col().gap(px(8.0)).p(px(11.0)).w_full()
}

fn global_props_view(st: Store, window_id: &str) -> View {
    let s = st.wf_studio.clone();
    let stats_card = card_section()
        .child(k::field_label("拓扑统计（实时本地计算）"))
        .child(k::kv_row("节点 / 连线", {
            let s = s.clone();
            move || {
                k::sh(format!(
                    "{} / {}",
                    s.validation.get().stats.node_count,
                    s.validation.get().stats.edge_count
                ))
            }
        }))
        .child(k::kv_row("层数 / 关键路径", {
            let s = s.clone();
            move || {
                k::sh(format!(
                    "{} / {}",
                    s.validation.get().stats.layer_count,
                    s.validation.get().stats.critical_path_length
                ))
            }
        }))
        .child(k::kv_row("链路超时上限合计", {
            let s = s.clone();
            move || {
                k::sh(format_min_sec(
                    s.validation.get().stats.estimated_timeout_sec,
                ))
            }
        }));

    view()
        .flex_col()
        .gap(px(10.0))
        .p(px(12.0))
        .w_full()
        .child(k::heading(
            if st.wf_studio.mode.get() == "template" {
                "模板全局设置"
            } else {
                "实例编排设置"
            },
            t::typography::SIZE_MD,
        ))
        .child(k::labeled_text_field_on_change(
            ui_copy::STUDIO_FIELD_GRAPH_NAME,
            s.graph_name,
            "工作流名称",
            "studio-ins-graph-name",
            false,
            33.0,
            {
                let c = st.clone();
                move |v| c.studio_set_graph_name(v)
            },
        ))
        .child(
            view().flex_col().gap(px(5.0))
                .child(k::field_label(ui_copy::STUDIO_FIELD_MAX_PARALLEL))
                .child(k::select_pills(
                    &[("1", "1 路"), ("2", "2 路"), ("3", "3 路"), ("4", "4 路"), ("6", "6 路"), ("8", "8 路")],
                    s.max_parallel.read_only(),
                    {
                        let c = st.clone(); move |v| c.studio_set_max_parallel(&v)
                    },
                    "studio-mp-",
                )),
        )
        .child(stats_card)
        .child(edge_picker_card(st.clone()))
        .child(when(
            {
                let s = s.clone();
                move || s.mode.get() == "instance" && !s.instance_source_tpl_id.get().is_empty()
            },
            {
                let cb = st.clone();
                move || {
                    card_section()
                        .child(k::field_label("模板血缘（派生来源）"))
                        .child(text({
                            let s = cb.wf_studio.clone();
                            move || k::sh(s.instance_source_tpl_id.get())
                        }).text_size(px(10.8)).font_family("SF Mono, Menlo, monospace").text_color(t::accent_soft()))
                        .child(k::text_label(text_val_source_ver(&cb.wf_studio), 10.8, t::text_muted()))
                        .child(k::btn_small("在模板工坊打开源模板", k::BtnKind::Secondary, "studio-view-source-tpl-btn", {
                            let a = cb.clone(); move || {
                                let id = a.wf_studio.instance_source_tpl_id.get();
                                if !id.is_empty() { a.studio_request_open_template(&id); }
                            }
                        }))
                        .into_element()
                }
            },
        ))
        .child(
            card_section()
                .child(k::field_label("画布可用模板变量（运行时自动替换）"))
                .child(k::mono_label("{{goal}} / {{task.goal}} → 父任务总目标", 10.5, t::text_sec()))
                .child(k::mono_label("{{task.cwd}} → 父工作区集成目录", 10.5, t::text_sec()))
                .child(k::mono_label("{{node.id}} / {{node.title}} → 节点信息", 10.5, t::text_sec())),
        )
        .child(
            card_section()
                .child(k::field_label("操作提示"))
                .child(k::text_label("点击画布节点编辑其属性；点击右侧圆点进入连线模式后点目标节点即可连线（自动防环）。", 10.8, t::text_muted()))
                .child(
                    view().flex_row().gap(px(6.0))
                        .child(k::btn_small("另存/编辑模板信息", k::BtnKind::Secondary, "studio-global-save-as", {
                            let c = st.clone(); let w = window_id.to_string(); move || { c.studio_set_window_hint(&w); c.studio_open_save_as_modal() }
                        }))
                        .into_element(),
                ),
        )
}

fn text_val_source_ver(s: &crate::state::workflow_studio::WorkflowStudioState) -> String {
    let v = s.instance_source_tpl_ver.get();
    if v > 0 {
        format!("源模板发布版本 v{}", v)
    } else {
        "未记录源模板版本".into()
    }
}
