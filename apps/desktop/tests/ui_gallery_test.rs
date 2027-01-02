use nsh_core::element::Size;
use nsh_core::prelude::*;
use nsh_engine::{Clock, EngineConfig};
use nsh_testing::Headless;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

static SELECTED_THEMES: Mutex<Vec<String>> = Mutex::new(Vec::new());

#[component]
fn GalleryHost() -> impl IntoElement {
    let active = signal("glacier".to_string());
    let log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let log_cb = log.clone();
    workstation_ui_kit::gallery::ui_gallery_view(active.read_only(), move |next| {
        log_cb.lock().unwrap().push(next.clone());
        SELECTED_THEMES.lock().unwrap().push(next.clone());
        let _ = workstation_ui_kit::tokens::select_by_id(&next);
        active.set(next);
    })
}

#[test]
fn ui_gallery_renders_sections_and_switches_themes() {
    workstation_ui_kit::tokens::select_by_id("glacier");
    SELECTED_THEMES.lock().unwrap().clear();

    let mut config = EngineConfig::new(nsh_testing::windowed_root::<GalleryHost>());
    config.viewport = Size::new(px(1280.0), px(900.0));
    config.environment.os = nsh_core::platform::Os::MacOs;
    config.environment.idiom = nsh_core::platform::Idiom::Desktop;
    config.clock = Clock::manual(SystemTime::now());

    let mut app = Headless::start(config).expect("start Headless");
    app.first_render().expect("first render");
    app.settle();

    assert!(app.screen().layout("id:ui-gallery-root").unwrap().is_some());
    assert!(
        app.screen()
            .layout("id:gallery-section-l1")
            .unwrap()
            .is_some()
    );
    assert!(
        app.screen()
            .layout("id:gallery-section-controls")
            .unwrap()
            .is_some()
    );
    assert!(
        app.screen()
            .layout("id:gallery-section-l2")
            .unwrap()
            .is_some()
    );
    assert!(
        app.screen()
            .layout("id:gallery-section-states")
            .unwrap()
            .is_some()
    );

    app.press("id:gallery-theme-porcelain")
        .expect("press porcelain theme");
    app.settle();
    app.press("id:gallery-theme-glacier")
        .expect("press glacier theme");
    app.settle();

    let recorded = SELECTED_THEMES.lock().unwrap().clone();
    assert_eq!(
        recorded,
        vec!["porcelain".to_string(), "glacier".to_string()]
    );
}
