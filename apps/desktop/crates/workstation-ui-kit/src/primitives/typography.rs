use crate::tokens as t;
use nsh_core::prelude::*;

pub fn sh(s: impl Into<String>) -> SharedString {
    s.into().into()
}

pub fn some_sh(s: impl Into<String>) -> Option<SharedString> {
    Some(SharedString::from(s.into()))
}

pub fn text_label(s: impl Into<SharedString>, size: f32, color: AdaptiveColor) -> Text {
    text(s.into())
        .text_size(px(size))
        .text_color(color)
        .line_height(px(size * t::typography::LINE_HEIGHT_NORMAL))
}

pub fn mono_label(s: impl Into<SharedString>, size: f32, color: AdaptiveColor) -> Text {
    text(s.into())
        .text_size(px(size))
        .text_color(color)
        .font_family(t::typography::FONT_MONO_COMPACT)
}

pub fn heading_level_for_size(size: f32) -> u32 {
    if size >= 15.0 {
        1
    } else if size >= 13.5 {
        2
    } else {
        3
    }
}

pub fn heading_level(s: impl Into<SharedString>, size: f32, level: u32) -> Text {
    text(s.into())
        .role(AccessibilityRole::Header)
        .accessibility_level(level)
        .text_size(px(size))
        .text_color(t::text())
        .font_weight(FontWeight::SEMIBOLD)
        .line_height(px(size * t::typography::LINE_HEIGHT_TIGHT))
}

pub fn heading(s: impl Into<SharedString>, size: f32) -> Text {
    heading_level(s, size, heading_level_for_size(size))
}

pub fn text_label_dyn(
    label: impl IntoReactive<SharedString>,
    size: f32,
    color: AdaptiveColor,
) -> Text {
    text(label)
        .text_size(px(size))
        .text_color(color)
        .font_weight(FontWeight::MEDIUM)
        .line_height(px(size * t::typography::LINE_HEIGHT_SNUG))
}

pub fn kbd_hint(label: &str) -> View {
    view()
        .px(px(5.0))
        .py(px(1.0))
        .rounded(px(t::radii::CHIP))
        .bg(t::hover_tint(0.05))
        .border(px(1.0))
        .border_color(t::hairline())
        .flex_none()
        .child(mono_label(
            label.to_string(),
            t::typography::SIZE_XS,
            t::text_muted(),
        ))
}

pub fn field_label(label: impl Into<SharedString>) -> Text {
    text(label.into())
        .text_size(px(t::typography::SIZE_SM))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t::text_sec())
}

/// Semantic typography role so views stop hardcoding `text_size(px(...))`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextRole {
    Display,
    PageTitle,
    SectionTitle,
    Body,
    BodyStrong,
    Caption,
    Muted,
    Code,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct TextRoleStyle {
    size: f32,
    weight: FontWeight,
    line_height_ratio: f32,
    heading_level: Option<u32>,
    monospace: bool,
}

fn text_role_style(role: TextRole) -> TextRoleStyle {
    match role {
        TextRole::Display => TextRoleStyle {
            size: t::typography::SIZE_XXL,
            weight: FontWeight::BOLD,
            line_height_ratio: t::typography::LINE_HEIGHT_TIGHT,
            heading_level: Some(1),
            monospace: false,
        },
        TextRole::PageTitle => TextRoleStyle {
            size: t::typography::SIZE_XL,
            weight: FontWeight::SEMIBOLD,
            line_height_ratio: t::typography::LINE_HEIGHT_TIGHT,
            heading_level: Some(1),
            monospace: false,
        },
        TextRole::SectionTitle => TextRoleStyle {
            size: t::typography::SIZE_LG,
            weight: FontWeight::SEMIBOLD,
            line_height_ratio: t::typography::LINE_HEIGHT_TIGHT,
            heading_level: Some(2),
            monospace: false,
        },
        TextRole::Body => TextRoleStyle {
            size: t::typography::SIZE_BASE,
            weight: FontWeight::NORMAL,
            line_height_ratio: t::typography::LINE_HEIGHT_NORMAL,
            heading_level: None,
            monospace: false,
        },
        TextRole::BodyStrong => TextRoleStyle {
            size: t::typography::SIZE_BASE,
            weight: FontWeight::SEMIBOLD,
            line_height_ratio: t::typography::LINE_HEIGHT_NORMAL,
            heading_level: None,
            monospace: false,
        },
        TextRole::Caption => TextRoleStyle {
            size: t::typography::SIZE_SM,
            weight: FontWeight::MEDIUM,
            line_height_ratio: t::typography::LINE_HEIGHT_SNUG,
            heading_level: None,
            monospace: false,
        },
        TextRole::Muted => TextRoleStyle {
            size: t::typography::SIZE_MD,
            weight: FontWeight::NORMAL,
            line_height_ratio: t::typography::LINE_HEIGHT_NORMAL,
            heading_level: None,
            monospace: false,
        },
        TextRole::Code => TextRoleStyle {
            size: t::typography::SIZE_MD,
            weight: FontWeight::NORMAL,
            line_height_ratio: t::typography::LINE_HEIGHT_RELAXED,
            heading_level: None,
            monospace: true,
        },
    }
}

fn text_role_color(role: TextRole) -> AdaptiveColor {
    match role {
        TextRole::Display | TextRole::PageTitle | TextRole::SectionTitle | TextRole::BodyStrong => {
            t::text()
        }
        TextRole::Body | TextRole::Caption => t::text_sec(),
        TextRole::Muted => t::text_muted(),
        TextRole::Code => t::code_fg(),
    }
}

fn apply_text_role(mut el: Text, role: TextRole) -> Text {
    let style = text_role_style(role);
    el = el
        .text_size(px(style.size))
        .font_weight(style.weight)
        .line_height(px(style.size * style.line_height_ratio))
        .text_color(text_role_color(role));
    if style.monospace {
        el = el.font_family(t::typography::FONT_MONO_COMPACT);
    }
    if let Some(level) = style.heading_level {
        el = el
            .role(AccessibilityRole::Header)
            .accessibility_level(level);
    }
    el
}

pub fn ui_text(content: impl Into<SharedString>, role: TextRole) -> Text {
    apply_text_role(text(content.into()), role)
}

pub fn ui_text_dyn(content: impl IntoReactive<SharedString>, role: TextRole) -> Text {
    apply_text_role(text(content), role)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_string_helpers_preserve_text() {
        assert_eq!(sh("workstation").as_ref(), "workstation");
        assert_eq!(some_sh("ready").as_deref(), Some("ready"));
    }

    #[test]
    fn heading_level_maps_font_sizes_to_semantic_outline() {
        assert_eq!(heading_level_for_size(18.0), 1);
        assert_eq!(heading_level_for_size(15.0), 1);
        assert_eq!(heading_level_for_size(14.9), 2);
        assert_eq!(heading_level_for_size(14.0), 2);
        assert_eq!(heading_level_for_size(13.5), 2);
        assert_eq!(heading_level_for_size(13.4), 3);
        assert_eq!(heading_level_for_size(12.0), 3);
    }

    #[test]
    fn text_roles_assign_expected_sizes_levels_and_monospace() {
        let display = text_role_style(TextRole::Display);
        let page = text_role_style(TextRole::PageTitle);
        let section = text_role_style(TextRole::SectionTitle);
        let body = text_role_style(TextRole::Body);
        let caption = text_role_style(TextRole::Caption);
        let code = text_role_style(TextRole::Code);

        assert_eq!(display.size, t::typography::SIZE_XXL);
        assert_eq!(display.heading_level, Some(1));
        assert_eq!(page.size, t::typography::SIZE_XL);
        assert_eq!(page.heading_level, Some(1));
        assert_eq!(section.size, t::typography::SIZE_LG);
        assert_eq!(section.heading_level, Some(2));
        assert_eq!(body.heading_level, None);
        assert_eq!(caption.size, t::typography::SIZE_SM);
        assert!(code.monospace);
        assert!(!body.monospace);
    }

    #[test]
    fn typography_builders_construct_semantic_labels_and_headings() {
        let _ = text_label("Body", 12.0, t::text());
        let _ = mono_label("code()", 11.0, t::text_sec());
        let _ = heading("Main Title", 16.0);
        let _ = heading_level("Section", 14.0, 2);
        let _ = text_label_dyn("Dynamic", 12.0, t::text_muted());
        let _ = kbd_hint("⌘K");
        let _ = field_label("Timeout");
        let _ = ui_text("Display Title", TextRole::Display);
        let _ = ui_text("Code sample", TextRole::Code);
        let _ = ui_text_dyn("Reactive caption", TextRole::Caption);
    }
}
