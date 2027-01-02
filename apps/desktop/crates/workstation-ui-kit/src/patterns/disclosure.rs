use nsh_core::prelude::*;

/// Pure local UI disclosure state for collapsible panels, drawers, and menus.
///
/// Centralizing `.set(...)` mutations inside `workstation-ui-kit` keeps
/// presenter views strictly free of raw signal writes.
#[derive(Clone, Copy)]
pub struct DisclosureState {
    open: Signal<bool>,
}

impl DisclosureState {
    pub fn new(initial: bool) -> Self {
        Self {
            open: signal(initial),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    pub fn read_signal(&self) -> ReadSignal<bool> {
        self.open.read_only()
    }

    pub fn toggle(&self) {
        self.open.set(!self.open.get());
    }

    pub fn open(&self) {
        self.open.set(true);
    }

    pub fn close(&self) {
        self.open.set(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disclosure_state_toggles_opens_and_closes_under_reactive_runtime() {
        let rt = nsh_core::element::reactive::Runtime::default();
        let _guard = rt.enter();

        let state = DisclosureState::new(false);
        assert!(!state.is_open());
        assert!(!state.read_signal().get());

        state.toggle();
        assert!(state.is_open());

        state.toggle();
        assert!(!state.is_open());

        state.open();
        assert!(state.is_open());
        state.open();
        assert!(state.is_open());

        state.close();
        assert!(!state.is_open());
    }
}
