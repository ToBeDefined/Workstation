use nsh_core::MountItem;
mod common;

use nsh_core::canvas::CanvasOp;
use nsh_core::element::Size;
use nsh_core::prelude::*;
use nsh_engine::{Clock, EngineConfig, Root};
use nsh_testing::Headless;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use workstation_desktop::rpc::{RpcError, RpcTransport};
use workstation_desktop::state::workflow_studio::StudioViewport;
use workstation_desktop::state::{DesktopPaths, Store};
use workstation_desktop::studio_model as sm;
use workstation_desktop::theme;
use workstation_desktop::views::shell::app_shell;

struct CountingTransport {
    save_draft_calls: Arc<AtomicUsize>,
    save_layout_calls: Arc<AtomicUsize>,
}

impl RpcTransport for CountingTransport {
    fn call(&self, method: &str, _params: Value, _timeout: Duration) -> Result<Value, RpcError> {
        match method {
            "workflow.saveDraft" => {
                self.save_draft_calls.fetch_add(1, Ordering::SeqCst);
                Ok(
                    json!({ "id": "tpl-perf", "updatedAt": 20_000, "headVersion": 1, "hasDraft": true }),
                )
            }
            "workflow.saveLayout" => {
                self.save_layout_calls.fetch_add(1, Ordering::SeqCst);
                Ok(json!({ "ok": true }))
            }
            _ => Ok(json!({})),
        }
    }
    fn is_connected(&self) -> bool {
        true
    }
    fn kind_label(&self) -> String {
        "perf-mock".into()
    }
    fn endpoint_label(&self) -> String {
        "mock://perf".into()
    }
    fn close(&self) {}
}

type EngineHook = Box<dyn FnOnce(&Store) + Send>;

struct PerfHarnessGlobals {
    hook: Mutex<Option<EngineHook>>,
    pos_notifications: Arc<AtomicUsize>,
    vp_notifications: Arc<AtomicUsize>,
    save_draft_calls: Arc<AtomicUsize>,
    save_layout_calls: Arc<AtomicUsize>,
}

impl PerfHarnessGlobals {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            hook: Mutex::new(None),
            pos_notifications: Arc::new(AtomicUsize::new(0)),
            vp_notifications: Arc::new(AtomicUsize::new(0)),
            save_draft_calls: Arc::new(AtomicUsize::new(0)),
            save_layout_calls: Arc::new(AtomicUsize::new(0)),
        })
    }
}

struct PerfApp {
    app: Headless,
    harness: Arc<PerfHarnessGlobals>,
    _guard: common::TestPathsGuard,
}

impl std::ops::Deref for PerfApp {
    type Target = Headless;
    fn deref(&self) -> &Headless {
        &self.app
    }
}

impl std::ops::DerefMut for PerfApp {
    fn deref_mut(&mut self) -> &mut Headless {
        &mut self.app
    }
}

fn on_engine<R: Send + 'static>(
    app: &mut PerfApp,
    f: impl FnOnce(&Store) -> R + Send + 'static,
) -> R {
    let out: Arc<Mutex<Option<R>>> = Arc::new(Mutex::new(None));
    let out_c = out.clone();
    *app.harness.hook.lock().unwrap() = Some(Box::new(move |st: &Store| {
        *out_c.lock().unwrap() = Some(f(st));
    }));
    app.app.press("id:perf-engine-hook").expect("press hook");
    app.app.settle();
    out.lock().unwrap().take().expect("hook ran")
}

#[component]
fn PerfStudioRoot() -> impl IntoElement {
    theme::apply_active_theme();
    let (h, paths): (Arc<PerfHarnessGlobals>, DesktopPaths) = common::take_fixture();
    let tr = Arc::new(CountingTransport {
        save_draft_calls: h.save_draft_calls.clone(),
        save_layout_calls: h.save_layout_calls.clone(),
    });
    let st = Store::with_transport_and_paths(tr, paths);
    st.wf_studio.window_open.set(false);
    st.set_tab("workflow_studio");
    st.wf_studio.mode.set("template".into());
    st.wf_studio.current_tpl_id.set("tpl-perf".into());
    st.wf_studio.current_tpl_builtin.set(false);
    st.wf_studio.viewport_w.set(1920.0);
    st.wf_studio.viewport_h.set(1080.0);

    let mut nodes = Vec::new();
    let mut pos = HashMap::new();
    for i in 0..50 {
        let id = format!("n{:02}", i);
        let deps = if i > 0 {
            vec![format!("n{:02}", i - 1)]
        } else {
            vec![]
        };
        nodes.push(sm::StudioNodeSpec {
            id: id.clone(),
            title: format!("Step {}", i),
            kind: if i % 3 == 0 {
                "agent".into()
            } else if i % 3 == 1 {
                "command".into()
            } else {
                "gate".into()
            },
            depends_on: deps,
            ..Default::default()
        });
        let col = i % 10;
        let row = i / 10;
        pos.insert(id, (40.0 + col as f64 * 260.0, 40.0 + row as f64 * 140.0));
    }
    st.wf_studio.nodes.set(nodes);
    st.wf_studio.positions.set(pos);
    st.wf_studio.viewport.set(StudioViewport {
        pan_x: 24.0,
        pan_y: 24.0,
        zoom: 1.0,
    });
    st.studio_reset_core_doc_from_signals(false);

    let pos_sig = st.wf_studio.positions;
    let pos_cnt = h.pos_notifications.clone();
    effect(move || {
        let _ = pos_sig.get();
        pos_cnt.fetch_add(1, Ordering::SeqCst);
    });

    let vp_sig = st.wf_studio.viewport;
    let vp_cnt = h.vp_notifications.clone();
    effect(move || {
        let _ = vp_sig.get();
        vp_cnt.fetch_add(1, Ordering::SeqCst);
    });

    let st_hook = st.clone();
    let h_hook = h.clone();
    view()
        .w_full()
        .h_full()
        .child(app_shell(st))
        .child(
            view()
                .w(px(2.0))
                .h(px(2.0))
                .test_id("perf-engine-hook")
                .on_press(move || {
                    if let Some(f) = h_hook.hook.lock().unwrap().take() {
                        f(&st_hook);
                    }
                }),
        )
        .into_element()
}

fn start_perf_app(tag: &str) -> PerfApp {
    let guard = common::TestPathsGuard::new(tag);
    let harness = PerfHarnessGlobals::new();
    let mut cfg = EngineConfig::new(Root::of::<PerfStudioRoot>());
    cfg.viewport = Size::new(px(1920.0), px(1080.0));
    cfg.clock = Clock::manual(SystemTime::now());
    let mut app = common::start_with_fixture(cfg, (harness.clone(), guard.paths()));
    app.settle();
    PerfApp {
        app,
        harness,
        _guard: guard,
    }
}

fn percentile_ms(samples: &mut [u128], pct: f64) -> f64 {
    samples.sort_unstable();
    let idx = ((samples.len() as f64 - 1.0) * pct).round() as usize;
    samples[idx.min(samples.len() - 1)] as f64 / 1000.0
}

fn is_grid_drawing(ops: &[CanvasOp]) -> bool {
    let has_dash = ops.iter().any(
        |op| matches!(op, CanvasOp::LineDash(d) if d.len() == 2 && (d[0].0 - 2.0).abs() < 1e-3),
    );
    let has_save = ops.iter().any(|op| matches!(op, CanvasOp::Save));
    has_dash && !has_save
}

#[test]
fn studio_drag_guards_subgrid_moves_defers_commit_and_preserves_undo_redo() {
    let mut app = start_perf_app("perf-drag");
    let h = app.harness.clone();

    // Reset node n00 to exact grid-aligned origin (48.0, 48.0) (multiple of GRID_SNAP=12.0).
    let (orig_pos, rev_start, modal_epoch_start) = on_engine(&mut app, |st| {
        st.wf_studio.positions.update(|m| {
            m.insert("n00".into(), (48.0, 48.0));
        });
        st.wf_studio.viewport.set(StudioViewport {
            pan_x: 24.0,
            pan_y: 24.0,
            zoom: 1.0,
        });
        st.studio_reset_core_doc_from_signals(false);
        st.studio_begin_node_drag("n00", 100.0, 100.0);
        (
            st.wf_studio.positions.get()["n00"],
            st.wf_studio.studio_core.lock().unwrap().local_revision,
            st.wf_studio.modal_owner_epoch.get(),
        )
    });
    assert_eq!(orig_pos, (48.0, 48.0));
    h.pos_notifications.store(0, Ordering::SeqCst);
    h.save_draft_calls.store(0, Ordering::SeqCst);

    // 1. 20 sub-grid pointer moves (dx in 0.25..=5.0, dy in 0.1..=2.0 -> past 2.5px deadzone, all snap to (48, 48)).
    for i in 1..=20 {
        on_engine(&mut app, move |st| {
            st.studio_mouse_move(
                100.0 + i as f64 * 0.25,
                100.0 + i as f64 * 0.1,
                100.0,
                100.0,
                false,
            );
        });
    }
    let (rev_subgrid, dirty_subgrid, pos_subgrid) = on_engine(&mut app, |st| {
        (
            st.wf_studio.studio_core.lock().unwrap().local_revision,
            st.wf_studio.draft_dirty.get(),
            st.wf_studio.positions.get()["n00"],
        )
    });
    assert_eq!(
        h.pos_notifications.load(Ordering::SeqCst),
        0,
        "sub-grid moves must not update s.positions"
    );
    assert_eq!(
        rev_subgrid, rev_start,
        "sub-grid moves must not dispatch to studio_core"
    );
    assert!(!dirty_subgrid, "sub-grid moves must not mark draft_dirty");
    assert_eq!(pos_subgrid, (48.0, 48.0));

    // 2. Real drag across multiple grid cells (still mid-drag).
    for step in 1..=5 {
        on_engine(&mut app, move |st| {
            st.studio_mouse_move(
                100.0 + step as f64 * 20.0,
                100.0 + step as f64 * 16.0,
                100.0,
                100.0,
                false,
            );
        });
    }
    // Simulate a due autosave timer while drag is active; tick_workflow_studio must NOT fire it.
    let (rev_mid_drag, dirty_mid_drag, modal_epoch_mid, pos_mid_drag) = on_engine(&mut app, |st| {
        st.infra.studio.autosave_due_ms.store(1, Ordering::SeqCst);
        st.tick_workflow_studio();
        (
            st.wf_studio.studio_core.lock().unwrap().local_revision,
            st.wf_studio.draft_dirty.get(),
            st.wf_studio.modal_owner_epoch.get(),
            st.wf_studio.positions.get()["n00"],
        )
    });
    assert!(
        h.pos_notifications.load(Ordering::SeqCst) > 0,
        "real grid moves must update s.positions"
    );
    assert_eq!(
        rev_mid_drag, rev_start,
        "mid-drag moves must defer studio_dispatch until studio_drag_end"
    );
    assert!(dirty_mid_drag, "first real move must mark draft_dirty");
    assert_eq!(
        h.save_draft_calls.load(Ordering::SeqCst),
        0,
        "tick_workflow_studio must not autosave while drag is active"
    );
    assert_eq!(
        modal_epoch_mid, modal_epoch_start,
        "modal_owner_epoch must not bump during drag"
    );
    assert_ne!(pos_mid_drag, orig_pos);

    // 3. Release drag -> exactly 1 committed studio_dispatch update.
    let (rev_after_end, modal_epoch_end) = on_engine(&mut app, |st| {
        st.studio_drag_end();
        (
            st.wf_studio.studio_core.lock().unwrap().local_revision,
            st.wf_studio.modal_owner_epoch.get(),
        )
    });
    assert_eq!(
        rev_after_end - rev_start,
        1,
        "studio_drag_end must perform exactly 1 studio_dispatch commit"
    );
    assert_eq!(
        modal_epoch_end, modal_epoch_start,
        "LocalDocEdited without modal changes must not bump modal_owner_epoch"
    );

    // 4. Undo restores pre-drag coordinates; Redo restores post-drag coordinates.
    let pos_after_undo = on_engine(&mut app, |st| {
        st.studio_undo();
        st.wf_studio.positions.get()["n00"]
    });
    assert_eq!(pos_after_undo, orig_pos, "undo must restore pre-drag pos");

    let pos_after_redo = on_engine(&mut app, |st| {
        st.studio_redo();
        st.wf_studio.positions.get()["n00"]
    });
    assert_eq!(
        pos_after_redo, pos_mid_drag,
        "redo must restore post-drag pos"
    );
}

#[test]
fn studio_pan_and_zoom_emit_single_viewport_notification_and_zero_card_rebuilds() {
    let mut app = start_perf_app("perf-pan-zoom");
    let h = app.harness.clone();

    let created_or_styled_cards = Arc::new(AtomicUsize::new(0));
    let text_updates = Arc::new(AtomicUsize::new(0));
    let c_cnt = created_or_styled_cards.clone();
    let t_cnt = text_updates.clone();
    app.observe(move |_, batch| {
        for item in &batch.items {
            match item {
                MountItem::Create { .. } | MountItem::ViewStyle { .. } => {
                    c_cnt.fetch_add(1, Ordering::SeqCst);
                }
                MountItem::Text { .. } => {
                    t_cnt.fetch_add(1, Ordering::SeqCst);
                }
                _ => {}
            }
        }
    });

    // Reset counters before pan/zoom sequence.
    h.vp_notifications.store(0, Ordering::SeqCst);
    created_or_styled_cards.store(0, Ordering::SeqCst);
    text_updates.store(0, Ordering::SeqCst);
    let wc_before = app.work_counts().unwrap();

    // 1. Wheel pan: 10 events -> 10 viewport notifications, 0 card rebuilds, 0 text updates.
    for _ in 0..10 {
        on_engine(&mut app, |st| {
            st.studio_wheel(12.0, 8.0, false, 600.0, 400.0);
        });
    }
    assert_eq!(
        h.vp_notifications.load(Ordering::SeqCst),
        10,
        "each wheel pan must emit exactly 1 viewport signal notification"
    );
    assert_eq!(
        text_updates.load(Ordering::SeqCst),
        0,
        "wheel pan must not rebuild card text nodes"
    );

    // 2. Wheel zoom: 10 events -> 10 viewport notifications, 0 card creations/style rebuilds.
    h.vp_notifications.store(0, Ordering::SeqCst);
    for i in 0..10 {
        on_engine(&mut app, move |st| {
            let dy = if i % 2 == 0 { -12.0 } else { 12.0 };
            st.studio_wheel(0.0, dy, true, 600.0, 400.0);
        });
    }
    assert_eq!(
        h.vp_notifications.load(Ordering::SeqCst),
        10,
        "each wheel zoom must emit exactly 1 viewport signal notification"
    );

    // 3. Drag-pan: 10 mouse moves -> 10 viewport notifications.
    h.vp_notifications.store(0, Ordering::SeqCst);
    on_engine(&mut app, |st| {
        st.studio_begin_canvas_pan(200.0, 200.0);
    });
    for i in 1..=10 {
        on_engine(&mut app, move |st| {
            st.studio_mouse_move(
                200.0 + i as f64 * 5.0,
                200.0 + i as f64 * 3.0,
                0.0,
                0.0,
                false,
            );
        });
    }
    on_engine(&mut app, |st| st.studio_drag_end());
    assert_eq!(
        h.vp_notifications.load(Ordering::SeqCst),
        10,
        "each drag-pan move must emit exactly 1 viewport signal notification"
    );

    let wc_after = app.work_counts().unwrap();
    assert_eq!(
        created_or_styled_cards.load(Ordering::SeqCst),
        0,
        "pan/zoom must cause 0 card view creations or style rebuilds"
    );
    assert_eq!(
        wc_after.list_binds - wc_before.list_binds,
        0,
        "pan/zoom must cause 0 list_binds / items_src rebuilds"
    );
}

#[test]
fn studio_canvas_50_node_1080p_painter_and_headless_benchmark() {
    let mut app = start_perf_app("perf-benchmark");
    let h = app.harness.clone();

    let grid_paints = Arc::new(AtomicUsize::new(0));
    let edges_paints = Arc::new(AtomicUsize::new(0));
    let grid_strokes = Arc::new(AtomicUsize::new(0));
    let total_canvas_ops = Arc::new(AtomicUsize::new(0));

    let gp = grid_paints.clone();
    let ep = edges_paints.clone();
    let gs = grid_strokes.clone();
    let tco = total_canvas_ops.clone();

    app.observe(move |_, batch| {
        for item in &batch.items {
            if let MountItem::Canvas { drawing, .. } = item {
                tco.fetch_add(drawing.ops.len(), Ordering::SeqCst);
                if is_grid_drawing(&drawing.ops) {
                    gp.fetch_add(1, Ordering::SeqCst);
                    let strokes = drawing
                        .ops
                        .iter()
                        .filter(|op| matches!(op, CanvasOp::Stroke(_)))
                        .count();
                    gs.store(strokes, Ordering::SeqCst);
                } else if drawing.ops.iter().any(|op| matches!(op, CanvasOp::Save)) {
                    ep.fetch_add(1, Ordering::SeqCst);
                }
            }
        }
    });

    // 1. Measure single grid paint at 1920x1080 @ 1.0 zoom and @ 0.65 zoom.
    on_engine(&mut app, |st| {
        st.wf_studio.viewport_w.set(1920.0);
        st.wf_studio.viewport_h.set(1080.0);
        st.wf_studio.viewport.set(StudioViewport {
            pan_x: 25.0,
            pan_y: 24.0,
            zoom: 1.0,
        });
    });
    let strokes_1_0 = grid_strokes.load(Ordering::SeqCst);
    assert!(
        strokes_1_0 > 0 && strokes_1_0 <= 65,
        "1080p @ 1.0 zoom grid strokes must be in 1..=65, got {strokes_1_0}"
    );
    assert!(
        2691 / strokes_1_0 >= 40,
        "expected >=40x reduction vs 2,691 fill_rect baseline at 1.0 zoom (got {strokes_1_0})"
    );

    on_engine(&mut app, |st| {
        st.wf_studio.viewport.set(StudioViewport {
            pan_x: 25.0,
            pan_y: 24.0,
            zoom: 0.65,
        });
    });
    let strokes_0_65 = grid_strokes.load(Ordering::SeqCst);
    assert!(
        strokes_0_65 > 0 && strokes_0_65 <= 65,
        "1080p @ 0.65 zoom grid strokes must be in 1..=65, got {strokes_0_65}"
    );
    assert!(
        6360 / strokes_0_65 >= 40,
        "expected >=40x reduction vs 6,360 fill_rect baseline at 0.65 zoom (got {strokes_0_65})"
    );

    // Reset to 1.0 zoom before running 120 drag + 120 pan/zoom benchmark.
    on_engine(&mut app, |st| {
        st.wf_studio.viewport.set(StudioViewport {
            pan_x: 24.0,
            pan_y: 24.0,
            zoom: 1.0,
        });
    });

    // 2. 120 node drag moves.
    grid_paints.store(0, Ordering::SeqCst);
    edges_paints.store(0, Ordering::SeqCst);
    total_canvas_ops.store(0, Ordering::SeqCst);
    h.pos_notifications.store(0, Ordering::SeqCst);
    let wc_before_drag = app.work_counts().unwrap();
    let rev_before = on_engine(&mut app, |st| {
        st.studio_begin_node_drag("n00", 100.0, 100.0);
        st.wf_studio.studio_core.lock().unwrap().local_revision
    });

    let mut drag_times = Vec::with_capacity(120);
    for i in 1..=120 {
        let t0 = Instant::now();
        on_engine(&mut app, move |st| {
            st.studio_mouse_move(
                100.0 + i as f64 * 2.0,
                100.0 + i as f64,
                100.0,
                100.0,
                false,
            );
        });
        drag_times.push(t0.elapsed().as_micros());
    }
    let rev_mid = on_engine(&mut app, |st| {
        st.wf_studio.studio_core.lock().unwrap().local_revision
    });
    on_engine(&mut app, |st| st.studio_drag_end());
    let rev_end = on_engine(&mut app, |st| {
        st.wf_studio.studio_core.lock().unwrap().local_revision
    });
    let wc_after_drag = app.work_counts().unwrap();

    let drag_grid_paints = grid_paints.load(Ordering::SeqCst);
    println!(
        "AFTER GRID STROKES: @1.0={strokes_1_0} (baseline=2691, {:.1}x) @0.65={strokes_0_65} (baseline=6360, {:.1}x)",
        2691.0 / strokes_1_0 as f64,
        6360.0 / strokes_0_65 as f64
    );
    println!(
        "AFTER DRAG (120 moves): p50={:.2}ms p95={:.2}ms grid_paints={} edges_paints={} canvas_ops={} pos_notifs={} mid_drag_core_revs={} end_core_revs={} commits={} mount_items={} layouts={}",
        percentile_ms(&mut drag_times, 0.50),
        percentile_ms(&mut drag_times, 0.95),
        drag_grid_paints,
        edges_paints.load(Ordering::SeqCst),
        total_canvas_ops.load(Ordering::SeqCst),
        h.pos_notifications.load(Ordering::SeqCst),
        rev_mid - rev_before,
        rev_end - rev_before,
        wc_after_drag.commits - wc_before_drag.commits,
        wc_after_drag.mount_items - wc_before_drag.mount_items,
        wc_after_drag.layouts - wc_before_drag.layouts,
    );
    assert_eq!(
        drag_grid_paints, 0,
        "grid must repaint 0 times during node drag"
    );
    assert_eq!(
        rev_mid - rev_before,
        0,
        "0 mid-drag studio_dispatch commits"
    );
    assert_eq!(
        rev_end - rev_before,
        1,
        "1 studio_dispatch commit on drag_end"
    );

    // 3. 120 pan/zoom events.
    grid_paints.store(0, Ordering::SeqCst);
    edges_paints.store(0, Ordering::SeqCst);
    total_canvas_ops.store(0, Ordering::SeqCst);
    h.vp_notifications.store(0, Ordering::SeqCst);
    let wc_before_pz = app.work_counts().unwrap();

    let mut pz_times = Vec::with_capacity(120);
    for i in 0..120 {
        let t0 = Instant::now();
        on_engine(&mut app, move |st| {
            if i % 2 == 0 {
                st.studio_wheel(4.0, 2.0, false, 960.0, 540.0);
            } else {
                let dy = if (i / 2) % 2 == 0 { -10.0 } else { 10.0 };
                st.studio_wheel(0.0, dy, true, 960.0, 540.0);
            }
        });
        pz_times.push(t0.elapsed().as_micros());
    }
    let wc_after_pz = app.work_counts().unwrap();

    println!(
        "AFTER PAN/ZOOM (120 events): p50={:.2}ms p95={:.2}ms grid_paints={} edges_paints={} canvas_ops={} vp_notifs={} commits={} mount_items={} layouts={}",
        percentile_ms(&mut pz_times, 0.50),
        percentile_ms(&mut pz_times, 0.95),
        grid_paints.load(Ordering::SeqCst),
        edges_paints.load(Ordering::SeqCst),
        total_canvas_ops.load(Ordering::SeqCst),
        h.vp_notifications.load(Ordering::SeqCst),
        wc_after_pz.commits - wc_before_pz.commits,
        wc_after_pz.mount_items - wc_before_pz.mount_items,
        wc_after_pz.layouts - wc_before_pz.layouts,
    );
    assert_eq!(
        h.vp_notifications.load(Ordering::SeqCst),
        120,
        "120 pan/zoom events must emit exactly 120 viewport notifications"
    );
}

#[test]
fn studio_inspector_typing_50_nodes_decouples_canvas_and_debounces_validation() {
    let mut app = start_perf_app("perf-inspector-typing");

    let edges_paints = Arc::new(AtomicUsize::new(0));
    let minimap_paints = Arc::new(AtomicUsize::new(0));
    let grid_paints = Arc::new(AtomicUsize::new(0));

    let ep = edges_paints.clone();
    let mp = minimap_paints.clone();
    let gp = grid_paints.clone();
    app.observe(move |_, batch| {
        for item in &batch.items {
            if let MountItem::Canvas { drawing, .. } = item {
                if is_grid_drawing(&drawing.ops) {
                    gp.fetch_add(1, Ordering::SeqCst);
                } else if drawing.ops.iter().any(|op| matches!(op, CanvasOp::Save)) {
                    ep.fetch_add(1, Ordering::SeqCst);
                } else if drawing
                    .ops
                    .iter()
                    .any(|op| matches!(op, CanvasOp::FillRect { .. }))
                {
                    mp.fetch_add(1, Ordering::SeqCst);
                }
            }
        }
    });

    // Select node n00 and settle before measuring keystrokes.
    on_engine(&mut app, |st| {
        st.studio_select_node_silent("n00");
        st.studio_recompute_local_validation();
    });
    edges_paints.store(0, Ordering::SeqCst);
    minimap_paints.store(0, Ordering::SeqCst);
    grid_paints.store(0, Ordering::SeqCst);
    let wc_before = app.work_counts().unwrap();

    // 1. 50 consecutive inspector-only keystrokes across notes, cwd, driver, autonomy, protected_paths.
    let mut key_times = Vec::with_capacity(50);
    let mut buf = String::new();
    for i in 0..50 {
        buf.push((b'a' + (i % 26) as u8) as char);
        let text = buf.clone();
        let t0 = Instant::now();
        on_engine(&mut app, move |st| match i % 5 {
            0 => st.studio_set_sel_notes(&text),
            1 => st.studio_set_sel_cwd(&format!("/tmp/work/{text}")),
            2 => st.studio_set_sel_driver(&text),
            3 => st.studio_set_sel_autonomy(&text),
            _ => st.studio_set_sel_protected(&format!("src/{text}.rs")),
        });
        key_times.push(t0.elapsed().as_micros());
    }
    let wc_after_insp = app.work_counts().unwrap();
    let insp_edges = edges_paints.load(Ordering::SeqCst);
    let insp_minimap = minimap_paints.load(Ordering::SeqCst);
    let insp_grid = grid_paints.load(Ordering::SeqCst);
    let insp_list_binds = wc_after_insp.list_binds - wc_before.list_binds;

    let (dirty_after_insp, val_due_after_insp) = on_engine(&mut app, |st| {
        (
            st.wf_studio.graph_dirty.get_untracked(),
            st.infra.studio.local_val_due_ms.load(Ordering::SeqCst),
        )
    });

    println!(
        "AFTER INSPECTOR-ONLY TYPING (50 keys on 50 nodes): p50={:.2}ms p95={:.2}ms edges_paints={} minimap_paints={} grid_paints={} list_binds={} val_due_pending={}",
        percentile_ms(&mut key_times, 0.50),
        percentile_ms(&mut key_times, 0.95),
        insp_edges,
        insp_minimap,
        insp_grid,
        insp_list_binds,
        val_due_after_insp > 0,
    );

    assert_eq!(
        insp_edges, 0,
        "inspector-only typing must trigger 0 studio_edges_painter repaints"
    );
    assert_eq!(
        insp_minimap, 0,
        "inspector-only typing must trigger 0 minimap_painter repaints"
    );
    assert_eq!(
        insp_list_binds, 0,
        "inspector-only typing must trigger 0 items_src card rebuilds"
    );
    assert!(
        dirty_after_insp,
        "graph_dirty must remain accurate after inspector-only edits"
    );
    assert!(
        val_due_after_insp > 0,
        "local validation must be debounced (pending) immediately after inspector typing"
    );

    // 2. Canvas-visible field edits (title, goal, command) update card display without repainting edges or minimap.
    edges_paints.store(0, Ordering::SeqCst);
    minimap_paints.store(0, Ordering::SeqCst);
    let (card_epoch_before, topo_epoch_before) = on_engine(&mut app, |st| {
        (
            st.wf_studio.card_render_epoch.get_untracked(),
            st.wf_studio.topology_epoch.get_untracked(),
        )
    });
    on_engine(&mut app, |st| {
        st.studio_set_sel_title("Updated Title");
        st.studio_set_sel_goal("Updated Goal");
        st.studio_set_sel_command("cargo test");
    });
    let (card_epoch_after, topo_epoch_after) = on_engine(&mut app, |st| {
        (
            st.wf_studio.card_render_epoch.get_untracked(),
            st.wf_studio.topology_epoch.get_untracked(),
        )
    });
    assert_eq!(
        edges_paints.load(Ordering::SeqCst),
        0,
        "canvas-visible field typing must trigger 0 studio_edges_painter repaints"
    );
    assert_eq!(
        minimap_paints.load(Ordering::SeqCst),
        0,
        "canvas-visible field typing must trigger 0 minimap_painter repaints"
    );
    assert_eq!(
        topo_epoch_after, topo_epoch_before,
        "canvas-visible field typing must not bump topology_epoch"
    );
    assert!(
        card_epoch_after > card_epoch_before,
        "canvas-visible field typing must bump card_render_epoch"
    );
    assert!(
        app.screen()
            .texts()
            .iter()
            .any(|t| t.contains("Updated Title")),
        "canvas-visible title edit must appear on rendered canvas card"
    );

    // 3. Flushing pending debounced validation on node switch runs validation synchronously.
    let val_due_after_switch = on_engine(&mut app, |st| {
        st.studio_select_node_silent("n01");
        st.infra.studio.local_val_due_ms.load(Ordering::SeqCst)
    });
    assert_eq!(
        val_due_after_switch, 0,
        "node switch must flush pending debounced local validation synchronously"
    );
}
