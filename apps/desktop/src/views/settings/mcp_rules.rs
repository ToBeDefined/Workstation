use crate::ui_kit::{Metric, Paint};
mod servers;
use crate::state::{DesktopIntent, Store};
pub(super) use servers::mcp_servers_card;

use crate::ui_kit as k;
use crate::ui_kit::card;
use nsh_core::prelude::*;

pub(super) fn allowlist_rules_card(st: Store) -> View {
    let st_ref = st.clone();
    let st_scope = st.clone();
    let st_scope_ws = st.clone();
    let st_ws_field = st.clone();
    let st_add = st.clone();
    let st_stat = st.clone();
    let st_empty = st.clone();
    let st_list = st.clone();
    let st_del = st.clone();

    card()
        .p(k::Space::Xl.to_points())
        .flex_col()
        .gap(Metric::InsetField.points())
        .test_id("policy-rules-card")
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(k::heading("命令自动放行白名单", 14.0))
                .child(k::btn_small(
                    "刷新规则",
                    k::BtnKind::Ghost,
                    "btn-refresh-policy-rules",
                    move || st_ref.load_policy_rules(),
                )),
        )
        .child(k::text_label(
            "仅对低/中风险命令生效，高危与极危命令永不自动放行；管道或链式命令中每一段都必须命中白名单。",
            11.3,
            Paint::Hint.color(),
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(Metric::InsetField.points())
                .child(k::field_label("规则范围").flex_none())
                .child(k::select_pills_labeled(
                    "规则范围",
                    &[("workspace", "工作区范围"), ("global", "全局范围")],
                    st.policy_rule_scope(),
                    move |v| st_scope.dispatch(DesktopIntent::SetPolicyRuleScope(v)),
                    "policy-scope-",
                )),
        )
        .child(when(
            move || st_scope_ws.policy_rule_scope().get() != "global",
            move || {
                k::labeled_text_field(
                    "工作区根目录",
                    st_ws_field.settings.policy_rule_workspace,
                    "/path/to/workspace",
                    "input-policy-workspace",
                    false,
                    34.0,
                )
                .into_element()
            },
        ))
        .child(
            view()
                .flex_row()
                .items_end()
                .gap(k::Space::Md.to_points())
                .child(
                    k::labeled_text_field(
                        "允许的命令前缀",
                        st.settings.policy_rule_command,
                        "例如 cargo test 或 pnpm lint",
                        "input-policy-command",
                        false,
                        34.0,
                    )
                    .flex_1(),
                )
                .child(k::btn_loading(
                    "添加规则",
                    "添加中…",
                    st.policy_rule_busy(),
                    k::BtnKind::Primary,
                    "btn-add-policy-rule",
                    move || st_add.add_policy_rule(),
                )),
        )
        .child({
            let st_t = st_stat.clone();
            let st_col = st_stat.clone();
            k::live_text_status(
                move || k::sh(st_t.policy_rule_status().get()),
                11.3,
                Paint::Secondary.color(),
            )
            .test_id("policy-rule-status")
            .font_weight(FontWeight::MEDIUM)
            .text_color(move || match st_col.policy_rule_status_tone().get().as_str() {
                "bad" => Paint::Error.color(),
                "ok" => Paint::Success.color(),
                _ => Paint::Secondary.color(),
            })
        })
        .child(k::divider())
        .child(when(
            move || st_empty.policy_rules().get().is_empty(),
            || {
                k::text_label("暂无持久化白名单规则。", 11.5, Paint::Hint.color()).into_element()
            },
        ))
        .child(
            view()
                .flex_col()
                .gap(k::Space::Sm.to_points())
                .test_id("policy-rules-list")
                .child(each(
                    move || st_list.policy_rules().get(),
                    |r: &crate::types::PolicyRuleRecord| r.id.clone(),
                    move |item: ReadSignal<crate::types::PolicyRuleRecord>, _| -> AnyElement {
                        let r = item.get();
                        let rid = r.id.clone();
                        let st_d = st_del.clone();
                        let scope_badge = if r.scope == "global" {
                            "全局".to_string()
                        } else {
                            "工作区".to_string()
                        };
                        let cmd_prefix = r.command_prefix_display();
                        let ws_label = r.workspace_root.clone();
                        let risk_label = crate::ui_copy::risk_class_label(&r.max_risk_class);
                        let is_legacy_broad = r.prefix_tokens.is_empty();
                        let del_tid = format!("btn-delete-policy-rule-{}", r.id);
                        let row_tid = format!("policy-rule-row-{}", r.id);
                        let legacy_tid = format!("policy-rule-legacy-note-{}", r.id);
                        let busy_sig = st_d.policy_rule_busy();

                        let mut detail_col = view()
                            .flex_col()
                            .gap(Metric::InsetCompact.points())
                            .flex_1()
                            .min_w(k::Space::None.to_points())
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(k::Space::Sm.to_points())
                                    .child(
                                        view()
                                            .px(k::Space::Sm.to_points())
                                            .py(Metric::InsetTight.points())
                                            .rounded(Metric::CornerSmall.points())
                                            .bg(Paint::Action.color().opacity(0.14))
                                            .child(
                                                text(scope_badge)
                                                    .text_size(Metric::TypeBadge.points())
                                                    .text_color(Paint::Action.color()),
                                            ),
                                    )
                                    .child(
                                        text(cmd_prefix)
                                            .text_size(Metric::TypeEmphasis.points())
                                            .font_family("SF Mono, Menlo, monospace")
                                            .text_color(Paint::Body.color()),
                                    ),
                            )
                            .child(if ws_label.is_empty() {
                                k::text_label(
                                    format!("最高放行风险：{risk_label}"),
                                    10.8,
                                    Paint::Hint.color(),
                                )
                            } else {
                                k::text_label(
                                    format!("{ws_label} · 最高放行风险：{risk_label}"),
                                    10.8,
                                    Paint::Hint.color(),
                                )
                            });
                        if is_legacy_broad {
                            detail_col = detail_col.child(
                                text("旧版宽泛规则（匹配该程序全部子命令），建议删除后重建为精确前缀")
                                    .test_id(&legacy_tid)
                                    .text_size(Metric::TypeCounter.points())
                                    .text_color(Paint::Warning.color()),
                            );
                        }

                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(Metric::InsetField.points())
                            .px(Metric::InsetField.points())
                            .py(k::Space::Md.to_points())
                            .rounded(Metric::CornerControl.points())
                            .bg(Paint::Outline.color().opacity(0.18))
                            .border(Metric::StrokeOutline.points())
                            .border_color(Paint::Outline.color())
                            .test_id(&row_tid)
                            .child(detail_col)
                            .child(k::btn_small_loading(
                                "删除",
                                "删除中…",
                                busy_sig,
                                k::BtnKind::Danger,
                                &del_tid,
                                move || st_d.delete_policy_rule(&rid),
                            ))
                            .into_element()
                    },
                )),
        )
}
