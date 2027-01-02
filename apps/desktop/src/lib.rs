pub mod config;
pub mod dpop;
pub mod editor;
pub mod notify;
pub mod pty;
pub mod rpc;
pub mod state;
pub mod store_logic;
pub mod studio_model;
pub mod theme;
pub mod timeline;
pub mod types;
pub mod ui_copy;
pub mod ui_kit;
pub mod views;

#[cfg(test)]
pub(crate) mod test_alloc {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    pub struct CountingAllocator;

    thread_local! {
        static COUNTING: Cell<bool> = const { Cell::new(false) };
        static ALLOC_CALLS: Cell<usize> = const { Cell::new(0) };
        static ALLOC_BYTES: Cell<usize> = const { Cell::new(0) };
    }

    unsafe impl GlobalAlloc for CountingAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let ptr = unsafe { System.alloc(layout) };
            COUNTING.with(|c| {
                if c.get() {
                    ALLOC_CALLS.with(|n| n.set(n.get() + 1));
                    ALLOC_BYTES.with(|b| b.set(b.get() + layout.size()));
                }
            });
            ptr
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            unsafe { System.dealloc(ptr, layout) }
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            let out = unsafe { System.realloc(ptr, layout, new_size) };
            COUNTING.with(|c| {
                if c.get() {
                    ALLOC_CALLS.with(|n| n.set(n.get() + 1));
                    ALLOC_BYTES.with(|b| b.set(b.get() + new_size));
                }
            });
            out
        }
    }

    #[global_allocator]
    static GLOBAL: CountingAllocator = CountingAllocator;

    pub fn measure_allocs<F: FnOnce() -> R, R>(f: F) -> (R, usize, usize) {
        ALLOC_CALLS.with(|n| n.set(0));
        ALLOC_BYTES.with(|b| b.set(0));
        COUNTING.with(|c| c.set(true));
        let res = f();
        COUNTING.with(|c| c.set(false));
        let calls = ALLOC_CALLS.with(|n| n.get());
        let bytes = ALLOC_BYTES.with(|b| b.get());
        (res, calls, bytes)
    }
}

use nsh_core::desktop::{TitleBarOptions, TitleBarStyle, WindowAttributes};
use nsh_core::element::desktop::window as app_window;
use nsh_core::prelude::*;
use state::{DesktopPaths, Store};
use views::shell::app_shell;

#[native_module("app/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
    registry.register::<UiGalleryApp>();
}

#[component]
pub fn UiGalleryApp() -> impl IntoElement {
    theme::init_from_storage();
    theme::apply_active_theme();
    let theme_id = signal(theme::active_id().to_string());
    let theme_epoch = signal(0u64);

    let mut tb = TitleBarOptions::default();
    tb.style = TitleBarStyle::Hidden;
    tb.height = Some(px(46.0));
    let mut wa = WindowAttributes::default();
    wa.title_bar = Some(tb);

    app_window()
        .id("ui-gallery")
        .attributes(wa)
        .content(move || {
            view().w_full().h_full().child(each(
                move || vec![theme_epoch.get()],
                |e: &u64| e.to_string(),
                move |_e: ReadSignal<u64>, _i: ReadSignal<usize>| -> AnyElement {
                    let tid_ro = theme_id.read_only();
                    workstation_ui_kit::gallery::ui_gallery_view(tid_ro, move |next_id| {
                        if theme::set_active_by_id(&next_id) {
                            theme_id.set(next_id);
                            theme_epoch.update(|n| *n += 1);
                        }
                    })
                    .into_element()
                },
            ))
        })
}

#[component]
pub fn App() -> impl IntoElement {
    theme::init_from_storage();
    theme::apply_active_theme();
    let st = Store::from_paths(DesktopPaths::from_env());
    if st.launch.launch_cwd.get().is_empty() {
        let initial_cwd = st
            .most_recent_valid_repo()
            .unwrap_or_else(|| std::env::var("HOME").unwrap_or_default());
        st.launch.launch_cwd.set(initial_cwd);
    }
    st.start_engine_loops();

    let mut tb = TitleBarOptions::default();
    tb.style = TitleBarStyle::Hidden;
    tb.height = Some(px(46.0));
    let mut wa = WindowAttributes::default();
    wa.title_bar = Some(tb);

    app_window().id("main").attributes(wa).content(move || {
        let st_for_shell = st.clone();
        let st_for_epoch = st.clone();
        view().w_full().h_full().child(each(
            move || vec![st_for_epoch.theme_epoch().get()],
            |e: &u64| e.to_string(),
            move |_e: ReadSignal<u64>, _i: ReadSignal<usize>| -> AnyElement {
                let st_app = st_for_shell.clone();
                app_shell(st_app).into_element()
            },
        ))
    })
}
