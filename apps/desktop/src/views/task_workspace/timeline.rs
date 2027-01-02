use crate::ui_kit::{Metric, Paint};
mod stream;
use stream::live_stream_bubble;
mod turn;
use turn::timeline_row;
mod tool;
use crate::state::Store;
use tool::tool_card;

use crate::types::TimelineItem;
use crate::ui_kit as k;
use nsh_base::{MarkdownOptions, text_view};
use nsh_core::prelude::*;
use std::sync::Arc;

pub(super) fn timeline_scroll(st: Store) -> View {
    let st_items = st.clone();
    let st_row = st.clone();
    let st_load_cond = st.clone();
    let st_err_cond = st.clone();
    let st_err_body = st.clone();
    let st_hint_cond = st.clone();
    let st_live = st.clone();
    let st_more_cond = st.clone();
    let st_more_btn = st.clone();
    let scroll_ref = element_ref();
    let scroll_ref_eff = scroll_ref;
    let last_state = stored((String::new(), 0_i64, 0_usize));
    let st_eff = st.clone();

    effect(move || {
        let tid = st_eff.selected_id().get();
        let items = st_eff.timeline().get();
        let n = items.len();
        let tail_seq = items.last().map(|it| it.seq).unwrap_or(0);
        let should_scroll = last_state.with(|cur| {
            let changed = workstation_desktop_core::should_auto_scroll_timeline(
                &cur.0, cur.1, cur.2, &tid, tail_seq, n,
            );
            *cur = (tid.clone(), tail_seq, n);
            changed
        });
        if should_scroll && n > 0 && st_eff.highlighted_event_seq().get_untracked() == 0 {
            scroll_ref_eff.scroll_to_end(true);
        }
    });

    view()
        .flex_1()
        .h_full()
        .w_full()
        .overflow_hidden()
        .child(
            scroll()
                .element_ref(&scroll_ref)
                .w_full()
                .h_full()
                .child(
                    view()
                        .flex_col()
                        .gap(Metric::InsetField.points())
                        .px(k::Space::Xxs.to_points())
                        .py(k::Space::Xxs.to_points())
                        .child(when(
                            {
                                let st_hl_c = st.clone();
                                move || st_hl_c.highlighted_event_seq().get() > 0
                            },
                            {
                                let st_hl_b = st.clone();
                                move || {
                                    let st_hl_lbl = st_hl_b.clone();
                                    let st_hl_clear = st_hl_b.clone();
                                    view()
                                        .w_full()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap(Metric::InsetField.points())
                                        .px(k::Space::Lg.to_points())
                                        .py(k::Space::Md.to_points())
                                        .rounded(Metric::CornerPanel.points())
                                        .bg(Paint::Action.color().opacity(0.12))
                                        .border(Metric::StrokeOutline.points())
                                        .border_color(Paint::Action.color().opacity(0.4))
                                        .test_id("timeline-jump-banner")
                                        .child(
                                            text(move || {
                                                let sq = st_hl_lbl.highlighted_event_seq().get();
                                                k::sh(format!(
                                                    "已定位到搜索匹配事件 #{sq} 附近上下文"
                                                ))
                                            })
                                            .text_size(Metric::TypeSmall.points())
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(Paint::ActionSurface.color()),
                                        )
                                        .child(k::btn_small(
                                            "返回最新",
                                            k::BtnKind::Secondary,
                                            "btn-timeline-jump-latest",
                                            move || {
                                                let tid = st_hl_clear.selected_id().get();
                                                if !tid.is_empty() {
                                                    st_hl_clear.select_task(&tid);
                                                }
                                            },
                                        ))
                                        .into_element()
                                }
                            },
                        ))
                        .child(when(
                            move || st_more_cond.timeline_has_more().get(),
                            move || {
                                let st_load = st_more_btn.clone();
                                let st_lbl = st_more_btn.clone();
                                view()
                                    .w_full()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(Metric::InsetField.points())
                                    .px(k::Space::Lg.to_points())
                                    .py(k::Space::Md.to_points())
                                    .rounded(Metric::CornerPanel.points())
                                    .bg(Paint::InsetPanel.color())
                                    .border(Metric::StrokeOutline.points())
                                    .border_color(Paint::Outline.color())
                                    .test_id("timeline-truncation-banner")
                                    .child(k::text_label(
                                        "当前仅展示最近事件，还有更早的执行历史未加载",
                                        11.5,
                                        Paint::Secondary.color(),
                                    ))
                                    .child(
                                        k::interactive_row("btn-load-older-timeline", move || {
                                            st_load.load_older_timeline();
                                        })
                                        .px(Metric::InsetField.points())
                                        .py(Metric::InsetChip.points())
                                        .rounded(Metric::CornerButton.points())
                                        .bg(Paint::Button.color())
                                        .border(Metric::StrokeOutline.points())
                                        .border_color(Paint::Outline.color())
                                        .hover(|s| s.bg(Paint::ButtonHover.color()))
                                        .child(
                                            text(move || {
                                                if st_lbl.timeline_loading_older().get() {
                                                    k::sh("正在加载更早事件…")
                                                } else {
                                                    k::sh("加载更早事件")
                                                }
                                            })
                                            .text_size(Metric::TypeSmall.points())
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(Paint::Body.color()),
                                        ),
                                    )
                                    .into_element()
                            },
                        ))
                        .child(each(
                            move || st_items.timeline().get().as_ref().clone(),
                            |it: &Arc<TimelineItem>| format!("{}-{}", it.seq, it.ts),
                            move |item: ReadSignal<Arc<TimelineItem>>, _idx: ReadSignal<usize>| -> AnyElement {
                                timeline_row(st_row.clone(), item).into_element()
                            },
                        ))
                        .child(live_stream_bubble(st_live))
                        .child(when(
                            move || {
                                st_load_cond.timeline_state().get().is_loading()
                                    && st_load_cond.timeline().get().is_empty()
                                    && st_load_cond.stream_text().get().is_empty()
                                    && st_load_cond.stream_thought().get().is_empty()
                            },
                            || {
                                k::loading_state("正在加载执行时间线…", "timeline-loading-state")
                                    .into_element()
                            },
                        ))
                        .child(when(
                            move || {
                                st_err_cond.timeline_state().get().is_error()
                                    && st_err_cond.timeline().get().is_empty()
                            },
                            move || {
                                let msg = st_err_body
                                    .timeline_state()
                                    .get()
                                    .error_message()
                                    .unwrap_or("加载失败")
                                    .to_string();
                                let st_retry = st_err_body.clone();
                                k::error_state(
                                    "加载执行时间线失败",
                                    msg,
                                    "重试",
                                    "btn-timeline-retry",
                                    move || st_retry.load_timeline(),
                                )
                                .into_element()
                            },
                        ))
                        .child(when(
                            move || {
                                !st_hint_cond.timeline_state().get().is_loading()
                                    && !st_hint_cond.timeline_state().get().is_error()
                                    && st_hint_cond.timeline().get().is_empty()
                                    && st_hint_cond.stream_text().get().is_empty()
                                    && st_hint_cond.stream_thought().get().is_empty()
                            },
                            move || {
                                view()
                                    .py(Metric::InsetHero.points())
                                    .items_center()
                                    .gap(k::Space::Md.to_points())
                                    .child(k::brand_tile(44.0))
                                    .child(k::text_label("Super-agent 尚未产生执行事件", 13.0, Paint::Secondary.color()))
                                    .child(k::text_label("发起任务后，Agent 输出、工具调用、独立验收与自修复过程会实时呈现在这里", 11.5, Paint::Hint.color()))
                                    .into_element()
                            },
                        )),
                ),
        )
}

fn static_md_opts() -> MarkdownOptions {
    MarkdownOptions {
        streaming: false,
        math: false,
        ..Default::default()
    }
}

fn resolve_checkpoint(st: &Store, it: &TimelineItem) -> Option<crate::types::Checkpoint> {
    st.checkpoint_by_id(&it.checkpoint_id).or_else(|| {
        if it.checkpoint_id.is_empty() {
            None
        } else {
            Some(crate::types::Checkpoint {
                id: it.checkpoint_id.clone(),
                task_id: st.selected_id().get(),
                run_id: String::new(),
                attempt: it.attempt,
                tree_oid: String::new(),
                tree_hash: it.tree_hash.clone(),
                ref_name: String::new(),
                created_at: it.ts,
            })
        }
    })
}
