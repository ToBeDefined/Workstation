use super::*;

#[test]
fn btn_size_metrics_match_regular_and_small_presets() {
    let (reg_font, reg_px, reg_py) = BtnSize::Regular.metrics();
    assert_eq!(reg_font, t::typography::SIZE_CONTROL);
    assert_eq!(reg_px, px(13.0));
    assert_eq!(reg_py, px(7.0));

    let (sm_font, sm_px, sm_py) = BtnSize::Small.metrics();
    assert_eq!(sm_font, t::typography::SIZE_SM);
    assert_eq!(sm_px, px(10.0));
    assert_eq!(sm_py, px(5.0));
}

#[test]
fn btn_colors_cover_all_button_kinds_and_weights() {
    let primary = btn_colors(BtnKind::Primary);
    let secondary = btn_colors(BtnKind::Secondary);
    let ghost = btn_colors(BtnKind::Ghost);
    let danger = btn_colors(BtnKind::Danger);
    let ok = btn_colors(BtnKind::Ok);

    assert_eq!(primary.weight, FontWeight::SEMIBOLD);
    assert_eq!(secondary.weight, FontWeight::MEDIUM);
    assert_eq!(ghost.weight, FontWeight::MEDIUM);
    assert_eq!(danger.weight, FontWeight::MEDIUM);
    assert_eq!(ok.weight, FontWeight::MEDIUM);

    assert_ne!(primary.base_bg, primary.hover_bg);
    assert_ne!(secondary.base_bg, secondary.hover_bg);
    assert_ne!(ghost.base_bg, ghost.hover_bg);
    let transparent_light = t::ac(0x162235).opacity(0.0);
    let transparent_dark = t::ac(0xFFFFFF).opacity(0.0);
    assert!(ghost.base_bg == transparent_light || ghost.base_bg == transparent_dark);
    assert_eq!(ghost.base_bg, ghost.border);
    assert_ne!(danger.base_bg, danger.hover_bg);
    assert_ne!(ok.base_bg, ok.hover_bg);
    assert_ne!(danger.fg, ok.fg);
}

#[test]
fn resolve_test_id_omits_empty_and_preserves_non_empty() {
    assert_eq!(resolve_test_id(""), None);
    assert_eq!(resolve_test_id("save-btn"), Some("save-btn"));
}

#[test]
fn btn_loading_state_gates_press_hover_active_and_a11y_when_busy() {
    let idle = btn_loading_state(false);
    assert!(!idle.disabled);
    assert_eq!(idle.opacity, 1.0_f32);
    assert!(idle.allows_hover);
    assert!(idle.allows_active);
    assert!(idle.allows_press);
    assert!(!idle.accessibility.busy);
    assert!(!idle.accessibility.disabled);

    let busy = btn_loading_state(true);
    assert!(busy.disabled);
    assert_eq!(busy.opacity, 0.60_f32);
    assert!(!busy.allows_hover);
    assert!(!busy.allows_active);
    assert!(!busy.allows_press);
    assert!(busy.accessibility.busy);
    assert!(busy.accessibility.disabled);
}

#[test]
fn btn_loading_label_switches_between_idle_and_busy_text() {
    let idle_label = SharedString::from("Save");
    let busy_label = SharedString::from("Saving...");
    assert_eq!(
        btn_loading_label(false, &idle_label, &busy_label),
        idle_label
    );
    assert_eq!(
        btn_loading_label(true, &idle_label, &busy_label),
        busy_label
    );
}

#[test]
fn tab_btn_role_and_colors_reflect_selection_state() {
    assert_eq!(tab_btn_role(), AccessibilityRole::Tab);

    let active = tab_btn_colors(true);
    let inactive = tab_btn_colors(false);
    assert_ne!(active.border, inactive.border);
    assert_ne!(active.text, inactive.text);
    let transparent_light = t::ac(0x162235).opacity(0.0);
    let transparent_dark = t::ac(0xFFFFFF).opacity(0.0);
    assert!(inactive.border == transparent_light || inactive.border == transparent_dark);
}

#[test]
fn toggle_btn_a11y_state_and_colors_reflect_pressed_state() {
    let active_a11y = toggle_btn_a11y_state(true);
    let inactive_a11y = toggle_btn_a11y_state(false);
    assert_eq!(active_a11y.pressed, Some(Checked::True));
    assert_eq!(inactive_a11y.pressed, Some(Checked::False));

    let active = toggle_btn_colors(true);
    let inactive = toggle_btn_colors(false);
    assert_ne!(active.bg, inactive.bg);
    assert_ne!(active.border, inactive.border);
    assert_ne!(active.text, inactive.text);
}

#[test]
fn btn_small_and_btn_small_dyn_build_with_optional_test_ids() {
    let rt = nsh_core::element::reactive::Runtime::default();
    let _entered = rt.enter();
    let label = signal("Run".to_string());
    let _static_btn = btn_small("Save", BtnKind::Primary, "btn-save", || {});
    let _dyn_with_id = btn_small_dyn(
        move || SharedString::from(label.get()),
        BtnKind::Secondary,
        "btn-run",
        || {},
    );
    let _dyn_without_id = btn_small_dyn(SharedString::from("Close"), BtnKind::Ghost, "", || {});
}

#[test]
fn chip_and_toggle_chip_helpers_distinguish_selected_state() {
    let chip_sel = chip_button_colors(true);
    let chip_unsel = chip_button_colors(false);
    assert_ne!(chip_sel.bg, chip_unsel.bg);
    assert_ne!(chip_sel.border, chip_unsel.border);
    assert_ne!(chip_sel.text, chip_unsel.text);

    let tog_sel = toggle_chip_colors(true);
    let tog_unsel = toggle_chip_colors(false);
    assert_ne!(tog_sel.bg, tog_unsel.bg);
    assert_ne!(tog_sel.border, tog_unsel.border);
    assert_ne!(tog_sel.text, tog_unsel.text);
    assert_eq!(toggle_chip_glyph(true), "✓");
    assert_eq!(toggle_chip_glyph(false), "○");
    assert_ne!(
        toggle_chip_glyph_color(true),
        toggle_chip_glyph_color(false)
    );
}

#[test]
fn async_action_and_disclosure_helpers_reflect_a11y_state() {
    let (chip_idle_op, chip_idle_a11y) = action_chip_async_state(false);
    assert_eq!(chip_idle_op, 1.0_f32);
    assert!(!chip_idle_a11y.disabled);
    assert!(!chip_idle_a11y.busy);

    let (chip_busy_op, chip_busy_a11y) = action_chip_async_state(true);
    assert_eq!(chip_busy_op, 0.45_f32);
    assert!(chip_busy_a11y.disabled);
    assert!(chip_busy_a11y.busy);

    let (idle_op, idle_a11y) = async_action_state(false, true);
    assert_eq!(idle_op, 1.0_f32);
    assert!(!idle_a11y.disabled);
    assert!(!idle_a11y.busy);

    let (dis_only_op, dis_only_a11y) = async_action_state(true, false);
    assert_eq!(dis_only_op, 0.55_f32);
    assert!(dis_only_a11y.disabled);
    assert!(!dis_only_a11y.busy);

    let (busy_op, busy_a11y) = async_action_state(true, true);
    assert_eq!(busy_op, 0.55_f32);
    assert!(busy_a11y.disabled);
    assert!(busy_a11y.busy);

    assert_eq!(disclosure_btn_colors(true), toggle_btn_colors(true));
    assert_eq!(disclosure_btn_colors(false), toggle_btn_colors(false));
}

#[test]
fn accessible_button_builders_construct_with_and_without_test_ids() {
    let rt = nsh_core::element::reactive::Runtime::default();
    let _guard = rt.enter();
    let _ = btn("Save", BtnKind::Primary, "btn-save", || {});
    let _ = btn("Cancel", BtnKind::Secondary, "", || {});
    let _ = btn_small("Copy", BtnKind::Ghost, "btn-copy", || {});
    let _ = btn_loading(
        "Apply",
        "Applying...",
        signal(false).read_only(),
        BtnKind::Primary,
        "btn-apply",
        || {},
    );
    let _ = interactive_row("row-1", || {});
    let _ = interactive_row("", || {});
    let _ = icon_button(None, "Run", "Run task", BtnKind::Ok, "btn-run", || {});
    let _ = icon_btn("Close", "btn-close", || {});
    let _ = icon_btn("Close", "", || {});
    let _ = tab_btn("Overview", || true, "tab-overview", || {});
    let _ = toggle_btn("Follow", || true, "toggle-follow", || {});
    let _ = chip_button("All", || true, "chip-all", || {});
    let _ = chip_button("All", || false, "", || {});
    let _ = toggle_chip("dep-a", || true, "toggle-dep-a", || {});
    let _ = toggle_chip("dep-b", || false, "", || {});
    let _ = action_chip("Stage", "ok", "chip-stage", || {});
    let _ = action_chip("Discard", "bad", "", || {});
    let _ = action_chip_async("Stage", "ok", || false, "chip-stage-async", || {});
    let _ = async_action_button(
        "Create Draft PR",
        Some("Creating..."),
        || true,
        BtnKind::Primary,
        "btn-create-draft",
        || {},
    );
    let _ = async_action_button("Submit", None, || true, BtnKind::Secondary, "", || {});
    let _ = async_action_button_small(
        "Refresh",
        Some("Refreshing..."),
        || false,
        BtnKind::Ghost,
        "btn-refresh",
        || {},
    );
    let _ = disclosure_btn("Advanced", || true, "btn-advanced", || {});
    let _ = disclosure_btn("Advanced", || false, "", || {});
}
