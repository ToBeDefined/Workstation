mod composer;
mod confirm;
mod draft_mr;
mod omni;
mod workflow;

use composer::new_task_composer;
use confirm::{cancel_confirm_modal, fork_confirm_modal, rewind_confirm_modal};
use draft_mr::draft_mr_modal;
use omni::{omni_modal, shortcuts_cheatsheet_modal};
use workflow::{wf_node_modal, wf_remove_modal};

use crate::state::Store;
use nsh_core::prelude::*;

pub fn all_modals(st: Store) -> Vec<AnyElement> {
    let mut out = vec![
        super::theme_picker::theme_modal(st.clone()),
        shortcuts_cheatsheet_modal(st.clone()),
        new_task_composer(st.clone()),
        omni_modal(st.clone()),
        draft_mr_modal(st.clone()),
        super::settings::step_up_modal(st.clone()),
        super::pool_mobile::shot_zoom_modal(st.clone()),
        wf_node_modal(st.clone()),
        wf_remove_modal(st.clone()),
        rewind_confirm_modal(st.clone()),
        fork_confirm_modal(st.clone()),
        cancel_confirm_modal(st.clone()),
    ];
    out.extend(super::studio_modals::studio_modals_for_window(
        st.clone(),
        "main",
    ));
    out
}
