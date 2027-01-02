use super::*;

pub fn btn<F>(
    label: impl Into<SharedString>,
    kind: BtnKind,
    test_id: &str,
    on_press: F,
) -> nsh_base::ButtonElement
where
    F: Fn() + 'static,
{
    btn_sized(label, kind, test_id, BtnSize::Regular, on_press)
}

pub fn btn_small<F>(
    label: impl Into<SharedString>,
    kind: BtnKind,
    test_id: &str,
    on_press: F,
) -> nsh_base::ButtonElement
where
    F: Fn() + 'static,
{
    btn_sized(label, kind, test_id, BtnSize::Small, on_press)
}

pub fn btn_small_dyn<F>(
    label: impl IntoReactive<SharedString>,
    kind: BtnKind,
    test_id: &str,
    on_press: F,
) -> nsh_base::ButtonElement
where
    F: Fn() + 'static,
{
    btn_sized_reactive(label, kind, test_id, BtnSize::Small, on_press)
}

pub fn btn_loading<F>(
    label: impl Into<SharedString>,
    busy_label: impl Into<SharedString>,
    busy: ReadSignal<bool>,
    kind: BtnKind,
    test_id: &str,
    on_press: F,
) -> nsh_base::ButtonElement
where
    F: Fn() + 'static,
{
    btn_sized_loading(
        label,
        busy_label,
        busy,
        kind,
        test_id,
        BtnSize::Regular,
        on_press,
    )
}

pub fn btn_small_loading<F>(
    label: impl Into<SharedString>,
    busy_label: impl Into<SharedString>,
    busy: ReadSignal<bool>,
    kind: BtnKind,
    test_id: &str,
    on_press: F,
) -> nsh_base::ButtonElement
where
    F: Fn() + 'static,
{
    btn_sized_loading(
        label,
        busy_label,
        busy,
        kind,
        test_id,
        BtnSize::Small,
        on_press,
    )
}

fn btn_sized_loading<F>(
    label: impl Into<SharedString>,
    busy_label: impl Into<SharedString>,
    busy: ReadSignal<bool>,
    kind: BtnKind,
    test_id: &str,
    size: BtnSize,
    on_press: F,
) -> nsh_base::ButtonElement
where
    F: Fn() + 'static,
{
    let label_s: SharedString = label.into();
    let busy_s: SharedString = busy_label.into();
    let (font_size, pad_x, pad_y) = size.metrics();
    let colors = btn_colors(kind);

    let b = nsh_base::button()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(t::spacing::SM))
        .px(pad_x)
        .py(pad_y)
        .rounded(px(t::radii::INPUT))
        .border_curve(BorderCurve::Continuous)
        .bg(colors.base_bg)
        .border(px(1.0))
        .border_color(colors.border)
        .cursor_pointer()
        .disabled(move || btn_loading_state(busy.get()).disabled)
        .opacity(move || btn_loading_state(busy.get()).opacity)
        .accessibility_state(move || btn_loading_state(busy.get()).accessibility)
        .transition_all()
        .duration(160.0)
        .ease_bezier(0.23, 1.0, 0.32, 1.0)
        .hover(move |s| {
            if btn_loading_state(busy.get()).allows_hover {
                s.bg(colors.hover_bg)
            } else {
                s
            }
        })
        .focus_visible(|s| {
            s.ring(px(t::FOCUS_RING_WIDTH_PX))
                .ring_color(t::focus_ring())
                .border_color(t::focus_ring())
        })
        .active(move |s| {
            if btn_loading_state(busy.get()).allows_active {
                s.scale(0.97).opacity(0.92)
            } else {
                s
            }
        })
        .on_press(move || {
            if btn_loading_state(busy.get()).allows_press {
                on_press();
            }
        })
        .child(when(
            move || busy.get(),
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
            text(move || btn_loading_label(busy.get(), &label_s, &busy_s))
                .text_size(px(font_size))
                .font_weight(colors.weight)
                .text_color(colors.fg)
                .number_of_lines(1),
        );
    match resolve_test_id(test_id) {
        Some(tid) => b.test_id(tid),
        None => b,
    }
}

fn btn_sized<F>(
    label: impl Into<SharedString>,
    kind: BtnKind,
    test_id: &str,
    size: BtnSize,
    on_press: F,
) -> nsh_base::ButtonElement
where
    F: Fn() + 'static,
{
    btn_sized_reactive(label.into(), kind, test_id, size, on_press)
}

fn btn_sized_reactive<F>(
    label: impl IntoReactive<SharedString>,
    kind: BtnKind,
    test_id: &str,
    size: BtnSize,
    on_press: F,
) -> nsh_base::ButtonElement
where
    F: Fn() + 'static,
{
    let (font_size, pad_x, pad_y) = size.metrics();
    let colors = btn_colors(kind);

    let b = nsh_base::button()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(t::spacing::SM))
        .px(pad_x)
        .py(pad_y)
        .rounded(px(t::radii::INPUT))
        .border_curve(BorderCurve::Continuous)
        .bg(colors.base_bg)
        .border(px(1.0))
        .border_color(colors.border)
        .cursor_pointer()
        .transition_all()
        .duration(160.0)
        .ease_bezier(0.23, 1.0, 0.32, 1.0)
        .hover(move |s| s.bg(colors.hover_bg))
        .focus_visible(|s| {
            s.ring(px(t::FOCUS_RING_WIDTH_PX))
                .ring_color(t::focus_ring())
                .border_color(t::focus_ring())
        })
        .active(|s| s.scale(0.97).opacity(0.92))
        .on_press(on_press)
        .child(
            text(label)
                .text_size(px(font_size))
                .font_weight(colors.weight)
                .text_color(colors.fg)
                .number_of_lines(1),
        );
    match resolve_test_id(test_id) {
        Some(tid) => b.test_id(tid),
        None => b,
    }
}
