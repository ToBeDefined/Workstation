use crate::layout::{DividerWeight, Space, h_divider, hstack, vstack};
use crate::primitives::{
    TextRole, is_assertive_tone, live_region_for_tone, notice_tone_prefix, text_label, ui_text_dyn,
};
use crate::tokens as t;
use nsh_core::prelude::*;

/// Deterministic two-slot toolbar (`UI-04`).
///
/// The leading slot always occupies a persistent `flex_1` wrapper so conditional
/// children inside `leading` can never cause `trailing` actions to jump left.
pub fn toolbar(leading: AnyElement, trailing: AnyElement) -> View {
    hstack(Space::Md)
        .w_full()
        .child(view().flex_1().min_w(px(0.0)).child(leading))
        .child(view().flex_none().child(trailing))
}

/// Consistent page header with title, optional subtitle, trailing actions slot, and hairline divider.
pub fn page_header(
    title: impl IntoReactive<SharedString>,
    subtitle: impl IntoReactive<SharedString>,
    actions: AnyElement,
) -> View {
    let leading = vstack(Space::Xxs)
        .min_w(px(0.0))
        .child(ui_text_dyn(title, TextRole::PageTitle))
        .child(ui_text_dyn(subtitle, TextRole::Muted));
    vstack(Space::Md)
        .w_full()
        .child(toolbar(leading.into_element(), actions))
        .child(h_divider(DividerWeight::Hairline))
}

/// Semantic callout banner with tone-colored surface, accessible live-region semantics,
/// prefix label, body copy, and optional action slot.
pub fn callout_banner(
    tone: &str,
    title: impl IntoReactive<SharedString>,
    body: impl IntoReactive<SharedString>,
    actions: Option<AnyElement>,
    test_id: &str,
) -> View {
    let tone_s = tone.to_string();
    let tone_fg = tone_s.clone();
    let tone_bd = tone_s.clone();
    let prefix = notice_tone_prefix(tone);
    let assertive = is_assertive_tone(tone);

    let mut content = vstack(Space::Xxs)
        .flex_1()
        .min_w(px(0.0))
        .child(
            hstack(Space::Sm)
                .child(text_label(
                    prefix,
                    t::typography::SIZE_BADGE,
                    t::tone_color(&tone_fg),
                ))
                .child(ui_text_dyn(title, TextRole::BodyStrong)),
        )
        .child(ui_text_dyn(body, TextRole::Muted));

    if let Some(act) = actions {
        content = content.child(view().pt(Space::Xs.to_points()).child(act));
    }

    let banner = live_region_for_tone(move || assertive)
        .w_full()
        .p(Space::Lg.to_points())
        .rounded(px(t::radii::CARD_SM))
        .border_curve(BorderCurve::Continuous)
        .bg(t::tone_bg(&tone_s))
        .border(px(1.0))
        .border_color(t::tone_color(&tone_bd).opacity(0.32))
        .child(content);

    if test_id.is_empty() {
        banner
    } else {
        banner.test_id(test_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbar_page_header_and_callout_construct_cleanly() {
        let _ = toolbar(
            ui_text_dyn("Leading", TextRole::Body).into_element(),
            ui_text_dyn("Trailing", TextRole::Caption).into_element(),
        );
        let _ = page_header("Title", "Subtitle", view().into_element());
        let _ = callout_banner(
            "warn",
            "Heads up",
            "Review changes before proceeding.",
            Some(view().into_element()),
            "gallery-banner-warn",
        );
        let _ = callout_banner("bad", "Failure", "Request timed out.", None, "");
    }
}
