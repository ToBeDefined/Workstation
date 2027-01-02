use super::card_section;
use crate::state::Store;
use crate::theme as t;
use crate::ui_kit as k;
use nsh_core::prelude::*;

pub(super) fn runtime_node_card(st: Store, window_id: &str) -> View {
    let win_rt = window_id.to_string();
    let s = st.wf_studio.clone();
    let info_text = {
        let s = s.clone();
        move || {
            let id = s.selected_node.get();
            if let Some(r) = s.runtime_map.get().get(&id) {
                let mut base = format!(
                    "状态：{} · 尝试 {} 次",
                    crate::state::node_status_zh(&r.status),
                    r.attempt
                );
                if let Some(cs) = r.child_status.as_deref().filter(|s| !s.is_empty()) {
                    base.push_str(&format!(" · 子任务 {}", cs));
                }
                if r.child_open_gates > 0 {
                    base.push_str(&format!(" · 子门禁 {} 个待裁决", r.child_open_gates));
                }
                base
            } else {
                String::new()
            }
        }
    };
    let summary_text = {
        let s = s.clone();
        move || {
            let id = s.selected_node.get();
            s.runtime_map
                .get()
                .get(&id)
                .map(|r| r.summary.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "暂无运行摘要".into())
        }
    };

    let has_child_task = {
        let s = s.clone();
        move || {
            let id = s.selected_node.get();
            s.runtime_map
                .get()
                .get(&id)
                .map(|r| !r.child_task_id.is_empty())
                .unwrap_or(false)
        }
    };
    let can_retry_now = {
        let s = s.clone();
        move || {
            if s.busy.get() {
                return false;
            }
            let id = s.selected_node.get();
            s.runtime_map
                .get()
                .get(&id)
                .map(|r| r.status != "running")
                .unwrap_or(false)
        }
    };
    let can_cancel_now = {
        let s = s.clone();
        move || {
            if s.busy.get() {
                return false;
            }
            let id = s.selected_node.get();
            s.runtime_map
                .get()
                .get(&id)
                .map(|r| matches!(r.status.as_str(), "running" | "queued"))
                .unwrap_or(false)
        }
    };

    card_section()
        .child(k::field_label("实例运行态（实时轮询）"))
        .child(
            text(info_text)
                .text_size(px(11.2))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t::accent_soft()),
        )
        .child(
            text(summary_text)
                .text_size(px(10.8))
                .line_height(px(15.0))
                .text_color(t::text_sec())
                .number_of_lines(4),
        )
        .child(
            view()
                .flex_row()
                .gap(px(6.0))
                .child(
                    k::btn_small(
                        "打开子任务",
                        k::BtnKind::Secondary,
                        "studio-open-child-btn",
                        {
                            let c = st.clone();
                            move || {
                                let id = c.wf_studio.selected_node.get();
                                if let Some(r) = c.wf_studio.runtime_map.get().get(&id)
                                    && !r.child_task_id.is_empty()
                                {
                                    c.select_task(&r.child_task_id);
                                }
                            }
                        },
                    )
                    .disabled(move || !has_child_task())
                    .opacity(move || if has_child_task() { 1.0_f32 } else { 0.45_f32 })
                    .accessibility_state(move || AccessibilityState {
                        disabled: !has_child_task(),
                        ..Default::default()
                    }),
                )
                .child(
                    k::btn_small(
                        "立即重跑",
                        k::BtnKind::Primary,
                        "studio-retry-live-node",
                        {
                            let c = st.clone();
                            move || {
                                if !can_retry_now() {
                                    return;
                                }
                                let id = c.wf_studio.selected_node.get();
                                if !id.is_empty() {
                                    c.studio_retry_live_node(&id, false);
                                }
                            }
                        },
                    )
                    .disabled(move || !can_retry_now())
                    .opacity(move || if can_retry_now() { 1.0_f32 } else { 0.45_f32 })
                    .accessibility_state(move || AccessibilityState {
                        disabled: !can_retry_now(),
                        ..Default::default()
                    }),
                )
                .child(
                    k::btn_small(
                        "取消运行",
                        k::BtnKind::Ghost,
                        "studio-cancel-live-node",
                        {
                            let c = st.clone();
                            let w = win_rt;
                            move || {
                                if !can_cancel_now() {
                                    return;
                                }
                                let id = c.wf_studio.selected_node.get();
                                if !id.is_empty() {
                                    c.studio_set_window_hint(&w);
                                    c.studio_request_cancel_live_node(&id);
                                }
                            }
                        },
                    )
                    .disabled(move || !can_cancel_now())
                    .opacity(move || if can_cancel_now() { 1.0_f32 } else { 0.45_f32 })
                    .accessibility_state(move || AccessibilityState {
                        disabled: !can_cancel_now(),
                        ..Default::default()
                    }),
                ),
        )
}
