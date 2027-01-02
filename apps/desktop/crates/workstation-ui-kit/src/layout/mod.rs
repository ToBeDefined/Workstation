mod roles;
use crate::tokens as t;
use nsh_core::prelude::*;
pub use roles::{Metric, Paint};

/// Semantic spacing scale mapped strictly to design tokens (`t::spacing::*`).
///
/// Views MUST pass `Space` variants instead of raw `f32` pixel values so visual
/// density can be tuned centrally in L0/L1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Space {
    None,
    Xxs,
    Xs,
    Sm,
    Md,
    Lg,
    Xl,
    Xxl,
    Xxxl,
}

impl Space {
    pub const fn px_value(self) -> f32 {
        match self {
            Self::None => t::spacing::NONE,
            Self::Xxs => t::spacing::XXS,
            Self::Xs => t::spacing::XS,
            Self::Sm => t::spacing::SM,
            Self::Md => t::spacing::MD,
            Self::Lg => t::spacing::LG,
            Self::Xl => t::spacing::XL,
            Self::Xxl => t::spacing::XXL,
            Self::Xxxl => t::spacing::XXXL,
        }
    }

    pub fn to_points(self) -> Points {
        px(self.px_value())
    }
}

/// Semantic surface elevation and border hierarchy (`TOK-04` de-boxing discipline).
///
/// Prefer subtle surface contrast (`Canvas` vs `Sidebar` vs `Panel` vs `Sunken`)
/// over stacking heavy solid borders on every nested box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceTone {
    Canvas,
    Sidebar,
    Panel,
    Elevated,
    Sunken,
    Gate,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct SurfaceStyle {
    bg: AdaptiveColor,
    border_width: f32,
    border_color: Option<AdaptiveColor>,
    radius: f32,
    shadow_sm: bool,
    continuous_curve: bool,
}

fn surface_style(tone: SurfaceTone) -> SurfaceStyle {
    match tone {
        SurfaceTone::Canvas => SurfaceStyle {
            bg: t::bg(),
            border_width: 0.0,
            border_color: None,
            radius: 0.0,
            shadow_sm: false,
            continuous_curve: false,
        },
        SurfaceTone::Sidebar => SurfaceStyle {
            bg: t::bg_side(),
            border_width: 0.0,
            border_color: None,
            radius: 0.0,
            shadow_sm: false,
            continuous_curve: false,
        },
        SurfaceTone::Panel => SurfaceStyle {
            bg: t::card(),
            border_width: 1.0,
            border_color: Some(t::hairline()),
            radius: t::radii::CARD_SM,
            shadow_sm: false,
            continuous_curve: true,
        },
        SurfaceTone::Elevated => SurfaceStyle {
            bg: t::card(),
            border_width: 1.0,
            border_color: Some(t::border()),
            radius: t::radii::CARD,
            shadow_sm: true,
            continuous_curve: true,
        },
        SurfaceTone::Sunken => SurfaceStyle {
            bg: t::well(),
            border_width: 1.0,
            border_color: Some(t::hairline()),
            radius: t::radii::CONTROL,
            shadow_sm: false,
            continuous_curve: false,
        },
        SurfaceTone::Gate => SurfaceStyle {
            bg: t::gate_card_bg(),
            border_width: 1.0,
            border_color: Some(t::warn().opacity(0.45)),
            radius: t::radii::CARD,
            shadow_sm: false,
            continuous_curve: true,
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DividerWeight {
    Hairline,
    Subtle,
    Strong,
}

fn divider_color(weight: DividerWeight) -> AdaptiveColor {
    match weight {
        DividerWeight::Hairline => t::hairline(),
        DividerWeight::Subtle => t::border().opacity(0.55),
        DividerWeight::Strong => t::border(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitSidebarWidth {
    Narrow,
    Default,
    Wide,
}

impl SplitSidebarWidth {
    pub const fn px_value(self) -> f32 {
        match self {
            Self::Narrow => 220.0,
            Self::Default => 268.0,
            Self::Wide => 320.0,
        }
    }
}

pub fn vstack(gap: Space) -> View {
    view().flex_col().gap(gap.to_points())
}

pub fn hstack(gap: Space) -> View {
    view().flex_row().items_center().gap(gap.to_points())
}

pub fn cluster(gap: Space) -> View {
    view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(gap.to_points())
}

pub fn surface_box(tone: SurfaceTone, pad: Space) -> View {
    let style = surface_style(tone);
    let mut v = view().bg(style.bg).p(pad.to_points());
    if style.radius > 0.0 {
        v = v.rounded(px(style.radius));
    }
    if style.continuous_curve {
        v = v.border_curve(BorderCurve::Continuous);
    }
    if let Some(color) = style.border_color
        && style.border_width > 0.0
    {
        v = v.border(px(style.border_width)).border_color(color);
    }
    if style.shadow_sm {
        v = v.shadow_sm();
    }
    v
}

pub fn scroll_area(pad: Space) -> Scroll {
    scroll().flex_1().h_full().w_full().p(pad.to_points())
}

pub fn split_pane(sidebar_width: SplitSidebarWidth, sidebar: AnyElement, main: AnyElement) -> View {
    view()
        .flex_1()
        .w_full()
        .h_full()
        .flex_row()
        .overflow_hidden()
        .child(
            view()
                .w(px(sidebar_width.px_value()))
                .h_full()
                .flex_none()
                .bg(t::bg_side())
                .child(sidebar),
        )
        .child(v_divider(DividerWeight::Hairline))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .overflow_hidden()
                .bg(t::bg())
                .child(main),
        )
}

pub fn spacer() -> View {
    view().flex_1()
}

pub fn h_divider(weight: DividerWeight) -> View {
    view().w_full().h(px(1.0)).bg(divider_color(weight))
}

pub fn v_divider(weight: DividerWeight) -> View {
    view().h_full().w(px(1.0)).bg(divider_color(weight))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_scale_matches_design_tokens() {
        assert_eq!(Space::None.px_value(), t::spacing::NONE);
        assert_eq!(Space::Xxs.px_value(), t::spacing::XXS);
        assert_eq!(Space::Xs.px_value(), t::spacing::XS);
        assert_eq!(Space::Sm.px_value(), t::spacing::SM);
        assert_eq!(Space::Md.px_value(), t::spacing::MD);
        assert_eq!(Space::Lg.px_value(), t::spacing::LG);
        assert_eq!(Space::Xl.px_value(), t::spacing::XL);
        assert_eq!(Space::Xxl.px_value(), t::spacing::XXL);
        assert_eq!(Space::Xxxl.px_value(), t::spacing::XXXL);
    }

    #[test]
    fn surface_tones_apply_deboxing_hierarchy() {
        let canvas = surface_style(SurfaceTone::Canvas);
        let sidebar = surface_style(SurfaceTone::Sidebar);
        let panel = surface_style(SurfaceTone::Panel);
        let elevated = surface_style(SurfaceTone::Elevated);
        let sunken = surface_style(SurfaceTone::Sunken);
        let gate = surface_style(SurfaceTone::Gate);

        assert_eq!(canvas.border_width, 0.0);
        assert!(canvas.border_color.is_none());
        assert_eq!(sidebar.border_width, 0.0);
        assert!(sidebar.border_color.is_none());
        assert_eq!(panel.border_width, 1.0);
        assert!(!panel.shadow_sm);
        assert!(elevated.shadow_sm);
        assert_eq!(elevated.radius, t::radii::CARD);
        assert_eq!(sunken.radius, t::radii::CONTROL);
        assert_eq!(gate.radius, t::radii::CARD);
    }

    #[test]
    fn split_sidebar_widths_are_strictly_ordered() {
        assert!(SplitSidebarWidth::Narrow.px_value() < SplitSidebarWidth::Default.px_value());
        assert!(SplitSidebarWidth::Default.px_value() < SplitSidebarWidth::Wide.px_value());
    }

    #[test]
    fn layout_builders_construct_without_panicking() {
        let _ = vstack(Space::Md);
        let _ = hstack(Space::Sm);
        let _ = cluster(Space::Xs);
        let _ = surface_box(SurfaceTone::Canvas, Space::None);
        let _ = surface_box(SurfaceTone::Elevated, Space::Lg);
        let _ = scroll_area(Space::Xl);
        let _ = split_pane(
            SplitSidebarWidth::Default,
            vstack(Space::Sm).into_element(),
            vstack(Space::Md).into_element(),
        );
        let _ = spacer();
        let _ = h_divider(DividerWeight::Hairline);
        let _ = v_divider(DividerWeight::Strong);
    }
}
