use crate::ui_kit::{Metric, Paint};
mod library;
use crate::state::Store;
use library::tpl_library_view;

use crate::types::WorkflowTemplateSummary;
use crate::ui_copy;
use crate::ui_kit as k;
use nsh_core::prelude::*;

fn category_zh(cat: &str) -> &'static str {
    match cat {
        "delivery" => "交付",
        "ios" => "iOS",
        "android" => "Android",
        "fullstack" => "多仓",
        "review" => "审查",
        "custom" => "自定义",
        _ => "通用",
    }
}

pub(super) fn left_panel(st: Store, window_id: &str) -> View {
    let quick_btn = |label: &str, kind: &str, tid: &str, stc: Store| -> nsh_base::ButtonElement {
        let k_s = kind.to_string();
        k::btn_small(label.to_string(), k::BtnKind::Secondary, tid, move || {
            stc.studio_add_node_of_kind(&k_s)
        })
    };

    view()
        .w(Metric::WidthSidebar.points())
        .min_w(Metric::WidthSidebar.points())
        .h_full()
        .flex_col()
        .bg(Paint::Sidebar.color())
        .border_r(Metric::StrokeOutline.points())
        .border_color(Paint::Divider.color())
        .child(
            view()
                .p(Metric::InsetPanel.points())
                .pb(k::Space::Md.to_points())
                .flex_col()
                .gap(Metric::InsetRowPlus.points())
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(k::heading("快速添加节点", 12.0))
                        .child(k::kbd_hint("连线编排")),
                )
                .child(
                    view()
                        .flex_row()
                        .gap(k::Space::Sm.to_points())
                        .child(view().flex_1().child(quick_btn(
                            "+ 智能体",
                            "agent",
                            "studio-add-agent",
                            st.clone(),
                        )))
                        .child(view().flex_1().child(quick_btn(
                            "+ 命令验证",
                            "command",
                            "studio-add-command",
                            st.clone(),
                        ))),
                )
                .child(
                    view()
                        .flex_row()
                        .gap(k::Space::Sm.to_points())
                        .child(when(
                            {
                                let st_mob_c = st.clone();
                                move || {
                                    st_mob_c.supports_feature(
                                        workstation_desktop_core::DesktopFeature::MobileNode,
                                    )
                                }
                            },
                            {
                                let st_mob = st.clone();
                                move || {
                                    view()
                                        .flex_1()
                                        .child(quick_btn(
                                            "+ 移动端",
                                            "mobile",
                                            "studio-add-mobile",
                                            st_mob.clone(),
                                        ))
                                        .into_element()
                                }
                            },
                        ))
                        .child(view().flex_1().child(quick_btn(
                            "+ 审批门禁",
                            "gate",
                            "studio-add-gate",
                            st.clone(),
                        ))),
                ),
        )
        .child(
            view()
                .px(Metric::InsetField.points())
                .pb(k::Space::Md.to_points())
                .child(k::select_pills(
                    &[("templates", "模板库"), ("patterns", "积木片段")],
                    st.wf_studio.left_tab.read_only(),
                    {
                        let c = st.clone();
                        move |val| c.studio_set_left_tab(&val.to_string())
                    },
                    "studio-left-",
                )),
        )
        .child(
            view()
                .flex_1()
                .w_full()
                .overflow_hidden()
                .child(when(
                    {
                        let sig = st.wf_studio.left_tab;
                        move || sig.get() == "templates"
                    },
                    {
                        let c = st.clone();
                        {
                            let w = window_id.to_string();
                            move || tpl_library_view(c.clone(), &w).into_element()
                        }
                    },
                ))
                .child(when(
                    {
                        let sig = st.wf_studio.left_tab;
                        move || sig.get() == "patterns"
                    },
                    {
                        let c = st.clone();
                        move || pattern_library_view(c.clone()).into_element()
                    },
                )),
        )
}

fn cat_chip(val: &str, label: &str, st: Store) -> nsh_base::ButtonElement {
    let v = val.to_string();
    let v_sel = val.to_string();
    let cat = st.wf_studio.tpl_category;
    k::chip_button(
        label.to_string(),
        move || cat.get() == v_sel,
        &format!("studio-cat-filter-{}", val),
        move || st.studio_set_tpl_category(&v),
    )
}

fn pattern_library_view(st: Store) -> View {
    let comp_card = |title: &str, desc: &str, kind: &str, tone: &str, stc: Store| -> View {
        let ks = kind.to_string();
        view().drag_value(DragValue::new(kind.to_string())).child(
            k::interactive_row(&format!("studio-palette-card-{}", kind), move || {
                stc.studio_add_node_of_kind(&ks)
            })
            .w_full()
            .flex_row()
            .items_center()
            .gap(Metric::InsetRelaxed.points())
            .p(Metric::InsetField.points())
            .rounded(Metric::CornerPanel.points())
            .bg(Paint::Panel.color())
            .border(Metric::StrokeOutline.points())
            .border_color(Paint::Outline.color())
            .child(k::dot_tone(tone, 10.0))
            .child(
                view()
                    .flex_1()
                    .flex_col()
                    .gap(k::Space::Xxs.to_points())
                    .child(k::text_label(title.to_string(), 12.0, Paint::Body.color()))
                    .child(k::text_label(desc.to_string(), 10.5, Paint::Hint.color())),
            )
            .child(k::pill("+", "accent")),
        )
    };

    let pat_card = |title: &str, desc: &str, pid: &str, tid: &str, stc: Store| -> View {
        let ps = pid.to_string();
        view()
            .flex_col()
            .gap(Metric::InsetDense.points())
            .p(Metric::InsetField.points())
            .rounded(Metric::CornerPanel.points())
            .bg(Paint::Panel.color())
            .border(Metric::StrokeOutline.points())
            .border_color(Paint::Outline.color())
            .child(k::text_label(title.to_string(), 12.0, Paint::Body.color()))
            .child(k::text_label(desc.to_string(), 10.5, Paint::Hint.color()))
            .child(
                k::btn_small("插入到画布", k::BtnKind::Secondary, tid, move || {
                    stc.studio_insert_pattern(&ps)
                })
                .self_start(),
            )
    };

    view()
        .flex_col()
        .h_full()
        .w_full()
        .child(
            scroll().flex_1().w_full().child(
                view()
                    .p(Metric::InsetPanel.points())
                    .flex_col()
                    .gap(k::Space::Md.to_points())
                    .child(k::heading("节点组件（点击添加，拖拽入画布）", workstation_ui_kit::tokens::typography::SIZE_MD))
                    .child(comp_card("智能体实现 Agent", "自主闭环子任务：写码 + 自修复 + 验收", "agent", "accent", st.clone()))
                    .child(comp_card("命令验证 Command", "独立 shell 验收，支持自动重试与失败策略", "command", "ok", st.clone()))
                    .child(comp_card("移动端验收 Mobile", "iOS / Android 构建安装与 UI 断言", "mobile", "ok", st.clone()))
                    .child(comp_card("审批门禁 Gate", "显式人工卡点：批准 / 知情跳过 / 驳回", "gate", "warn", st.clone()))
                    .child(view().pt(k::Space::Sm.to_points()).child(k::heading("快捷编排积木（整组预连线）", workstation_ui_kit::tokens::typography::SIZE_MD)))
                    .child(pat_card("故障修复闭环组", "根因诊断 → 根因修复 → 独立回归复验，自动接在选中节点后。", "repair", "studio-pattern-repair", st.clone()))
                    .child(pat_card("并行双路验证扇出", "并行单测 + 只读代码审查 → 汇合总验收，共享父集成目录。", "fanout", "studio-pattern-fanout", st.clone()))
                    .child(pat_card("交付确认与放行组", "交付摘要 Agent → 人工确认 Gate → 放行后最终复验。", "release", "studio-pattern-release", st.clone()))
                    .child(
                        view()
                            .p(Metric::InsetField.points())
                            .rounded(Metric::CornerInput.points())
                            .bg(Paint::Recessed.color())
                            .child(k::text_label("画布手势：滚轮平移 · ⌘/Ctrl+滚轮缩放 · 点击右侧圆点发起连线 · 点击连线选中后删除 · 拖动卡片移动（网格吸附，Shift 自由移动）· ⌘Z 撤销 / ⌘⇧Z 重做。", 10.8, Paint::Hint.color())),
                    ),
            ),
        )
}
