use crate::state::{DesktopIntent, Store};
use crate::ui_kit as k;
use nsh_core::prelude::*;

mod artifacts;
mod dag;
mod plan_rules;

use artifacts::{capsule_view, hypotheses_view, verifications_view};
use dag::dag_view;
use plan_rules::{plan_view, rules_view};

pub fn context_tab(st: Store) -> View {
    let st_sub = st.clone();
    view()
        .flex_1()
        .h_full()
        .flex_col()
        .gap(px(10.0))
        .child(view().flex_row().items_center().child(k::select_pills(
            &[
                ("plan", "计划与工作单元"),
                ("hypotheses", "假设与决策"),
                ("dag", "工作流 DAG"),
                ("verify", "独立验收记录"),
                ("capsule", "跨 Harness 胶囊"),
                ("rules", "规则与 MCP"),
            ],
            st.ctx_subtab(),
            move |v| {
                st_sub.dispatch(DesktopIntent::SetCtxSubtab(v));
            },
            "ctx-sub-",
        )))
        .child(context_router(st))
}

fn context_router(st: Store) -> AnyElement {
    let tab = st.ctx_subtab();
    let s1 = st.clone();
    let s2 = st.clone();
    let s3 = st.clone();
    let s4 = st.clone();
    let s5 = st.clone();
    let s6 = st.clone();
    view()
        .flex_1()
        .h_full()
        .child(when(
            move || tab.get() == "plan",
            move || plan_view(s1.clone()).into_element(),
        ))
        .child(when(
            move || tab.get() == "hypotheses",
            move || hypotheses_view(s2.clone()).into_element(),
        ))
        .child(when(
            move || tab.get() == "dag",
            move || dag_view(s3.clone()).into_element(),
        ))
        .child(when(
            move || tab.get() == "verify",
            move || verifications_view(s4.clone()).into_element(),
        ))
        .child(when(
            move || tab.get() == "capsule",
            move || capsule_view(s5.clone()).into_element(),
        ))
        .child(when(
            move || tab.get() == "rules",
            move || rules_view(s6.clone()).into_element(),
        ))
        .into_element()
}
