use crate::layout::{Space, SurfaceTone, hstack, surface_box, vstack};
use crate::primitives::{TextRole, live_alert, text_label, ui_text};
use crate::tokens as t;
use nsh_core::prelude::*;
use std::rc::Rc;

fn has_text(s: &str) -> bool {
    !s.trim().is_empty()
}

fn form_label_row(label: &str, required: bool) -> View {
    let mut row = hstack(Space::Xs).child(ui_text(label.to_string(), TextRole::Caption));
    if required {
        row = row.child(text_label("*", t::typography::SIZE_SM, t::bad()));
    }
    row
}

/// Structured form section with consistent surface hierarchy, header, and vertical rhythm.
pub fn form_section(title: &str, subtitle: &str, children: Vec<AnyElement>) -> View {
    let mut header = vstack(Space::Xxs).child(ui_text(title.to_string(), TextRole::SectionTitle));
    if has_text(subtitle) {
        header = header.child(ui_text(subtitle.to_string(), TextRole::Muted));
    }
    surface_box(SurfaceTone::Panel, Space::Xl)
        .w_full()
        .flex_col()
        .gap(Space::Lg.to_points())
        .child(header)
        .child(vstack(Space::Lg).w_full().children(children))
}

/// Standard form field container wrapping label, required indicator, control slot,
/// and either an assertive validation error or an optional helper hint.
pub fn form_field(
    label: &str,
    required: bool,
    hint: &str,
    error: Option<&str>,
    control: AnyElement,
) -> View {
    let mut col = vstack(Space::Xs)
        .w_full()
        .child(form_label_row(label, required))
        .child(control);
    if let Some(err) = error.filter(|e| has_text(e)) {
        col = col.child(live_alert().child(text_label(
            err.to_string(),
            t::typography::SIZE_SM,
            t::bad(),
        )));
    } else if has_text(hint) {
        col = col.child(ui_text(hint.to_string(), TextRole::Muted));
    }
    col
}

/// Reactive variant of `form_field` for live validation driven by state projections.
pub fn form_field_reactive(
    label: &str,
    required: bool,
    hint: &str,
    error_fn: impl Fn() -> Option<String> + 'static,
    control: AnyElement,
) -> View {
    let err_rc = Rc::new(error_fn);
    let err_for_alert = err_rc.clone();
    let err_for_msg = err_rc.clone();
    let err_for_hint = err_rc;
    let hint_s = hint.to_string();
    let has_hint = has_text(hint);

    let mut col = vstack(Space::Xs)
        .w_full()
        .child(form_label_row(label, required))
        .child(control)
        .child(when(
            move || err_for_alert().is_some_and(|e| has_text(&e)),
            move || {
                let err_inner = err_for_msg.clone();
                live_alert()
                    .child(text_label(
                        err_inner().unwrap_or_default(),
                        t::typography::SIZE_SM,
                        t::bad(),
                    ))
                    .into_element()
            },
        ));
    if has_hint {
        col = col.child(when(
            move || err_for_hint().is_none_or(|e| !has_text(&e)),
            move || ui_text(hint_s.clone(), TextRole::Muted).into_element(),
        ));
    }
    col
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_text_ignores_whitespace() {
        assert!(!has_text(""));
        assert!(!has_text("   \n\t "));
        assert!(has_text("required"));
    }

    #[test]
    fn form_builders_construct_all_states() {
        let f_ok = form_field(
            "Name",
            true,
            "Shown under the title",
            None,
            view().into_element(),
        );
        let f_err = form_field(
            "Endpoint",
            true,
            "Fallback hint",
            Some("Invalid URL"),
            view().into_element(),
        );
        let f_dyn = form_field_reactive(
            "Token",
            false,
            "Optional token",
            || Some("Too short".to_string()),
            view().into_element(),
        );
        let _ = form_section(
            "General",
            "Configure baseline properties",
            vec![
                f_ok.into_element(),
                f_err.into_element(),
                f_dyn.into_element(),
            ],
        );
    }
}
