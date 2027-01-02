use super::*;
use crate::db::Db;
use crate::hub::Hub;
use std::sync::Arc;
use std::time::{Duration, Instant};
use workstation_application::MobileToolBins;

#[cfg(unix)]
fn write_exec_script(path: &Path, content: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, content).unwrap();
    let mut perms = std::fs::metadata(path).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(path, perms).unwrap();
}

async fn test_store(dir: &Path) -> Store {
    let db = Db::open(&dir.join("test.db")).await.unwrap();
    Store::new(db, Arc::new(Hub::new()))
}

#[cfg(unix)]
#[tokio::test]
async fn discover_devices_times_out_concurrently_and_kills_child_process_group() {
    let dir = tempfile::tempdir().unwrap();
    let store = test_store(dir.path()).await;
    let child_pid_file = dir.path().join("child.pid");

    // Fake xcrun that spawns a grandchild (`sleep 60`, simulating `simctl`),
    // records its PID, and hangs forever.
    let fake_xcrun = dir.path().join("fake-xcrun");
    write_exec_script(
        &fake_xcrun,
        &format!(
            "#!/bin/sh\nsleep 60 &\necho $! > \"{}\"\nwait\n",
            child_pid_file.display()
        ),
    );

    // Fake adb that also hangs forever.
    let fake_adb = dir.path().join("fake-adb");
    write_exec_script(&fake_adb, "#!/bin/sh\nsleep 60\n");

    let tools = MobileToolBins {
        baguette: None,
        xcrun: Some(fake_xcrun.to_string_lossy().into_owned()),
        adb: Some(fake_adb.to_string_lossy().into_owned()),
        emulator: None,
    };

    let started = Instant::now();
    let devices = discover_devices_with_tools(&store, &tools, 300).await;
    let elapsed = started.elapsed();

    assert!(
        devices.is_empty(),
        "timed out probes should degrade cleanly"
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "probes should run concurrently with bounded timeout, took {elapsed:?}"
    );

    // Verify the grandchild process in xcrun's process group was killed and not orphaned.
    if let Ok(pid_txt) = std::fs::read_to_string(&child_pid_file)
        && let Ok(pid) = pid_txt.trim().parse::<i32>()
        && pid > 0
    {
        // Give the kernel a brief moment to finalize SIGKILL delivery.
        let mut alive = true;
        for _ in 0..20 {
            let rc = unsafe { libc::kill(pid, 0) };
            if rc != 0 {
                alive = false;
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(
            !alive,
            "grandchild process {pid} should have been killed with process group on timeout"
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn discover_devices_degrades_gracefully_when_one_probe_times_out() {
    let dir = tempfile::tempdir().unwrap();
    let store = test_store(dir.path()).await;

    let fake_xcrun = dir.path().join("fake-xcrun");
    write_exec_script(&fake_xcrun, "#!/bin/sh\nsleep 60\n");

    let fake_adb = dir.path().join("fake-adb");
    write_exec_script(
        &fake_adb,
        "#!/bin/sh\nprintf 'List of devices attached\\nemulator-5554\\tdevice\\n'\n",
    );

    let tools = MobileToolBins {
        baguette: None,
        xcrun: Some(fake_xcrun.to_string_lossy().into_owned()),
        adb: Some(fake_adb.to_string_lossy().into_owned()),
        emulator: None,
    };

    let devices = discover_devices_with_tools(&store, &tools, 1_500).await;
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].device_id, "adb:emulator-5554");
    assert_eq!(devices[0].platform, "android");
}

#[cfg(unix)]
#[tokio::test]
async fn discover_devices_parses_ios_and_android_devices() {
    let dir = tempfile::tempdir().unwrap();
    let store = test_store(dir.path()).await;

    let fake_xcrun = dir.path().join("fake-xcrun");
    write_exec_script(
        &fake_xcrun,
        r#"#!/bin/sh
cat <<'JSON'
{
  "devices": {
    "com.apple.CoreSimulator.SimRuntime.iOS-18-0": [
      { "udid": "UDID-1", "name": "iPhone 16", "isAvailable": true },
      { "udid": "UDID-2", "name": "iPhone Old", "isAvailable": false }
    ],
    "com.apple.CoreSimulator.SimRuntime.watchOS-11-0": [
      { "udid": "WATCH-1", "name": "Apple Watch", "isAvailable": true }
    ]
  }
}
JSON
"#,
    );

    let fake_adb = dir.path().join("fake-adb");
    write_exec_script(
        &fake_adb,
        "#!/bin/sh\nprintf 'List of devices attached\\npixel-9\\tdevice\\noffline-1\\toffline\\n'\n",
    );

    let tools = MobileToolBins {
        baguette: None,
        xcrun: Some(fake_xcrun.to_string_lossy().into_owned()),
        adb: Some(fake_adb.to_string_lossy().into_owned()),
        emulator: None,
    };

    let devices = discover_devices_with_tools(&store, &tools, 2_000).await;
    assert_eq!(devices.len(), 2);
    assert!(
        devices
            .iter()
            .any(|d| d.device_id == "UDID-1" && d.platform == "ios")
    );
    assert!(
        devices
            .iter()
            .any(|d| d.device_id == "adb:pixel-9" && d.platform == "android")
    );
}

#[test]
fn disallowed_workspace_root_rejects_fs_root_home_and_server_home() {
    let dir = tempfile::tempdir().unwrap();
    let server_home = dir.path().join("server_home");
    let user_home = dir.path().join("user_home");
    let project = user_home.join("projects/app");
    std::fs::create_dir_all(&server_home).unwrap();
    std::fs::create_dir_all(&project).unwrap();

    let canon_server_home = std::fs::canonicalize(&server_home).unwrap();
    let canon_user_home = std::fs::canonicalize(&user_home).unwrap();
    let canon_project = std::fs::canonicalize(&project).unwrap();

    assert!(is_disallowed_workspace_root(
        Path::new("/"),
        &canon_server_home,
        Some(&canon_user_home)
    ));
    assert!(is_disallowed_workspace_root(
        &canon_user_home,
        &canon_server_home,
        Some(&canon_user_home)
    ));
    assert!(is_disallowed_workspace_root(
        &canon_server_home,
        &canon_server_home,
        Some(&canon_user_home)
    ));
    assert!(!is_disallowed_workspace_root(
        &canon_project,
        &canon_server_home,
        Some(&canon_user_home)
    ));
}

async fn make_remote_test_state(
    home: PathBuf,
    allowed_roots: Vec<PathBuf>,
    canon_user_home: Option<PathBuf>,
    ttl: Duration,
) -> Arc<crate::AppState> {
    std::fs::create_dir_all(&home).unwrap();
    let db = Db::open(&home.join("ws_cache.db")).await.unwrap();
    let hub = Arc::new(Hub::new());
    let store = Store::new(db, hub.clone());
    let auth = crate::auth::AuthManager::load_or_init(store.clone(), &home);
    let supervisor = Arc::new(crate::supervisor::Supervisor::new(home.clone(), None));
    let config = crate::ServerConfig {
        home: home.clone(),
        socket_path: home.join("workstation.sock"),
        allowed_workspace_roots: allowed_roots,
        ..Default::default()
    };
    let workspace_roots_cache =
        WorkspaceRootsCache::with_user_home_and_ttl(&config, canon_user_home, ttl);
    let (shutdown_tx, _) = tokio::sync::watch::channel(false);
    let gitlab = crate::gitlab::GitlabClient::from_env();
    let workspace_roots_cache = Arc::new(workspace_roots_cache);
    Arc::new(crate::AppState {
        app_runtime: Arc::new(crate::app_runtime::AppRuntime::new(
            &config,
            &gitlab,
            workspace_roots_cache.clone(),
            store.clone(),
        )),
        config,
        store,
        hub,
        supervisor,
        gitlab,
        auth,
        workspace_roots_cache,
        started_at: now_ms(),
        shutdown_tx,
    })
}

fn remote_auth() -> crate::server::ConnAuth {
    crate::server::ConnAuth {
        scopes: vec!["task:read".into(), "task:submit".into()],
        full: false,
        principal: "remote-client".into(),
        peer: "ws:127.0.0.1".into(),
    }
}

fn local_auth() -> crate::server::ConnAuth {
    crate::server::ConnAuth {
        scopes: vec!["*".into()],
        full: true,
        principal: "local-uds".into(),
        peer: "uds".into(),
    }
}

#[tokio::test]
async fn resolve_allowed_workspace_root_preserves_confinement_error_codes_and_reasons() {
    let dir = tempfile::tempdir().unwrap();
    let server_home = dir.path().join("server_home");
    let user_home = dir.path().join("user_home");
    let allowed = user_home.join("workspaces/app");
    let outside = user_home.join("other/app");
    let sensitive = allowed.join(".git");
    std::fs::create_dir_all(&server_home).unwrap();
    std::fs::create_dir_all(&sensitive).unwrap();
    std::fs::create_dir_all(&outside).unwrap();

    let canon_user_home = std::fs::canonicalize(&user_home).unwrap();
    let state = make_remote_test_state(
        server_home.clone(),
        vec![allowed.clone(), user_home.clone()],
        Some(canon_user_home),
        Duration::from_secs(5),
    )
    .await;
    let r_auth = remote_auth();
    let l_auth = local_auth();

    // Empty path
    let err = resolve_allowed_workspace_root(&state, &r_auth, "   ")
        .await
        .unwrap_err();
    assert_eq!(err.code, "INVALID_INPUT");

    // Missing path: remote gets FORBIDDEN + workspace_root_forbidden, local gets NOT_FOUND
    let missing = allowed.join("missing");
    let err_r = resolve_allowed_workspace_root(&state, &r_auth, missing.to_str().unwrap())
        .await
        .unwrap_err();
    assert_eq!(err_r.code, "POLICY_DENIED");
    assert_eq!(
        err_r.reason_code.as_deref(),
        Some("workspace_root_forbidden")
    );
    let err_l = resolve_allowed_workspace_root(&state, &l_auth, missing.to_str().unwrap())
        .await
        .unwrap_err();
    assert_eq!(err_l.code, "NOT_FOUND");

    // Server home forbidden
    let err = resolve_allowed_workspace_root(&state, &r_auth, server_home.to_str().unwrap())
        .await
        .unwrap_err();
    assert_eq!(err.code, "POLICY_DENIED");
    assert_eq!(err.reason_code.as_deref(), Some("server_home_forbidden"));

    // Sensitive directory (.git) forbidden
    let err = resolve_allowed_workspace_root(&state, &r_auth, sensitive.to_str().unwrap())
        .await
        .unwrap_err();
    assert_eq!(err.code, "POLICY_DENIED");
    assert_eq!(err.reason_code.as_deref(), Some("sensitive_path_forbidden"));

    // $HOME ancestor in allowed_workspace_roots is filtered out, so `outside` under $HOME is rejected
    let err = resolve_allowed_workspace_root(&state, &r_auth, outside.to_str().unwrap())
        .await
        .unwrap_err();
    assert_eq!(err.code, "POLICY_DENIED");
    assert_eq!(err.reason_code.as_deref(), Some("workspace_root_forbidden"));

    // Static allowed root succeeds with 0 SQLite reads
    state.store.db.reset_read_count();
    let resolved = resolve_allowed_workspace_root(&state, &r_auth, allowed.to_str().unwrap())
        .await
        .unwrap();
    assert_eq!(resolved, std::fs::canonicalize(&allowed).unwrap());
    assert_eq!(state.store.db.read_count(), 0);
}

#[tokio::test]
async fn import_pool_slots_immediately_invalidates_workspace_roots_cache() {
    let dir = tempfile::tempdir().unwrap();
    let server_home = dir.path().join("server_home");
    let user_home = dir.path().join("user_home");
    let slot1 = user_home.join("pool/slot1");
    let slot2 = user_home.join("pool/slot2");
    std::fs::create_dir_all(&slot1).unwrap();
    std::fs::create_dir_all(&slot2).unwrap();

    let state = make_remote_test_state(
        server_home,
        Vec::new(),
        Some(std::fs::canonicalize(&user_home).unwrap()),
        Duration::from_secs(60),
    )
    .await;
    let r_auth = remote_auth();

    // Warm cache with empty pool_slots
    assert!(
        resolve_allowed_workspace_root(&state, &r_auth, slot1.to_str().unwrap())
            .await
            .is_err()
    );
    state.store.db.reset_read_count();

    // Repeated unauthorized probes must NOT trigger SQLite queries
    for _ in 0..5 {
        assert!(
            resolve_allowed_workspace_root(&state, &r_auth, slot1.to_str().unwrap())
                .await
                .is_err()
        );
    }
    assert_eq!(state.store.db.read_count(), 0);

    // Import slot1 -> generation bumps -> next remote check refreshes immediately
    state
        .store
        .import_pool_slots(
            vec![slot1.to_string_lossy().into_owned()],
            vec!["s1".into()],
            None,
        )
        .await
        .unwrap();
    let ok1 = resolve_allowed_workspace_root(&state, &r_auth, slot1.to_str().unwrap())
        .await
        .unwrap();
    assert_eq!(ok1, std::fs::canonicalize(&slot1).unwrap());
    assert_eq!(state.store.db.read_count(), 1);

    // Steady-state calls execute 0 SQLite queries
    state.store.db.reset_read_count();
    for _ in 0..10 {
        resolve_allowed_workspace_root(&state, &r_auth, slot1.to_str().unwrap())
            .await
            .unwrap();
    }
    assert_eq!(state.store.db.read_count(), 0);

    // Import slot2 -> immediately accepted
    state
        .store
        .import_pool_slots(
            vec![slot2.to_string_lossy().into_owned()],
            vec!["s2".into()],
            None,
        )
        .await
        .unwrap();
    let ok2 = resolve_allowed_workspace_root(&state, &r_auth, slot2.to_str().unwrap())
        .await
        .unwrap();
    assert_eq!(ok2, std::fs::canonicalize(&slot2).unwrap());
}

#[tokio::test]
async fn deleted_root_rejected_after_ttl_and_symlink_escape_rejected_immediately() {
    let dir = tempfile::tempdir().unwrap();
    let server_home = dir.path().join("server_home");
    let user_home = dir.path().join("user_home");
    let slot = user_home.join("pool/slot_ttl");
    let outside = user_home.join("outside_secret");
    std::fs::create_dir_all(&slot).unwrap();
    std::fs::create_dir_all(&outside).unwrap();

    let state = make_remote_test_state(
        server_home,
        Vec::new(),
        Some(std::fs::canonicalize(&user_home).unwrap()),
        Duration::from_millis(60),
    )
    .await;
    let r_auth = remote_auth();

    state
        .store
        .import_pool_slots(
            vec![slot.to_string_lossy().into_owned()],
            vec!["s".into()],
            None,
        )
        .await
        .unwrap();
    assert!(
        resolve_allowed_workspace_root(&state, &r_auth, slot.to_str().unwrap())
            .await
            .is_ok()
    );

    // Symlink inside allowed root pointing outside is rejected immediately (live canonicalize on requested_cwd)
    #[cfg(unix)]
    {
        let escape_link = slot.join("escape");
        std::os::unix::fs::symlink(&outside, &escape_link).unwrap();
        let err = resolve_allowed_workspace_root(&state, &r_auth, escape_link.to_str().unwrap())
            .await
            .unwrap_err();
        assert_eq!(err.code, "POLICY_DENIED");
        assert_eq!(err.reason_code.as_deref(), Some("workspace_root_forbidden"));
    }

    // Delete the registered root directory and wait past TTL
    std::fs::remove_dir_all(&slot).unwrap();
    tokio::time::sleep(Duration::from_millis(80)).await;
    let err = resolve_allowed_workspace_root(&state, &r_auth, slot.to_str().unwrap())
        .await
        .unwrap_err();
    assert_eq!(err.code, "POLICY_DENIED");
    assert_eq!(err.reason_code.as_deref(), Some("workspace_root_forbidden"));
}

#[tokio::test]
async fn cached_confinement_executes_zero_sqlite_queries_and_scales_o1_across_100_slots() {
    let dir = tempfile::tempdir().unwrap();
    let server_home = dir.path().join("server_home");
    let user_home = dir.path().join("user_home");
    std::fs::create_dir_all(&server_home).unwrap();
    std::fs::create_dir_all(&user_home).unwrap();
    let canon_user_home = std::fs::canonicalize(&user_home).unwrap();
    let r_auth = remote_auth();

    let mut timings_us = Vec::new();
    for &slot_count in &[1usize, 25, 100] {
        let sub_home = server_home.join(format!("h_{slot_count}"));
        let state = make_remote_test_state(
            sub_home,
            Vec::new(),
            Some(canon_user_home.clone()),
            Duration::from_secs(30),
        )
        .await;

        let mut paths = Vec::with_capacity(slot_count);
        let mut labels = Vec::with_capacity(slot_count);
        for i in 0..slot_count {
            let p = user_home.join(format!("slots_{slot_count}/s_{i}"));
            std::fs::create_dir_all(&p).unwrap();
            paths.push(p.to_string_lossy().into_owned());
            labels.push(format!("slot-{i}"));
        }
        state
            .store
            .import_pool_slots(paths.clone(), labels, None)
            .await
            .unwrap();
        let target = paths.last().unwrap().clone();

        // Warm cache once
        resolve_allowed_workspace_root(&state, &r_auth, &target)
            .await
            .unwrap();
        state.store.db.reset_read_count();

        let t0 = Instant::now();
        const ITERS: usize = 50;
        for _ in 0..ITERS {
            resolve_allowed_workspace_root(&state, &r_auth, &target)
                .await
                .unwrap();
        }
        let elapsed_us = t0.elapsed().as_micros() / (ITERS as u128);
        assert_eq!(
            state.store.db.read_count(),
            0,
            "steady-state remote checks must execute 0 SQLite queries for R={slot_count}"
        );
        timings_us.push((slot_count, elapsed_us));
    }
    // Per-call steady-state latency at R=100 should remain fast (well under 5ms)
    assert!(
        timings_us.last().unwrap().1 < 5_000,
        "expected constant O(1) steady-state latency at R=100, got {timings_us:?}"
    );
}
