use crate::state::Store;
use crate::theme as t;
use crate::ui_kit as k;
use nsh_core::prelude::*;

pub(crate) fn pipeline_now(st: &Store) -> [crate::store_logic::StageState; 4] {
    let l = st.ledger().get();
    let sel = st.selected_id().get();
    let status_owned;
    let status: &str = if !l.task.status.is_empty() {
        &l.task.status
    } else {
        let ov = st.overview().get();
        status_owned = ov
            .missions
            .iter()
            .find(|m| m.id == sel)
            .map(|m| m.status.clone())
            .unwrap_or_default();
        &status_owned
    };
    let effective_plan_phase = if l.open_gates.iter().any(|g| g.kind == "plan_approval") {
        Some("awaiting_plan_approval")
    } else {
        l.task.plan_phase.as_deref()
    };
    if let Some(g) = l.open_gates.first() {
        let mut hint =
            String::with_capacity(l.phase_text.len() + g.title.len() + g.summary.len() + 2);
        hint.push_str(&l.phase_text);
        hint.push(' ');
        hint.push_str(&g.title);
        hint.push(' ');
        hint.push_str(&g.summary);
        crate::store_logic::mission_pipeline_with_plan(status, &hint, effective_plan_phase)
    } else {
        crate::store_logic::mission_pipeline_with_plan(status, &l.phase_text, effective_plan_phase)
    }
}

fn node_colors(
    s: crate::store_logic::StageState,
) -> (AdaptiveColor, AdaptiveColor, AdaptiveColor, String) {
    use crate::store_logic::StageState::*;
    match s {
        Done => (
            t::ok().opacity(0.14),
            t::ok().opacity(0.5),
            t::tone_color("ok"),
            "✓".to_string(),
        ),
        Active => (t::accent(), t::accent(), t::accent_ink(), String::new()),
        Failed => (
            t::bad().opacity(0.14),
            t::bad().opacity(0.5),
            t::tone_color("bad"),
            "!".to_string(),
        ),
        Blocked => (
            t::warn().opacity(0.14),
            t::warn().opacity(0.6),
            t::warn(),
            "◆".to_string(),
        ),
        Pending => (t::sub_card(), t::border(), t::text_muted(), String::new()),
    }
}

pub(super) fn pipeline_rail(st: Store) -> View {
    use crate::store_logic::{PIPELINE_STAGE_LABELS, StageState};
    let mut row = view().flex_row().items_center();
    for (i, label) in PIPELINE_STAGE_LABELS.iter().enumerate() {
        if i > 0 {
            let st_conn = st.clone();
            row = row.child(view().w(px(26.0)).h(px(2.0)).rounded_full().mx(px(8.0)).bg(
                move || {
                    if pipeline_now(&st_conn)[i - 1] == StageState::Done {
                        t::ok().opacity(0.55)
                    } else {
                        t::border()
                    }
                },
            ));
        }
        let st_nb = st.clone();
        let st_nbg = st.clone();
        let st_nt = st.clone();
        let st_ntc = st.clone();
        let st_lbl = st.clone();
        row = row.child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(
                    view()
                        .w(px(20.0))
                        .h(px(20.0))
                        .rounded_full()
                        .items_center()
                        .justify_center()
                        .bg(move || node_colors(pipeline_now(&st_nbg)[i]).0)
                        .border(px(1.0))
                        .border_color(move || node_colors(pipeline_now(&st_nb)[i]).1)
                        .child(
                            text(move || match pipeline_now(&st_nt)[i] {
                                StageState::Done => k::sh("✓"),
                                StageState::Failed => k::sh("!"),
                                StageState::Blocked => k::sh("◆"),
                                _ => k::sh(format!("{}", i + 1)),
                            })
                            .text_size(px(9.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(move || node_colors(pipeline_now(&st_ntc)[i]).2),
                        ),
                )
                .child(
                    text((*label).to_string())
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || match pipeline_now(&st_lbl)[i] {
                            StageState::Active => t::accent_soft(),
                            StageState::Done => t::text_sec(),
                            StageState::Blocked => t::warn(),
                            StageState::Failed => t::tone_color("bad"),
                            StageState::Pending => t::text_muted(),
                        }),
                ),
        );
    }
    row
}
