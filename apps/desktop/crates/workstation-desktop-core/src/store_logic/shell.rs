pub fn mission_status_rank(status: &str) -> u8 {
    match status {
        "waiting_gate" => 0,
        "running" | "repairing" | "verifying" => 1,
        "ready" | "queued" | "queued_lease" | "paused" => 2,
        "failed" | "stagnated" => 3,
        "done" | "succeeded" | "completed" | "cancelled" | "canceled" => 4,
        _ => 2,
    }
}

pub trait SidebarMissionSortKey {
    fn sort_status(&self) -> &str;
    fn sort_updated_at(&self) -> i64;
    fn sort_attempt(&self) -> i64;
}

pub fn sort_missions_for_sidebar<T: SidebarMissionSortKey>(mut missions: Vec<T>) -> Vec<T> {
    missions.sort_by(|a, b| {
        mission_status_rank(a.sort_status())
            .cmp(&mission_status_rank(b.sort_status()))
            .then_with(|| b.sort_updated_at().cmp(&a.sort_updated_at()))
            .then_with(|| b.sort_attempt().cmp(&a.sort_attempt()))
    });
    missions
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnterAction {
    OmniLaunch,
    ComposerLaunch,
    SteerSubmit,
    None,
}

pub fn resolve_mod_enter_action(
    omni_open: bool,
    composer_open: bool,
    active_tab: &str,
    has_task: bool,
) -> EnterAction {
    if omni_open {
        EnterAction::OmniLaunch
    } else if composer_open {
        EnterAction::ComposerLaunch
    } else if active_tab == "task" && has_task {
        EnterAction::SteerSubmit
    } else {
        EnterAction::None
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShellModalState {
    pub cancel_modal_open: bool,
    pub shortcuts_modal_open: bool,
    pub theme_modal_open: bool,
    pub omni_open: bool,
    pub composer_open: bool,
    pub step_up_open: bool,
    pub mr_draft_open: bool,
    pub shot_zoom_open: bool,
    pub wf_node_modal_open: bool,
    pub wf_remove_open: bool,
    pub rewind_modal_open: bool,
    pub fork_modal_open: bool,
    pub diff_discard_open: bool,
    pub workflow_studio_active: bool,
    pub studio_blocking_modal: bool,
}

impl ShellModalState {
    /// Returns true when any desktop modal or Workflow Studio blocking modal is open,
    /// which must block `mod+enter` steer submission and single-key global shortcuts.
    pub fn has_blocking_modal(&self) -> bool {
        self.cancel_modal_open
            || self.shortcuts_modal_open
            || self.theme_modal_open
            || self.omni_open
            || self.composer_open
            || self.step_up_open
            || self.mr_draft_open
            || self.shot_zoom_open
            || self.wf_node_modal_open
            || self.wf_remove_open
            || self.rewind_modal_open
            || self.fork_modal_open
            || self.diff_discard_open
            || self.studio_blocking_modal
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscapeAction {
    DismissCancelModal,
    CloseShortcutsModal,
    CloseThemeModal,
    CloseOmni,
    CloseComposer,
    CloseStepUp,
    CloseMrDraft,
    CloseShotZoom,
    CloseWfNodeModal,
    CancelWfRemove,
    CancelRewind,
    CancelFork,
    CancelDiscardDiffFile,
    WorkflowStudio,
    None,
}

pub fn resolve_escape_action(state: ShellModalState) -> EscapeAction {
    if state.cancel_modal_open {
        EscapeAction::DismissCancelModal
    } else if state.shortcuts_modal_open {
        EscapeAction::CloseShortcutsModal
    } else if state.theme_modal_open {
        EscapeAction::CloseThemeModal
    } else if state.omni_open {
        EscapeAction::CloseOmni
    } else if state.composer_open {
        EscapeAction::CloseComposer
    } else if state.step_up_open {
        EscapeAction::CloseStepUp
    } else if state.mr_draft_open {
        EscapeAction::CloseMrDraft
    } else if state.shot_zoom_open {
        EscapeAction::CloseShotZoom
    } else if state.wf_node_modal_open {
        EscapeAction::CloseWfNodeModal
    } else if state.wf_remove_open {
        EscapeAction::CancelWfRemove
    } else if state.rewind_modal_open {
        EscapeAction::CancelRewind
    } else if state.fork_modal_open {
        EscapeAction::CancelFork
    } else if state.diff_discard_open {
        EscapeAction::CancelDiscardDiffFile
    } else if state.workflow_studio_active || state.studio_blocking_modal {
        EscapeAction::WorkflowStudio
    } else {
        EscapeAction::None
    }
}

/// Resolves single-key `1`–`5` task detail sub-tab shortcuts when on the task workspace
/// with an active task and no blocking modal open.
pub fn resolve_detail_tab_shortcut(
    key: &str,
    effective_tab: &str,
    has_task: bool,
    modal_state: ShellModalState,
) -> Option<&'static str> {
    if effective_tab != "task" || !has_task || modal_state.has_blocking_modal() {
        return None;
    }
    match key {
        "1" => Some("session"),
        "2" => Some("changes"),
        "3" => Some("verify"),
        "4" => Some("context"),
        "5" => Some("terminal"),
        _ => None,
    }
}
