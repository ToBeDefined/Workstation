use super::*;

pub fn interactive_row(test_id: &str, on_press: impl Fn() + 'static) -> nsh_base::ButtonElement {
    let b = nsh_base::button()
        .cursor_pointer()
        .focus_visible(|s| {
            s.ring(px(t::FOCUS_RING_WIDTH_PX))
                .ring_color(t::focus_ring())
                .border_color(t::focus_ring())
        })
        .on_press(on_press);
    match resolve_test_id(test_id) {
        Some(tid) => b.test_id(tid),
        None => b,
    }
}

pub fn icon_button<F>(
    icon: Option<AnyElement>,
    visible_label: &str,
    accessible_label: impl Into<SharedString>,
    kind: BtnKind,
    test_id: &str,
    on_press: F,
) -> nsh_base::ButtonElement
where
    F: Fn() + 'static,
{
    let colors = btn_colors(kind);
    let mut b = nsh_base::button()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(5.0))
        .px(px(t::spacing::MD))
        .py(px(5.0))
        .rounded(px(t::radii::CONTROL))
        .border_curve(BorderCurve::Continuous)
        .bg(colors.base_bg)
        .border(px(1.0))
        .border_color(colors.border)
        .cursor_pointer()
        .accessibility_label(Some(accessible_label.into()))
        .transition_all()
        .duration(150.0)
        .ease_bezier(0.23, 1.0, 0.32, 1.0)
        .hover(move |s| s.bg(colors.hover_bg))
        .focus_visible(|s| {
            s.ring(px(t::FOCUS_RING_WIDTH_PX))
                .ring_color(t::focus_ring())
                .border_color(t::focus_ring())
        })
        .active(|s| s.scale(0.97).opacity(0.92))
        .on_press(on_press);
    if let Some(ic) = icon {
        b = b.child(ic);
    }
    if !visible_label.is_empty() {
        b = b.child(
            text(visible_label.to_string())
                .text_size(px(t::typography::SIZE_SM))
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.fg)
                .number_of_lines(1),
        );
    }
    match resolve_test_id(test_id) {
        Some(tid) => b.test_id(tid),
        None => b,
    }
}

pub fn icon_btn(
    aria_label: impl Into<SharedString>,
    test_id: &str,
    on_press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let b = nsh_base::button()
        .cursor_pointer()
        .accessibility_label(Some(aria_label.into()))
        .focus_visible(|s| {
            s.ring(px(t::FOCUS_RING_WIDTH_PX))
                .ring_color(t::focus_ring())
                .border_color(t::focus_ring())
        })
        .on_press(on_press);
    match resolve_test_id(test_id) {
        Some(tid) => b.test_id(tid),
        None => b,
    }
}

pub fn tab_btn(
    label: impl Into<SharedString>,
    active: impl Fn() -> bool + 'static,
    test_id: &str,
    on_press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let active = std::rc::Rc::new(active);
    let active_sel = active.clone();
    let active_bd = active.clone();
    let active_tx = active;
    let b = nsh_base::button()
        .role(Some(tab_btn_role()))
        .selected(move || active_sel())
        .px(px(10.0))
        .py(px(9.0))
        .cursor_pointer()
        .border_b(px(2.0))
        .border_color(move || tab_btn_colors(active_bd()).border)
        .transition_all()
        .duration(160.0)
        .hover(|s| s.opacity(0.86))
        .focus_visible(|s| {
            s.ring(px(t::FOCUS_RING_WIDTH_PX))
                .ring_color(t::focus_ring())
                .border_color(t::focus_ring())
        })
        .on_press(on_press)
        .child(
            text(label.into())
                .text_size(px(t::typography::SIZE_CONTROL))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || tab_btn_colors(active_tx()).text),
        );
    match resolve_test_id(test_id) {
        Some(tid) => b.test_id(tid),
        None => b,
    }
}

pub fn toggle_btn(
    label: impl IntoReactive<SharedString>,
    active: impl Fn() -> bool + 'static,
    test_id: &str,
    on_press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let active = std::rc::Rc::new(active);
    let active_bg = active.clone();
    let active_bd = active.clone();
    let active_tx = active.clone();
    let active_a11y = active;
    let b = nsh_base::button()
        .flex_row()
        .items_center()
        .justify_center()
        .px(px(11.0))
        .py(px(5.0))
        .rounded(px(t::radii::CONTROL))
        .cursor_pointer()
        .accessibility_state(move || toggle_btn_a11y_state(active_a11y()))
        .bg(move || toggle_btn_colors(active_bg()).bg)
        .border(px(1.0))
        .border_color(move || toggle_btn_colors(active_bd()).border)
        .transition_all()
        .duration(150.0)
        .hover(|s| s.opacity(0.88))
        .focus_visible(|s| {
            s.ring(px(t::FOCUS_RING_WIDTH_PX))
                .ring_color(t::focus_ring())
                .border_color(t::focus_ring())
        })
        .on_press(on_press)
        .child(
            text(label)
                .text_size(px(t::typography::SIZE_SM))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || toggle_btn_colors(active_tx()).text),
        );
    match resolve_test_id(test_id) {
        Some(tid) => b.test_id(tid),
        None => b,
    }
}
