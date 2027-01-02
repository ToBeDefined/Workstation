use crate::state::{DesktopIntent, Store};
use crate::theme as t;
use crate::types::{PlanStep, WorkUnitRecord};
use crate::ui_kit as k;
use crate::ui_kit::card;
use nsh_core::prelude::*;

pub(super) fn plan_approval_bar(st: Store) -> AnyElement {
    let st_cond = st.clone();
    when(
        move || {
            st_cond
                .ledger()
                .get()
                .open_gates
                .iter()
                .any(|g| g.kind == "plan_approval")
        },
        move || {
            let st_approve = st.clone();
            let st_revise = st.clone();
            let st_submit_rev = st.clone();
            let st_note = st.clone();
            let st_busy_rev = st.clone();
            let st_busy_app = st.clone();
            let st_rev_cond = st.clone();

            view()
                .flex_col()
                .gap(px(10.0))
                .px(px(14.0))
                .py(px(12.0))
                .rounded(px(10.0))
                .bg(t::warn().opacity(0.12))
                .border(px(1.0))
                .border_color(t::warn().opacity(0.45))
                .test_id("plan-approval-banner")
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            view()
                                .flex_1()
                                .flex_col()
                                .gap(px(3.0))
                                .child(
                                    text("只读计划已生成 · 等待确认后开始修改文件")
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(t::warn()),
                                )
                                .child(
                                    text(
                                        "当前仅完成代码库只读分析，尚未对工作区文件进行任何修改。",
                                    )
                                    .text_size(px(11.8))
                                    .text_color(t::text_sec()),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(k::btn(
                                    "修改计划",
                                    k::BtnKind::Secondary,
                                    "btn-plan-revise",
                                    move || {
                                        if let Some(g) = st_revise
                                            .ledger()
                                            .get()
                                            .open_gates
                                            .iter()
                                            .find(|g| g.kind == "plan_approval")
                                            .cloned()
                                        {
                                            let note = st_revise.gate_note_signal(&g.id).get();
                                            if !st_revise.plan_revise_open().get() {
                                                st_revise.dispatch(
                                                    DesktopIntent::SetPlanReviseOpen(true),
                                                );
                                            } else if !note.trim().is_empty()
                                                && st_busy_rev.busy_gate().get() != g.id
                                            {
                                                st_revise.dispatch(
                                                    DesktopIntent::SetPlanReviseOpen(false),
                                                );
                                                st_revise.resolve_gate_with_note(
                                                    &g.id,
                                                    "revise_plan",
                                                    &g.action_digest,
                                                    g.revision,
                                                    &note,
                                                );
                                            } else {
                                                st_revise.dispatch(
                                                    DesktopIntent::SetPlanReviseOpen(false),
                                                );
                                            }
                                        }
                                    },
                                ))
                                .child(k::btn(
                                    "批准并开始实现",
                                    k::BtnKind::Primary,
                                    "btn-plan-approve-implement",
                                    move || {
                                        if let Some(g) = st_approve
                                            .ledger()
                                            .get()
                                            .open_gates
                                            .iter()
                                            .find(|g| g.kind == "plan_approval")
                                            .cloned()
                                        {
                                            if st_busy_app.busy_gate().get() == g.id {
                                                return;
                                            }
                                            st_approve.resolve_gate_with_note(
                                                &g.id,
                                                "approve_implement",
                                                &g.action_digest,
                                                g.revision,
                                                "",
                                            );
                                        }
                                    },
                                )),
                        ),
                )
                .child(when(
                    move || st_rev_cond.plan_revise_open().get(),
                    move || {
                        let gid = st_note
                            .ledger()
                            .get()
                            .open_gates
                            .iter()
                            .find(|g| g.kind == "plan_approval")
                            .map(|g| g.id.clone())
                            .unwrap_or_default();
                        let note_sig = st_note.gate_note_signal(&gid);
                        let st_sub = st_submit_rev.clone();
                        view()
                            .flex_col()
                            .gap(px(8.0))
                            .pt(px(4.0))
                            .child(k::labeled_text_field(
                                "修改计划反馈（Agent 将保持只读重新规划）",
                                note_sig,
                                "输入遗漏的边界条件、目标模块或约束…",
                                "input-plan-revise-feedback",
                                true,
                                56.0,
                            ))
                            .child(view().flex_row().justify_end().gap(px(8.0)).child(k::btn(
                                "提交修改意见",
                                k::BtnKind::Primary,
                                "btn-plan-revise-submit",
                                move || {
                                    if let Some(g) = st_sub
                                        .ledger()
                                        .get()
                                        .open_gates
                                        .iter()
                                        .find(|g| g.kind == "plan_approval")
                                        .cloned()
                                    {
                                        if st_sub.busy_gate().get() == g.id {
                                            return;
                                        }
                                        let note = st_sub.gate_note_signal(&g.id).get();
                                        st_sub.dispatch(DesktopIntent::SetPlanReviseOpen(false));
                                        st_sub.resolve_gate_with_note(
                                            &g.id,
                                            "revise_plan",
                                            &g.action_digest,
                                            g.revision,
                                            &note,
                                        );
                                    }
                                },
                            )))
                            .into_element()
                    },
                ))
                .into_element()
        },
    )
    .into_element()
}

pub(super) fn rules_view(st: Store) -> View {
    let st_ref = st.clone();
    let st_loading = st.clone();
    let st_err_c = st.clone();
    let st_err_b = st.clone();
    let st_files_empty = st.clone();
    let st_files = st.clone();
    let st_mcp_empty = st.clone();
    let st_mcp = st.clone();

    card().flex_1().h_full().test_id("ctx-rules-view").child(
        scroll().w_full().h_full().child(
            view()
                .flex_col()
                .gap(px(12.0))
                .p(px(16.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(k::heading("项目指令文件 (AGENTS.md / CLAUDE.md)", 13.5))
                        .child(k::btn_small(
                            "刷新",
                            k::BtnKind::Ghost,
                            "btn-refresh-rules",
                            move || st_ref.load_task_instructions(),
                        )),
                )
                .child(when(
                    move || st_loading.task_instructions_loading().get(),
                    || k::text_label("正在扫描工作区指令文件与活跃 MCP…", 11.5, t::accent_soft()).into_element(),
                ))
                .child(when(
                    move || !st_err_c.task_instructions_error().get().is_empty(),
                    move || {
                        let s = st_err_b.clone();
                        text(move || k::sh(s.task_instructions_error().get()))
                            .text_size(px(11.5))
                            .text_color(t::bad())
                            .into_element()
                    },
                ))
                .child(when(
                    move || st_files_empty.task_instructions().get().files.is_empty(),
                    || {
                        k::empty_state(
                            "",
                            "未发现工作区指令文件",
                            "在仓库根目录添加 AGENTS.md、CLAUDE.md、.claude/commands/*.md 或 .omp/mcp.json 后将显示在此处",
                        )
                        .into_element()
                    },
                ))
                .child(each(
                    move || st_files.task_instructions().get().files.clone(),
                    |f: &crate::types::InstructionFileItem| f.relative_path.clone(),
                    move |item: ReadSignal<crate::types::InstructionFileItem>, _| -> AnyElement {
                        let f = item.get();
                        let size_label = if f.truncated {
                            format!("{} bytes · 已截断预览", f.size_bytes)
                        } else {
                            format!("{} bytes", f.size_bytes)
                        };
                        k::well()
                            .w_full()
                            .p(px(10.0))
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .child(
                                        text(f.relative_path.clone())
                                            .text_size(px(12.2))
                                            .font_family("SF Mono, Menlo, monospace")
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t::text()),
                                    )
                                    .child(k::text_label(
                                        format!("{} · {}", f.kind, size_label),
                                        10.8,
                                        t::text_muted(),
                                    )),
                            )
                            .child(
                                text(f.preview)
                                    .text_size(px(11.2))
                                    .font_family("SF Mono, Menlo, monospace")
                                    .text_color(t::text_sec())
                                    .select_text(),
                            )
                            .into_element()
                    },
                ))
                .child(k::heading("当前任务生效的 MCP Servers", 13.5))
                .child(when(
                    move || st_mcp_empty.task_instructions().get().mcp_servers.is_empty(),
                    || {
                        k::empty_state(
                            "",
                            "当前任务无活跃 MCP 服务器",
                            "可在「设置 → MCP Servers 工具注册表」中配置全局或工作区级 MCP 服务",
                        )
                        .into_element()
                    },
                ))
                .child(each(
                    move || st_mcp.task_instructions().get().mcp_servers.clone(),
                    |s: &crate::types::McpServerSummaryItem| format!("{}:{}", s.source, s.name),
                    move |item: ReadSignal<crate::types::McpServerSummaryItem>, _| -> AnyElement {
                        let s = item.get();
                        let badge = format!("{} · {}", s.transport.to_uppercase(), s.source);
                        let meta = if s.secret_count > 0 {
                            format!("{} 项密钥已脱敏", s.secret_count)
                        } else {
                            "无密钥".to_string()
                        };
                        k::well()
                            .w_full()
                            .p(px(10.0))
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        text(s.name)
                                            .text_size(px(12.2))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t::text()),
                                    )
                                    .child(k::text_label(badge, 10.8, t::accent())),
                            )
                            .child(
                                text(s.target)
                                    .text_size(px(11.2))
                                    .font_family("SF Mono, Menlo, monospace")
                                    .text_color(t::text_sec()),
                            )
                            .child(k::text_label(meta, 10.5, t::text_muted()))
                            .into_element()
                    },
                )),
        ),
    )
}

pub(super) fn plan_view(st: Store) -> View {
    let st_plan_items = st.clone();
    let st_plan_empty = st.clone();
    let st_plan_badge = st.clone();
    let st_wu_items = st.clone();
    let st_wu_empty = st.clone();
    card().flex_1().h_full().child(
        scroll().w_full().h_full().child(
            view()
                .flex_col()
                .gap(px(12.0))
                .p(px(16.0))
                .child(plan_approval_bar(st.clone()))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(k::heading("执行计划 Plan", 13.5))
                        .child(
                            text(move || {
                                let l = st_plan_badge.ledger().get();
                                let n = l.plan.len();
                                let ro = l.task.plan_mode
                                    && matches!(
                                        l.task.plan_phase.as_deref(),
                                        Some("planning" | "awaiting_plan_approval")
                                    );
                                if ro {
                                    k::sh(format!("{n} STEPS · READ-ONLY"))
                                } else {
                                    k::sh(String::new())
                                }
                            })
                            .text_size(px(10.8))
                            .font_family("SF Mono, Menlo, monospace")
                            .text_color(t::text_muted()),
                        ),
                )
                .child(when(
                    move || st_plan_empty.ledger().get().plan.is_empty(),
                    || {
                        k::empty_state("", "暂无执行计划", "Agent 拆解任务步骤后将自动同步到这里")
                            .into_element()
                    },
                ))
                .child(each(
                    move || st_plan_items.ledger().get().plan.clone(),
                    |s: &PlanStep| s.id.clone(),
                    move |item: ReadSignal<PlanStep>, idx: ReadSignal<usize>| -> AnyElement {
                        let title_sig = item;
                        let status_sig = item;
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .py(px(6.0))
                            .child(
                                text(move || k::sh(format!("{:02}", idx.get() + 1)))
                                    .text_size(px(11.5))
                                    .font_family("Menlo, monospace")
                                    .text_color(t::accent_soft())
                                    .w(px(22.0)),
                            )
                            .child(
                                text(move || k::sh(title_sig.get().title))
                                    .text_size(px(12.5))
                                    .text_color(t::text())
                                    .flex_1(),
                            )
                            .child(k::status_pill_dynamic(move || status_sig.get().status))
                            .into_element()
                    },
                ))
                .child(k::heading("工作单元 Work Units", 13.5))
                .child(when(
                    move || st_wu_empty.ledger().get().work_units.is_empty(),
                    || {
                        k::empty_state(
                            "",
                            "暂无工作单元",
                            "任务开始并行或分阶段执行后会展示各工作单元状态",
                        )
                        .into_element()
                    },
                ))
                .child(each(
                    move || st_wu_items.ledger().get().work_units.clone(),
                    |w: &WorkUnitRecord| w.id.clone(),
                    move |item: ReadSignal<WorkUnitRecord>, _| -> AnyElement {
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .px(px(12.0))
                            .py(px(8.0))
                            .rounded(px(9.0))
                            .bg(t::card_alt())
                            .child(
                                text(move || k::sh(item.get().title))
                                    .text_size(px(12.0))
                                    .text_color(t::text())
                                    .flex_1(),
                            )
                            .child(k::status_pill_dynamic(move || item.get().status))
                            .into_element()
                    },
                )),
        ),
    )
}
