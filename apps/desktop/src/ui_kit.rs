// Re-export pure UI layout, primitives, composites, and patterns from `workstation-ui-kit`.
pub use workstation_ui_kit::{composites::*, layout::*, patterns::*, primitives::*};

use nsh_core::prelude::View;

/// App-level wrapper around `workstation_ui_kit::patterns::status_badge_dynamic`
/// that maps Workstation task status strings to tones and localized labels.
pub fn status_pill_dynamic(status_fn: impl Fn() -> String + 'static) -> View {
    let sf = std::rc::Rc::new(status_fn);
    let sf_tone = sf.clone();
    workstation_ui_kit::patterns::status_badge_dynamic(
        move || crate::types::status_tone(&sf_tone()),
        move || crate::types::status_label_zh(&sf()),
    )
}
