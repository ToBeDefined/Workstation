use super::*;

/// Selectable filter chip with a built-in WCAG 2.2 SC 2.5.8 24x24px minimum target floor,
/// centered alignment, programmatic `selected` state, and focus-visible ring.
pub fn chip_button(
    label: impl Into<SharedString>,
    selected: impl Fn() -> bool + 'static,
    test_id: &str,
    on_press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let selected = std::rc::Rc::new(selected);
    let sel_a11y = selected.clone();
    let sel_bg = selected.clone();
    let sel_bd = selected.clone();
    let sel_tx = selected;
    let b = nsh_base::button()
        .flex_row()
        .items_center()
        .justify_center()
        .min_h(px(t::MIN_POINTER_TARGET_PX))
        .min_w(px(t::MIN_POINTER_TARGET_PX))
        .px(px(8.0))
        .py(px(3.5))
        .rounded(px(7.0))
        .cursor_pointer()
        .selected(move || sel_a11y())
        .bg(move || chip_button_colors(sel_bg()).bg)
        .border(px(1.0))
        .border_color(move || chip_button_colors(sel_bd()).border)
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
            text(label.into())
                .text_size(px(10.8))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || chip_button_colors(sel_tx()).text)
                .number_of_lines(1),
        );
    match resolve_test_id(test_id) {
        Some(tid) => b.test_id(tid),
        None => b,
    }
}

/// Selectable toggle chip with a 24x24px minimum target floor, non-color selection glyph
/// (`✓` when selected, `○` when unselected), and programmatic `.selected(...)` state
/// (WCAG 2.2 SC 1.4.1, SC 2.5.8, SC 4.1.2).
pub fn toggle_chip(
    label: impl Into<SharedString>,
    selected: impl Fn() -> bool + 'static,
    test_id: &str,
    on_press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let selected = std::rc::Rc::new(selected);
    let sel_a11y = selected.clone();
    let sel_bg = selected.clone();
    let sel_bd = selected.clone();
    let sel_glyph = selected.clone();
    let sel_glyph_col = selected.clone();
    let sel_tx = selected;
    let b = nsh_base::button()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(5.0))
        .min_h(px(t::MIN_POINTER_TARGET_PX))
        .min_w(px(t::MIN_POINTER_TARGET_PX))
        .px(px(8.0))
        .py(px(4.0))
        .rounded(px(7.0))
        .cursor_pointer()
        .selected(move || sel_a11y())
        .bg(move || toggle_chip_colors(sel_bg()).bg)
        .border(px(1.0))
        .border_color(move || toggle_chip_colors(sel_bd()).border)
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
            text(move || toggle_chip_glyph(sel_glyph()))
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || toggle_chip_glyph_color(sel_glyph_col()))
                .number_of_lines(1),
        )
        .child(
            text(label.into())
                .text_size(px(10.8))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || toggle_chip_colors(sel_tx()).text)
                .number_of_lines(1),
        );
    match resolve_test_id(test_id) {
        Some(tid) => b.test_id(tid),
        None => b,
    }
}

/// Compact toned row action chip with a built-in WCAG 2.2 SC 2.5.8 24x24px minimum target floor
/// and standard focus-visible ring.
pub fn action_chip(
    label: impl Into<SharedString>,
    tone: &str,
    test_id: &str,
    on_press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let tone_bg = tone.to_string();
    let tone_fg = tone.to_string();
    let b = nsh_base::button()
        .flex_row()
        .items_center()
        .justify_center()
        .min_h(px(t::MIN_POINTER_TARGET_PX))
        .min_w(px(t::MIN_POINTER_TARGET_PX))
        .px(px(7.0))
        .py(px(2.0))
        .rounded(px(5.0))
        .cursor_pointer()
        .bg(move || t::tone_bg(&tone_bg))
        .hover(|s| s.opacity(0.85))
        .focus_visible(|s| {
            s.ring(px(t::FOCUS_RING_WIDTH_PX))
                .ring_color(t::focus_ring())
                .border_color(t::focus_ring())
        })
        .on_press(on_press)
        .child(
            text(label.into())
                .text_size(px(9.8))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || t::tone_color(&tone_fg))
                .number_of_lines(1),
        );
    match resolve_test_id(test_id) {
        Some(tid) => b.test_id(tid),
        None => b,
    }
}

/// Compact toned row action chip with a 24x24px minimum target floor and reactive disabled/busy
/// accessibility semantics that block repeat activation while disabled.
pub fn action_chip_async(
    label: impl Into<SharedString>,
    tone: &str,
    disabled: impl Fn() -> bool + 'static,
    test_id: &str,
    on_press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let disabled = std::rc::Rc::new(disabled);
    let dis_prop = disabled.clone();
    let dis_op = disabled.clone();
    let dis_a11y = disabled.clone();
    let dis_press = disabled;
    action_chip(label, tone, test_id, move || {
        if !dis_press() {
            on_press();
        }
    })
    .disabled(move || dis_prop())
    .opacity(move || action_chip_async_state(dis_op()).0)
    .accessibility_state(move || action_chip_async_state(dis_a11y()).1)
}

/// Async action button with reactive disabled/busy accessibility state, optional busy label,
/// consistent disabled styling, and guarded callback execution (WCAG 2.2 SC 4.1.2).
pub fn async_action_button<F>(
    label: impl IntoReactive<SharedString>,
    busy_label: Option<&str>,
    disabled: impl Fn() -> bool + 'static,
    kind: BtnKind,
    test_id: &str,
    on_press: F,
) -> nsh_base::ButtonElement
where
    F: Fn() + 'static,
{
    async_action_button_sized(
        label,
        busy_label,
        disabled,
        kind,
        test_id,
        BtnSize::Regular,
        on_press,
    )
}

/// Compact variant of [`async_action_button`] for toolbars and secondary action bars.
pub fn async_action_button_small<F>(
    label: impl IntoReactive<SharedString>,
    busy_label: Option<&str>,
    disabled: impl Fn() -> bool + 'static,
    kind: BtnKind,
    test_id: &str,
    on_press: F,
) -> nsh_base::ButtonElement
where
    F: Fn() + 'static,
{
    async_action_button_sized(
        label,
        busy_label,
        disabled,
        kind,
        test_id,
        BtnSize::Small,
        on_press,
    )
}

fn async_action_button_sized<F>(
    label: impl IntoReactive<SharedString>,
    busy_label: Option<&str>,
    disabled: impl Fn() -> bool + 'static,
    kind: BtnKind,
    test_id: &str,
    size: BtnSize,
    on_press: F,
) -> nsh_base::ButtonElement
where
    F: Fn() + 'static,
{
    let disabled = std::rc::Rc::new(disabled);
    let dis_prop = disabled.clone();
    let dis_op = disabled.clone();
    let dis_a11y = disabled.clone();
    let dis_hover = disabled.clone();
    let dis_active = disabled.clone();
    let dis_press = disabled.clone();
    let has_busy_label = busy_label.is_some();
    let busy_s: Option<SharedString> = busy_label.map(|s| s.to_string().into());
    let (font_size, pad_x, pad_y) = size.metrics();
    let colors = btn_colors(kind);

    let mut b = nsh_base::button()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(t::spacing::SM))
        .min_h(px(t::MIN_POINTER_TARGET_PX))
        .px(pad_x)
        .py(pad_y)
        .rounded(px(t::radii::INPUT))
        .border_curve(BorderCurve::Continuous)
        .bg(colors.base_bg)
        .border(px(1.0))
        .border_color(colors.border)
        .cursor_pointer()
        .disabled(move || dis_prop())
        .opacity(move || async_action_state(dis_op(), has_busy_label).0)
        .accessibility_state(move || async_action_state(dis_a11y(), has_busy_label).1)
        .transition_all()
        .duration(160.0)
        .ease_bezier(0.23, 1.0, 0.32, 1.0)
        .hover(move |s| {
            if dis_hover() {
                s
            } else {
                s.bg(colors.hover_bg)
            }
        })
        .focus_visible(|s| {
            s.ring(px(t::FOCUS_RING_WIDTH_PX))
                .ring_color(t::focus_ring())
                .border_color(t::focus_ring())
        })
        .active(move |s| {
            if dis_active() {
                s
            } else {
                s.scale(0.97).opacity(0.92)
            }
        })
        .on_press(move || {
            if !dis_press() {
                on_press();
            }
        });

    if let Some(busy_text) = busy_s {
        let dis_dot = disabled.clone();
        let dis_lbl = disabled;
        let label_prop = label.into_reactive();
        b = b
            .child(when(
                move || dis_dot(),
                move || {
                    view()
                        .size(px(6.0))
                        .rounded_full()
                        .bg(colors.fg)
                        .animate_pulse()
                        .flex_none()
                        .into_element()
                },
            ))
            .child(
                text(move || {
                    if dis_lbl() {
                        busy_text.clone()
                    } else {
                        label_prop.get()
                    }
                })
                .text_size(px(font_size))
                .font_weight(colors.weight)
                .text_color(colors.fg)
                .number_of_lines(1),
            );
    } else {
        b = b.child(
            text(label)
                .text_size(px(font_size))
                .font_weight(colors.weight)
                .text_color(colors.fg)
                .number_of_lines(1),
        );
    }

    match resolve_test_id(test_id) {
        Some(tid) => b.test_id(tid),
        None => b,
    }
}

/// Disclosure button for expanding/collapsing sections in place.
/// Exposes dynamic `expanded` state rather than toggle `pressed` state (WCAG 2.2 SC 4.1.2).
pub fn disclosure_btn(
    label: impl IntoReactive<SharedString>,
    expanded: impl Fn() -> bool + 'static,
    test_id: &str,
    on_press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    let expanded = std::rc::Rc::new(expanded);
    let exp_bg = expanded.clone();
    let exp_bd = expanded.clone();
    let exp_tx = expanded.clone();
    let exp_a11y = expanded;
    let b = nsh_base::button()
        .flex_row()
        .items_center()
        .justify_center()
        .min_h(px(t::MIN_POINTER_TARGET_PX))
        .px(px(11.0))
        .py(px(5.0))
        .rounded(px(t::radii::CONTROL))
        .cursor_pointer()
        .expanded(move || Some(exp_a11y()))
        .bg(move || disclosure_btn_colors(exp_bg()).bg)
        .border(px(1.0))
        .border_color(move || disclosure_btn_colors(exp_bd()).border)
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
                .text_color(move || disclosure_btn_colors(exp_tx()).text),
        );
    match resolve_test_id(test_id) {
        Some(tid) => b.test_id(tid),
        None => b,
    }
}
