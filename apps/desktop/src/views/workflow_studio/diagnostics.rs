use crate::ui_kit::{Metric, Paint};
mod history;
use super::format_min_sec;
use super::inspector::card_section;
use crate::state::Store;
pub(super) use history::history_view;

use crate::ui_copy;
use crate::ui_kit as k;
use nsh_core::prelude::*;

fn issue_item_card(
    st: Store,
    iss: &crate::types::ValidationIssue,
    is_err: bool,
    idx: usize,
) -> View {
    let tone = if is_err { "bad" } else { "warn" };
    let bg_tone = if is_err {
        Paint::Error.color().opacity(0.08)
    } else {
        Paint::Warning.color().opacity(0.08)
    };
    let kind_short = if is_err { "err" } else { "warn" };
    let nid = iss.node_id.clone().unwrap_or_default();
    let has_node = !nid.is_empty();
    let row_id = format!("studio-issue-{}-{}", kind_short, idx);
    let btn_id = format!("studio-issue-locate-{}-{}", kind_short, idx);

    view()
        .flex_col()
        .gap(Metric::InsetDense.points())
        .p(Metric::InsetRelaxed.points())
        .rounded(Metric::CornerControl.points())
        .bg(bg_tone)
        .test_id(&row_id)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(k::Space::Sm.to_points())
                .child(k::pill(if is_err { "错误" } else { "警告" }, tone))
                .child(k::text_label(
                    ui_copy::studio_validation_code_label(&iss.code),
                    10.5,
                    Paint::Hint.color(),
                )),
        )
        .child(k::text_label(
            iss.message.clone(),
            11.0,
            Paint::Body.color(),
        ))
        .child(when(move || has_node, {
            let c = st.clone();
            move || {
                k::btn_small("在画布定位节点", k::BtnKind::Secondary, &btn_id, {
                    let a = c.clone();
                    let target = nid.clone();
                    move || a.studio_locate_issue(&target)
                })
                .into_element()
            }
        }))
}

pub(super) fn check_view(st: Store) -> View {
    let v_sig = st.wf_studio.validation;

    view()
        .flex_col()
        .gap(Metric::InsetField.points())
        .p(k::Space::Lg.to_points())
        .w_full()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(k::heading(
                    "工作流预检报告",
                    workstation_ui_kit::tokens::typography::SIZE_MD,
                ))
                .child(k::btn_small(
                    "重新预检",
                    k::BtnKind::Secondary,
                    "studio-run-preflight-btn",
                    {
                        let c = st.clone();
                        move || c.studio_run_server_preflight_now()
                    },
                )),
        )
        .child(
            view()
                .w_full()
                .p(Metric::InsetPanel.points())
                .rounded(Metric::CornerPanel.points())
                .bg(move || {
                    let v = v_sig.get();
                    if !v.ok {
                        Paint::Error.color().opacity(0.1)
                    } else if !v.warnings.is_empty() {
                        Paint::Warning.color().opacity(0.1)
                    } else {
                        Paint::Success.color().opacity(0.1)
                    }
                })
                .border(Metric::StrokeOutline.points())
                .border_color(move || {
                    let v = v_sig.get();
                    if !v.ok {
                        Paint::Error.color().opacity(0.35)
                    } else if !v.warnings.is_empty() {
                        Paint::Warning.color().opacity(0.35)
                    } else {
                        Paint::Success.color().opacity(0.35)
                    }
                })
                .child(
                    text({
                        move || {
                            let v = v_sig.get();
                            k::sh(if !v.ok {
                                format!(
                                    "预检未通过：{} 个错误 · {} 条警告",
                                    v.errors.len(),
                                    v.warnings.len()
                                )
                            } else if !v.warnings.is_empty() {
                                format!(
                                    "预检通过 · {} 条警告建议关注 · {} 条提示",
                                    v.warnings.len(),
                                    v.hints.len()
                                )
                            } else {
                                format!("预检通过 · 0 错误 0 警告 · {} 条提示", v.hints.len())
                            })
                        }
                    })
                    .text_size(Metric::TypeLabel.points())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(move || {
                        let v = v_sig.get();
                        if !v.ok {
                            Paint::Error.color()
                        } else if !v.warnings.is_empty() {
                            Paint::Warning.color()
                        } else {
                            Paint::Success.color()
                        }
                    }),
                ),
        )
        .child(when(
            {
                let v = v_sig;
                move || v.get().errors.is_empty()
            },
            || {
                k::text_label(
                    "无阻断错误（可以保存并发布/运行；仍需关注下方警告）",
                    11.0,
                    Paint::Success.color(),
                )
                .into_element()
            },
        ))
        .child(
            view()
                .flex_col()
                .gap(k::Space::Sm.to_points())
                .child(k::field_label("阻断错误列表（点击按钮可在画布定位节点）"))
                .child(each(
                    move || {
                        v_sig
                            .get()
                            .errors
                            .into_iter()
                            .enumerate()
                            .collect::<Vec<_>>()
                    },
                    |pair: &(usize, crate::types::ValidationIssue)| {
                        format!(
                            "{}-{}-{}",
                            pair.0,
                            pair.1.code,
                            pair.1.node_id.clone().unwrap_or_default()
                        )
                    },
                    {
                        let st_e = st.clone();
                        move |item: ReadSignal<(usize, crate::types::ValidationIssue)>,
                              _|
                              -> AnyElement {
                            let (i, e) = item.get();
                            issue_item_card(st_e.clone(), &e, true, i).into_element()
                        }
                    },
                )),
        )
        .child(
            view()
                .flex_col()
                .gap(k::Space::Sm.to_points())
                .child(k::field_label("警告建议列表"))
                .child(each(
                    move || {
                        v_sig
                            .get()
                            .warnings
                            .into_iter()
                            .enumerate()
                            .collect::<Vec<_>>()
                    },
                    |pair: &(usize, crate::types::ValidationIssue)| {
                        format!(
                            "{}-{}-{}",
                            pair.0,
                            pair.1.code,
                            pair.1.node_id.clone().unwrap_or_default()
                        )
                    },
                    {
                        let st_w = st.clone();
                        move |item: ReadSignal<(usize, crate::types::ValidationIssue)>,
                              _|
                              -> AnyElement {
                            let (i, e) = item.get();
                            issue_item_card(st_w.clone(), &e, false, i).into_element()
                        }
                    },
                )),
        )
        .child(
            view()
                .flex_col()
                .gap(Metric::InsetDense.points())
                .child(k::field_label("良性提示（继承与默认值说明）"))
                .child(each(
                    move || v_sig.get().hints,
                    |h: &crate::types::ValidationIssue| format!("{}|{}", h.code, h.message),
                    |item: ReadSignal<crate::types::ValidationIssue>, _| -> AnyElement {
                        view()
                            .p(k::Space::Md.to_points())
                            .rounded(Metric::CornerButton.points())
                            .bg(Paint::AlternatePanel.color())
                            .child(
                                text({
                                    let it = item;
                                    move || k::sh(it.get().message.clone())
                                })
                                .text_size(Metric::TypeBadge.points())
                                .text_color(Paint::Secondary.color()),
                            )
                            .into_element()
                    },
                )),
        )
        .child(
            card_section()
                .child(k::field_label("拓扑与规模"))
                .child(
                    text({
                        let st_s = st.clone();
                        move || k::sh(text_stats(&st_s))
                    })
                    .text_size(Metric::TypeTimestamp.points())
                    .text_color(Paint::Secondary.color()),
                )
                .child(k::text_label(
                    ui_copy::STUDIO_DIAG_FOOTER_HINT,
                    10.2,
                    Paint::Hint.color(),
                )),
        )
}

fn text_stats(st: &Store) -> String {
    let v = st.wf_studio.validation.get();
    format!(
        "节点 {} · 连线 {} · 层数 {} · 关键路径 {} 层 · 连通分量 {} · 最大并发 {} · 预计链路超时 {}",
        v.stats.node_count,
        v.stats.edge_count,
        v.stats.layer_count,
        v.stats.critical_path_length,
        v.stats.components,
        v.stats.max_parallel,
        format_min_sec(v.stats.estimated_timeout_sec)
    )
}
