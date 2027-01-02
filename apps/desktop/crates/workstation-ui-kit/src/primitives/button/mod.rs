use crate::tokens as t;
use nsh_core::prelude::*;
use nsh_core::{AccessibilityState, Checked};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtnKind {
    Primary,
    Secondary,
    Ghost,
    Danger,
    Ok,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BtnSize {
    Regular,
    Small,
}

impl BtnSize {
    fn metrics(self) -> (f32, Points, Points) {
        match self {
            Self::Regular => (t::typography::SIZE_CONTROL, px(13.0), px(7.0)),
            Self::Small => (t::typography::SIZE_SM, px(10.0), px(5.0)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct BtnColors {
    base_bg: AdaptiveColor,
    hover_bg: AdaptiveColor,
    fg: AdaptiveColor,
    border: AdaptiveColor,
    weight: FontWeight,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct BtnLoadingState {
    disabled: bool,
    opacity: f32,
    allows_hover: bool,
    allows_active: bool,
    allows_press: bool,
    accessibility: AccessibilityState,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct TabColors {
    border: AdaptiveColor,
    text: AdaptiveColor,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ToggleColors {
    bg: AdaptiveColor,
    border: AdaptiveColor,
    text: AdaptiveColor,
}

fn resolve_test_id(test_id: &str) -> Option<&str> {
    if test_id.is_empty() {
        None
    } else {
        Some(test_id)
    }
}

fn btn_loading_state(busy: bool) -> BtnLoadingState {
    BtnLoadingState {
        disabled: busy,
        opacity: if busy { 0.60_f32 } else { 1.0_f32 },
        allows_hover: !busy,
        allows_active: !busy,
        allows_press: !busy,
        accessibility: AccessibilityState {
            busy,
            disabled: busy,
            ..Default::default()
        },
    }
}

fn btn_loading_label(busy: bool, label: &SharedString, busy_label: &SharedString) -> SharedString {
    if busy {
        busy_label.clone()
    } else {
        label.clone()
    }
}

fn tab_btn_role() -> AccessibilityRole {
    AccessibilityRole::Tab
}

fn tab_btn_colors(active: bool) -> TabColors {
    TabColors {
        border: if active {
            t::accent()
        } else {
            t::hover_tint(0.0)
        },
        text: if active {
            t::accent_soft()
        } else {
            t::text_sec()
        },
    }
}

fn toggle_btn_a11y_state(active: bool) -> AccessibilityState {
    AccessibilityState {
        pressed: Some(if active {
            Checked::True
        } else {
            Checked::False
        }),
        ..Default::default()
    }
}

fn toggle_btn_colors(active: bool) -> ToggleColors {
    ToggleColors {
        bg: if active {
            t::seg_active()
        } else {
            t::btn_sec()
        },
        border: if active {
            t::accent_soft()
        } else {
            t::border()
        },
        text: if active {
            t::accent_soft()
        } else {
            t::text_sec()
        },
    }
}

fn btn_colors(kind: BtnKind) -> BtnColors {
    BtnColors {
        base_bg: match kind {
            BtnKind::Primary => t::accent(),
            BtnKind::Secondary => t::btn_sec(),
            BtnKind::Ghost => t::hover_tint(0.0),
            BtnKind::Danger => t::bad().opacity(0.10),
            BtnKind::Ok => t::ok().opacity(0.12),
        },
        hover_bg: match kind {
            BtnKind::Primary => t::accent_hover(),
            BtnKind::Secondary => t::btn_sec_hover(),
            BtnKind::Ghost => t::hover_tint(0.065),
            BtnKind::Danger => t::bad().opacity(0.19),
            BtnKind::Ok => t::ok().opacity(0.21),
        },
        fg: match kind {
            BtnKind::Primary => t::accent_ink(),
            BtnKind::Secondary => t::text(),
            BtnKind::Ghost => t::text_sec(),
            BtnKind::Danger => t::tone_color("bad"),
            BtnKind::Ok => t::tone_color("ok"),
        },
        border: match kind {
            BtnKind::Primary => t::primary_border(),
            BtnKind::Secondary => t::border(),
            BtnKind::Ghost => t::hover_tint(0.0),
            BtnKind::Danger => t::bad().opacity(0.25),
            BtnKind::Ok => t::ok().opacity(0.28),
        },
        weight: match kind {
            BtnKind::Primary => FontWeight::SEMIBOLD,
            _ => FontWeight::MEDIUM,
        },
    }
}

fn chip_button_colors(selected: bool) -> ToggleColors {
    ToggleColors {
        bg: if selected {
            t::seg_active()
        } else {
            t::hover_tint(0.0)
        },
        border: if selected {
            t::accent().opacity(0.5)
        } else {
            t::hairline()
        },
        text: if selected {
            t::accent_soft()
        } else {
            t::text_muted()
        },
    }
}

fn toggle_chip_colors(selected: bool) -> ToggleColors {
    ToggleColors {
        bg: if selected {
            t::accent().opacity(0.22)
        } else {
            t::card()
        },
        border: if selected { t::accent() } else { t::border() },
        text: if selected {
            t::accent_soft()
        } else {
            t::text_sec()
        },
    }
}

fn toggle_chip_glyph(selected: bool) -> &'static str {
    if selected { "✓" } else { "○" }
}

fn toggle_chip_glyph_color(selected: bool) -> AdaptiveColor {
    if selected {
        t::accent_soft()
    } else {
        t::text_muted()
    }
}

fn action_chip_async_state(disabled: bool) -> (f32, AccessibilityState) {
    (
        if disabled { 0.45_f32 } else { 1.0_f32 },
        AccessibilityState {
            busy: disabled,
            disabled,
            ..Default::default()
        },
    )
}

fn async_action_state(disabled: bool, has_busy_label: bool) -> (f32, AccessibilityState) {
    (
        if disabled { 0.55_f32 } else { 1.0_f32 },
        AccessibilityState {
            busy: has_busy_label && disabled,
            disabled,
            ..Default::default()
        },
    )
}

fn disclosure_btn_colors(expanded: bool) -> ToggleColors {
    toggle_btn_colors(expanded)
}

mod basic;
mod chip;
mod icon_tab;

pub use basic::*;
pub use chip::*;
pub use icon_tab::*;

#[cfg(test)]
mod tests;
