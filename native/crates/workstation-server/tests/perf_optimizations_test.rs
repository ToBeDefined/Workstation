use serde_json::json;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use workstation_server::{gitops, verify};

/// Serializes tests in this binary that mutate process-global `PATH` or observe
/// the process-global `verify::tree_hash_semaphore()` / timer responsiveness.
fn perf_test_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

#[cfg(unix)]
struct PathRestoreGuard(std::ffi::OsString);

#[cfg(unix)]
impl Drop for PathRestoreGuard {
    fn drop(&mut self) {
        // Safety: guarded by `perf_test_lock()` so no other test in this binary runs concurrently.
        unsafe {
            std::env::set_var("PATH", &self.0);
        }
    }
}

async fn init_git_repo(dir: &Path) {
    let (c, _, e) = gitops::run_git(dir, &["init", "-q"], 10_000).await;
    assert_eq!(c, 0, "git init failed: {e}");
    let (c, _, _) = gitops::run_git(
        dir,
        &["config", "user.email", "perf-test@workstation.local"],
        10_000,
    )
    .await;
    assert_eq!(c, 0);
    let (c, _, _) = gitops::run_git(dir, &["config", "user.name", "Perf Test"], 10_000).await;
    assert_eq!(c, 0);
}

#[tokio::test]
async fn repo_diff_batched_handles_modified_staged_untracked_deleted_renamed_binary_and_unborn_head()
 {
    let _serial = perf_test_lock().lock().await;
    let work = tempfile::tempdir().unwrap();
    let repo = work.path();
    init_git_repo(repo).await;

    // 1. Unborn HEAD with staged file + untracked file
    std::fs::write(repo.join("staged_unborn.txt"), "hello unborn\n").unwrap();
    std::fs::write(repo.join("untracked_unborn.txt"), "hello untracked\n").unwrap();
    let (c, _, e) = gitops::run_git(repo, &["add", "staged_unborn.txt"], 10_000).await;
    assert_eq!(c, 0, "{e}");
    let (files, patch, summary) = gitops::repo_diff(repo).await.unwrap();
    assert_eq!(summary["isGitRepo"], json!(true));
    assert_eq!(files.len(), 2);
    let staged_entry = files
        .iter()
        .find(|f| f.path == "staged_unborn.txt")
        .expect("staged_unborn.txt present");
    assert_eq!(staged_entry.status, "added");
    assert!(staged_entry.staged);
    assert_eq!(staged_entry.old_content, "");
    assert_eq!(staged_entry.new_content, "hello unborn\n");
    assert!(patch.contains("staged_unborn.txt"));
    assert!(patch.contains("--- /dev/null\n+++ b/untracked_unborn.txt\n"));

    // Clean up unborn test files and create initial commit
    let _ = gitops::run_git(repo, &["rm", "--cached", "staged_unborn.txt"], 10_000).await;
    std::fs::remove_file(repo.join("staged_unborn.txt")).unwrap();
    std::fs::remove_file(repo.join("untracked_unborn.txt")).unwrap();

    std::fs::write(repo.join("modified.txt"), "line1\nline2\n").unwrap();
    std::fs::write(repo.join("deleted.txt"), "remove me\n").unwrap();
    std::fs::write(repo.join("rename_old.txt"), "same content\nline two\n").unwrap();
    let (c, _, e) = gitops::run_git(
        repo,
        &["add", "modified.txt", "deleted.txt", "rename_old.txt"],
        10_000,
    )
    .await;
    assert_eq!(c, 0, "{e}");
    let (c, _, e) = gitops::run_git(repo, &["commit", "-q", "-m", "init"], 10_000).await;
    assert_eq!(c, 0, "{e}");

    // 2. Only untracked file (zero tracked changes)
    std::fs::write(repo.join("only_untracked.txt"), "fresh\n").unwrap();
    let (files, patch, summary) = gitops::repo_diff(repo).await.unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "only_untracked.txt");
    assert_eq!(files[0].status, "added");
    assert!(!files[0].staged);
    assert!(files[0].unstaged);
    assert_eq!(summary["files"], json!(1));
    assert!(patch.contains("--- /dev/null\n+++ b/only_untracked.txt\n"));

    // 3. Mixed tracked + untracked + renamed + deleted + staged added + binary
    std::fs::write(repo.join("modified.txt"), "line1\nline2-edited\nline3\n").unwrap();
    std::fs::remove_file(repo.join("deleted.txt")).unwrap();
    let (c, _, e) =
        gitops::run_git(repo, &["mv", "rename_old.txt", "rename_new.txt"], 10_000).await;
    assert_eq!(c, 0, "{e}");
    std::fs::write(repo.join("staged_new.txt"), "brand new\n").unwrap();
    let (c, _, e) = gitops::run_git(repo, &["add", "staged_new.txt"], 10_000).await;
    assert_eq!(c, 0, "{e}");
    std::fs::write(repo.join("binary.bin"), [0u8, 1, 2, 3, 255, 0]).unwrap();

    let (files, patch, summary) = gitops::repo_diff(repo).await.unwrap();
    assert_eq!(summary["isGitRepo"], json!(true));
    assert_eq!(files.len(), 6);

    let mod_f = files.iter().find(|f| f.path == "modified.txt").unwrap();
    assert_eq!(mod_f.status, "modified");
    assert_eq!(mod_f.old_content, "line1\nline2\n");
    assert_eq!(mod_f.new_content, "line1\nline2-edited\nline3\n");
    assert_eq!(mod_f.additions, 2);
    assert_eq!(mod_f.deletions, 1);

    let del_f = files.iter().find(|f| f.path == "deleted.txt").unwrap();
    assert_eq!(del_f.status, "deleted");
    assert_eq!(del_f.old_content, "remove me\n");
    assert_eq!(del_f.new_content, "");
    assert_eq!(del_f.deletions, 1);

    let ren_f = files.iter().find(|f| f.path == "rename_new.txt").unwrap();
    assert_eq!(ren_f.status, "renamed");
    assert_eq!(ren_f.old_path.as_deref(), Some("rename_old.txt"));
    assert_eq!(ren_f.old_content, "same content\nline two\n");
    assert_eq!(ren_f.new_content, "same content\nline two\n");

    let staged_f = files.iter().find(|f| f.path == "staged_new.txt").unwrap();
    assert_eq!(staged_f.status, "added");
    assert!(staged_f.staged);
    assert_eq!(staged_f.old_content, "");
    assert_eq!(staged_f.new_content, "brand new\n");

    let bin_f = files.iter().find(|f| f.path == "binary.bin").unwrap();
    assert_eq!(bin_f.status, "added");
    assert!(patch.contains("Binary files /dev/null and b/binary.bin differ"));
    assert!(patch.contains("modified.txt"));
    assert!(patch.contains("deleted.txt"));
    assert!(patch.contains("staged_new.txt"));
}

#[cfg(unix)]
#[tokio::test]
async fn repo_diff_uses_constant_git_subprocesses_for_25_plus_changed_files() {
    use std::os::unix::fs::PermissionsExt;

    let _serial = perf_test_lock().lock().await;
    let work = tempfile::tempdir().unwrap();
    let repo = work.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    init_git_repo(&repo).await;

    for i in 0..25 {
        std::fs::write(
            repo.join(format!("file_{i:02}.txt")),
            format!("v1 line {i}\n"),
        )
        .unwrap();
    }
    let (c, _, e) = gitops::run_git(&repo, &["add", "."], 10_000).await;
    assert_eq!(c, 0, "{e}");
    let (c, _, e) = gitops::run_git(&repo, &["commit", "-q", "-m", "seed 25 files"], 10_000).await;
    assert_eq!(c, 0, "{e}");

    // Modify all 25 tracked files and add 5 untracked files (30 changed files total)
    for i in 0..25 {
        std::fs::write(
            repo.join(format!("file_{i:02}.txt")),
            format!("v2 line {i}\nextra line {i}\n"),
        )
        .unwrap();
    }
    for i in 0..5 {
        std::fs::write(
            repo.join(format!("untracked_{i}.txt")),
            format!("new {i}\n"),
        )
        .unwrap();
    }

    // Wrap `git` with a counting shim in a temporary bin dir prepended to PATH
    let real_git = std::process::Command::new("which")
        .arg("git")
        .output()
        .ok()
        .and_then(|o| {
            let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if s.is_empty() { None } else { Some(s) }
        })
        .unwrap_or_else(|| "/usr/bin/git".to_string());
    let shim_dir = work.path().join("shim");
    std::fs::create_dir_all(&shim_dir).unwrap();
    let count_log = work.path().join("git_calls.log");
    let shim_git = shim_dir.join("git");
    std::fs::write(
        &shim_git,
        format!(
            "#!/bin/sh\necho \"$@\" >> \"{}\"\nexec \"{}\" \"$@\"\n",
            count_log.display(),
            real_git
        ),
    )
    .unwrap();
    let mut perms = std::fs::metadata(&shim_git).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&shim_git, perms).unwrap();

    let orig_path = std::env::var_os("PATH").unwrap_or_default();
    let mut new_path = std::ffi::OsString::from(shim_dir.as_os_str());
    new_path.push(":");
    new_path.push(&orig_path);
    // Safety: serialized via `perf_test_lock()`; `PathRestoreGuard` restores `PATH`
    // before `work` (and `shim_dir`) is dropped even on unwind.
    let diff_res = {
        let _restore_path = PathRestoreGuard(orig_path);
        unsafe {
            std::env::set_var("PATH", &new_path);
        }
        gitops::repo_diff(&repo).await
    };

    let (files, patch, summary) = diff_res.unwrap();
    assert_eq!(files.len(), 30);
    assert_eq!(summary["files"], json!(30));
    assert!(patch.contains("file_00.txt"));
    assert!(patch.contains("file_24.txt"));
    assert!(patch.contains("untracked_4.txt"));

    let repo_marker = repo.to_string_lossy();
    let calls_raw = std::fs::read_to_string(&count_log).unwrap_or_default();
    let git_invocations: Vec<&str> = calls_raw
        .lines()
        .filter(|l| !l.is_empty() && l.contains(repo_marker.as_ref()))
        .collect();
    assert!(
        !git_invocations.is_empty() && git_invocations.len() <= 4,
        "expected O(1) 1..=4 git invocations for 30 changed files, got {}: {:?}",
        git_invocations.len(),
        git_invocations
    );
}

#[tokio::test]
async fn tree_hash_semaphore_bounds_concurrency_and_releases_permits() {
    let _serial = perf_test_lock().lock().await;
    let dir = tempfile::tempdir().unwrap();
    for i in 0..40 {
        std::fs::write(
            dir.path().join(format!("f_{i}.txt")),
            format!("payload {i}\n"),
        )
        .unwrap();
    }

    let sem = verify::tree_hash_semaphore();
    assert_eq!(sem.available_permits(), verify::TREE_HASH_MAX_CONCURRENCY);

    // Hold all permits except one, verify tree_hash_of still completes and releases its permit
    let held = sem
        .clone()
        .acquire_many_owned((verify::TREE_HASH_MAX_CONCURRENCY - 1) as u32)
        .await
        .unwrap();
    assert_eq!(sem.available_permits(), 1);

    let (oid1, count1) = verify::tree_hash_of(dir.path()).await;
    assert!(!oid1.is_empty());
    assert_eq!(count1, 40);
    assert_eq!(sem.available_permits(), 1);

    // Calling on a nonexistent directory must also release its permit cleanly
    let (oid_missing, count_missing) =
        verify::tree_hash_of(&dir.path().join("does_not_exist")).await;
    assert!(oid_missing.is_empty());
    assert_eq!(count_missing, 0);
    assert_eq!(sem.available_permits(), 1);

    drop(held);
    assert_eq!(sem.available_permits(), verify::TREE_HASH_MAX_CONCURRENCY);
}

#[test]
fn constrained_tokio_runtime_stays_responsive_during_concurrent_tree_hashing() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async {
        let _serial = perf_test_lock().lock().await;
        let dir = tempfile::tempdir().unwrap();
        for i in 0..300 {
            let sub = dir.path().join(format!("pkg_{}", i % 10));
            std::fs::create_dir_all(&sub).unwrap();
            std::fs::write(
                sub.join(format!("file_{i}.rs")),
                format!("pub fn f_{i}() -> usize {{ {i} }}\n").repeat(20),
            )
            .unwrap();
        }

        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_c = stop.clone();
        let max_tick_gap = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let gap_c = max_tick_gap.clone();

        let ticker = tokio::spawn(async move {
            let mut last = Instant::now();
            while !stop_c.load(std::sync::atomic::Ordering::Relaxed) {
                tokio::time::sleep(Duration::from_millis(10)).await;
                let now = Instant::now();
                let gap_ms = now.duration_since(last).as_millis() as u64;
                gap_c.fetch_max(gap_ms, std::sync::atomic::Ordering::Relaxed);
                last = now;
            }
        });

        let mut handles = Vec::new();
        for _ in 0..6 {
            let p = dir.path().to_path_buf();
            handles.push(tokio::spawn(async move { verify::tree_hash_of(&p).await }));
        }
        let mut expected_oid = None;
        for h in handles {
            let (oid, count) = h.await.unwrap();
            assert!(!oid.is_empty());
            assert_eq!(count, 300);
            if let Some(prev) = &expected_oid {
                assert_eq!(prev, &oid);
            } else {
                expected_oid = Some(oid);
            }
        }

        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = ticker.await;
        let worst_gap_ms = max_tick_gap.load(std::sync::atomic::Ordering::Relaxed);
        assert!(
            worst_gap_ms < 500,
            "async timer task stalled for {worst_gap_ms}ms during concurrent tree hashing"
        );
    });
}

#[tokio::test]
async fn execute_verification_multi_command_merges_digests_without_rescanning() {
    let _serial = perf_test_lock().lock().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("warn.log"),
        "src/a.rs:10:1: warning: unused item\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("err1.log"),
        "src/b.rs:20:5: error: type mismatch TS1234\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("err2.log"),
        "src/c.rs:30:1: error: type mismatch TS1234\n",
    )
    .unwrap();
    let snap = verify::snapshot_protected_async(dir.path(), &[]).await;
    let cmds = vec![
        "cat warn.log".to_string(),
        "cat err1.log >&2; exit 1".to_string(),
        "cat err2.log >&2; exit 1".to_string(),
    ];

    let res = verify::execute_verification(&cmds, dir.path(), &snap, 10_000).await;
    let reference = workstation_log_digest::digest_text(
        &res.full_log,
        workstation_log_digest::DigestLimits::default(),
    );
    assert_eq!(res.status, "failed");
    assert_eq!(res.log_digest["errorCount"].as_u64(), Some(2));
    assert_eq!(res.log_digest["warningCount"].as_u64(), Some(1));
    assert_eq!(
        res.log_digest["errorCount"].as_u64(),
        Some(reference.error_count)
    );
    assert_eq!(
        res.log_digest["warningCount"].as_u64(),
        Some(reference.warning_count)
    );
    assert_eq!(
        res.log_digest["signatureHash"].as_str(),
        Some(reference.signature_hash.as_str())
    );
    assert_eq!(
        res.log_digest["perCommand"].as_array().map(|a| a.len()),
        Some(3)
    );
    assert!(!res.signature_hash.is_empty());
    assert!(res.full_log.contains("src/a.rs:10:1: warning"));
    assert!(res.full_log.contains("src/b.rs:20:5: error"));
    assert!(res.full_log.contains("src/c.rs:30:1: error"));
}

#[cfg(unix)]
async fn create_checkpoint_refs_batch(repo: &Path, ref_names: &[String], oid: &str) {
    use std::process::Stdio;
    use tokio::io::AsyncWriteExt;

    let mut cmd = tokio::process::Command::new("git");
    cmd.arg("-C")
        .arg(repo)
        .args(["update-ref", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd.spawn().expect("spawn git update-ref --stdin");
    let mut stdin = child.stdin.take().unwrap();
    let mut payload = String::new();
    for r in ref_names {
        payload.push_str(&format!("update {r} {oid}\n"));
    }
    stdin.write_all(payload.as_bytes()).await.unwrap();
    stdin.shutdown().await.unwrap();
    drop(stdin);
    let out = child.wait_with_output().await.unwrap();
    assert!(
        out.status.success(),
        "create_checkpoint_refs_batch failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(unix)]
#[tokio::test]
async fn cleanup_task_checkpoints_batches_50_refs_in_single_git_spawn_and_cuts_latency() {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Arc;
    use workstation_server::{
        AppState, ServerConfig, auth::AuthManager, db::Db, gitlab::GitlabClient, hub::Hub,
        store::Store, supervisor::Supervisor, types::*,
    };

    let _serial = perf_test_lock().lock().await;
    let work = tempfile::tempdir().unwrap();
    let home = work.path().join("home");
    let repo = work.path().join("repo");
    let non_git = work.path().join("non_git");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&non_git).unwrap();

    init_git_repo(&repo).await;
    std::fs::write(repo.join("seed.txt"), "seed\n").unwrap();
    let (c, _, e) = gitops::run_git(&repo, &["add", "seed.txt"], 10_000).await;
    assert_eq!(c, 0, "{e}");
    let (c, _, e) = gitops::run_git(&repo, &["commit", "-q", "-m", "seed"], 10_000).await;
    assert_eq!(c, 0, "{e}");
    let (c, tree_oid_raw, e) = gitops::run_git(&repo, &["rev-parse", "HEAD^{tree}"], 10_000).await;
    assert_eq!(c, 0, "{e}");
    let tree_oid = tree_oid_raw.trim().to_string();

    // Build AppState backed by an isolated SQLite DB
    let hub = Arc::new(Hub::new());
    let db = Db::open(&home.join("workstation-server.db")).await.unwrap();
    let store = Store::new(db, hub.clone());
    let supervisor = Arc::new(Supervisor::new(home.clone(), None));
    let gitlab = GitlabClient::from_env().with_runtime(store.clone(), home.clone());
    let auth = AuthManager::load_or_init(store.clone(), &home);
    let (shutdown_tx, _) = tokio::sync::watch::channel(false);
    let cfg = ServerConfig {
        home: home.clone(),
        socket_path: home.join("workstation.sock"),
        ..Default::default()
    };
    let workspace_roots_cache = workstation_server::workspace::WorkspaceRootsCache::new(&cfg);
    let workspace_roots_cache = Arc::new(workspace_roots_cache);
    let state = Arc::new(AppState {
        app_runtime: Arc::new(workstation_server::app_runtime::AppRuntime::new(
            &cfg,
            &gitlab,
            workspace_roots_cache.clone(),
            store.clone(),
        )),
        config: cfg,
        store: store.clone(),
        hub,
        supervisor: supervisor.clone(),
        gitlab,
        auth,
        workspace_roots_cache,
        started_at: now_ms(),
        shutdown_tx,
    });

    // Install counting `git` shim in a temp bin dir prepended to PATH
    let real_git = std::process::Command::new("which")
        .arg("git")
        .output()
        .ok()
        .and_then(|o| {
            let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if s.is_empty() { None } else { Some(s) }
        })
        .unwrap_or_else(|| "/usr/bin/git".to_string());
    let shim_dir = work.path().join("shim");
    std::fs::create_dir_all(&shim_dir).unwrap();
    let count_log = work.path().join("git_checkpoint_calls.log");
    let shim_git = shim_dir.join("git");
    std::fs::write(
        &shim_git,
        format!(
            "#!/bin/sh\necho \"$@\" >> \"{}\"\nexec \"{}\" \"$@\"\n",
            count_log.display(),
            real_git
        ),
    )
    .unwrap();
    let mut perms = std::fs::metadata(&shim_git).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&shim_git, perms).unwrap();

    let count_lines = |log_path: &Path| -> Vec<String> {
        std::fs::read_to_string(log_path)
            .unwrap_or_default()
            .lines()
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect()
    };

    let orig_path = std::env::var_os("PATH").unwrap_or_default();
    let mut new_path = std::ffi::OsString::from(shim_dir.as_os_str());
    new_path.push(":");
    new_path.push(&orig_path);

    let (
        empty_spawns,
        non_git_spawns,
        serial_spawns,
        batched_spawns,
        serial_durations,
        batched_durations,
    ) = {
        let _restore_path = PathRestoreGuard(orig_path);
        // Safety: serialized via `perf_test_lock()`; `PathRestoreGuard` restores `PATH`
        // before `work` (and `shim_dir`) is dropped even on unwind.
        unsafe {
            std::env::set_var("PATH", &new_path);
        }

        // 1. Empty / all-empty ref lists must spawn 0 git processes
        let _ = std::fs::remove_file(&count_log);
        gitops::delete_checkpoint_refs(&repo, &[]).await;
        gitops::delete_checkpoint_refs(&repo, &["", ""]).await;
        let empty_spawns = count_lines(&count_log).len();

        // 2. Non-Git directory must spawn 0 git processes (in-process is_git_repo)
        let _ = std::fs::remove_file(&count_log);
        gitops::delete_checkpoint_refs(&non_git, &["refs/workbench/checkpoints/t/r1"]).await;
        let non_git_spawns = count_lines(&count_log).len();

        let runs = 5usize;
        let mut serial_durations = Vec::with_capacity(runs);
        let mut batched_durations = Vec::with_capacity(runs);
        let mut serial_spawns = 0usize;
        let mut batched_spawns = 0usize;
        let repo_str = repo.to_string_lossy().into_owned();

        // 3. Measure serial baseline (50 calls to delete_checkpoint_ref -> 50 spawns)
        for iter in 0..runs {
            let task_id = format!("task_serial_{iter}");
            let ref_names: Vec<String> = (0..50)
                .map(|i| gitops::checkpoint_ref_name(&task_id, &format!("run_{i:03}")))
                .collect();
            create_checkpoint_refs_batch(&repo, &ref_names, &tree_oid).await;

            let _ = std::fs::remove_file(&count_log);
            let t0 = Instant::now();
            for r in &ref_names {
                gitops::delete_checkpoint_ref(&repo, r).await;
            }
            serial_durations.push(t0.elapsed());
            if iter == 0 {
                serial_spawns = count_lines(&count_log).len();
            }
        }

        // 4. Measure batched cleanup_task_checkpoints (50 checkpoints -> 1 spawn)
        for iter in 0..runs {
            let req: LaunchRequest = serde_json::from_value(json!({
                "goal": format!("bench checkpoint cleanup {iter}"),
                "cwd": &repo_str,
            }))
            .unwrap();
            let (task, _) = store.create_task(&req, "in-place").await.unwrap();
            let task_id = task.id;
            let ref_names: Vec<String> = (0..50)
                .map(|i| gitops::checkpoint_ref_name(&task_id, &format!("run_{i:03}")))
                .collect();
            create_checkpoint_refs_batch(&repo, &ref_names, &tree_oid).await;

            for (i, ref_name) in ref_names.iter().enumerate() {
                let cp = CheckpointRecord {
                    id: format!("chk_{iter}_{i:03}"),
                    task_id: task_id.clone(),
                    run_id: format!("run_{i:03}"),
                    attempt: i as i64 + 1,
                    tree_oid: tree_oid.clone(),
                    tree_hash: tree_oid.clone(),
                    ref_name: ref_name.clone(),
                    created_at: now_ms(),
                };
                store.insert_checkpoint(&cp).await.unwrap();
            }
            let cp_dir = home.join("checkpoints").join(&task_id);
            std::fs::create_dir_all(&cp_dir).unwrap();
            std::fs::write(cp_dir.join("dummy.index"), b"tmp").unwrap();

            let _ = std::fs::remove_file(&count_log);
            let t0 = Instant::now();
            supervisor
                .cleanup_task_checkpoints(&state, &task_id, Some(&repo_str))
                .await;
            batched_durations.push(t0.elapsed());
            if iter == 0 {
                batched_spawns = count_lines(&count_log).len();
            }

            // Confirm checkpoint dir removed, DB rows deleted, and all 50 refs deleted
            assert!(!cp_dir.exists(), "checkpoint dir should be removed");
            assert!(
                store
                    .list_checkpoints(&task_id, 100)
                    .await
                    .unwrap_or_default()
                    .is_empty(),
                "SQLite checkpoints should be deleted"
            );
            if iter == 0 {
                for r in &ref_names {
                    let (c, _, _) =
                        gitops::run_git(&repo, &["rev-parse", "--verify", r], 10_000).await;
                    assert_ne!(c, 0, "expected ref {r} to be deleted");
                }
            }
        }

        (
            empty_spawns,
            non_git_spawns,
            serial_spawns,
            batched_spawns,
            serial_durations,
            batched_durations,
        )
    };

    assert_eq!(empty_spawns, 0, "empty ref list must spawn 0 git processes");
    assert_eq!(
        non_git_spawns, 0,
        "non-Git dir must spawn 0 git processes with in-process is_git_repo"
    );
    assert_eq!(
        serial_spawns, 50,
        "serial baseline for 50 checkpoints should spawn 50 git processes"
    );
    assert_eq!(
        batched_spawns, 1,
        "batched cleanup_task_checkpoints for 50 checkpoints must spawn exactly 1 git process"
    );

    let mut serial_sorted = serial_durations;
    let mut batched_sorted = batched_durations;
    serial_sorted.sort();
    batched_sorted.sort();
    let serial_median = serial_sorted[serial_sorted.len() / 2];
    let batched_median = batched_sorted[batched_sorted.len() / 2];
    let reduction_pct = if serial_median.as_nanos() > 0 {
        (1.0 - (batched_median.as_secs_f64() / serial_median.as_secs_f64())) * 100.0
    } else {
        0.0
    };
    eprintln!(
        "[checkpoint-cleanup-bench] 50 checkpoints: serial_spawns={serial_spawns} batched_spawns={batched_spawns} serial_median={serial_median:?} batched_median={batched_median:?} reduction={reduction_pct:.1}%"
    );
    assert!(
        reduction_pct >= 80.0,
        "expected >= 80% median latency reduction (serial={serial_median:?}, batched={batched_median:?}, reduction={reduction_pct:.1}%)"
    );
}

#[tokio::test]
async fn workflow_launch_64_nodes_10_criteria_commits_in_one_writer_job_and_publishes_atomically() {
    use std::sync::Arc;
    use workstation_server::{
        AppState, ServerConfig,
        auth::AuthManager,
        db::Db,
        gitlab::GitlabClient,
        hub::Hub,
        server::{ConnAuth, invoke_method},
        store::Store,
        supervisor::Supervisor,
        types::now_ms,
        workspace::WorkspaceRootsCache,
    };

    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let ws = tmp.path().join("workspace");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::write(
        ws.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();

    let hub = Arc::new(Hub::new());
    let db = Db::open(&home.join("launch_batch.db")).await.unwrap();
    let store = Store::new(db, hub.clone());
    let supervisor = Arc::new(Supervisor::new(home.clone(), None));
    let gitlab = GitlabClient::from_env().with_runtime(store.clone(), home.clone());
    let auth = AuthManager::load_or_init(store.clone(), &home);
    let cfg = ServerConfig {
        home: home.clone(),
        socket_path: home.join("workstation.sock"),
        ..Default::default()
    };
    let workspace_roots_cache = WorkspaceRootsCache::new(&cfg);
    let (shutdown_tx, _) = tokio::sync::watch::channel(false);
    let workspace_roots_cache = Arc::new(workspace_roots_cache);
    let state = Arc::new(AppState {
        app_runtime: Arc::new(workstation_server::app_runtime::AppRuntime::new(
            &cfg,
            &gitlab,
            workspace_roots_cache.clone(),
            store.clone(),
        )),
        config: cfg,
        store: store.clone(),
        hub: hub.clone(),
        supervisor,
        gitlab,
        auth,
        workspace_roots_cache,
        started_at: now_ms(),
        shutdown_tx,
    });

    // Seed a workflow template via RPC so we can verify use_count increments once on launch and not on idempotency retry.
    let local_auth = ConnAuth {
        scopes: vec!["*".into()],
        full: true,
        principal: "local".into(),
        peer: "uds".into(),
    };
    let created_tpl = invoke_method(
        &state,
        "workflow.createTemplate",
        json!({
            "name": "Test Tpl",
            "category": "custom",
            "publish": true,
            "spec": {
                "name": "seed",
                "nodes": [
                    { "id": "n0", "title": "Seed", "kind": "agent", "goal": "seed" }
                ]
            },
        }),
        &local_auth,
    )
    .await
    .unwrap();
    let tpl_id = created_tpl["template"]["id"]
        .as_str()
        .expect("template id")
        .to_string();

    let mut nodes = Vec::with_capacity(64);
    for i in 0..64 {
        let deps = if i == 0 {
            vec![]
        } else {
            vec![format!("n{}", i - 1)]
        };
        nodes.push(json!({
            "id": format!("n{i}"),
            "title": format!("Step {i}"),
            "kind": "agent",
            "goal": format!("Execute step {i}"),
            "deps": deps,
        }));
    }
    let criteria: Vec<_> = (0..12)
        .map(|i| json!({ "description": format!("Acceptance criterion {i}") }))
        .collect();

    let launch_params = json!({
        "goal": "Run 64-node batched workflow",
        "mode": "workflow",
        "cwd": ws.to_string_lossy().to_string(),
        "autoStart": false,
        "idempotencyKey": "idem-64-nodes-1",
        "templateId": tpl_id,
        "templateVersion": 1,
        "workflowSpec": {
            "name": "sixty-four",
            "maxParallel": 4,
            "nodes": nodes,
        },
        "acceptanceContract": {
            "criteria": criteria,
        },
    });

    let mut sub = hub.event_tx.subscribe();
    store.db.reset_run_count();
    let resp = invoke_method(
        &state,
        "workstation.launch",
        launch_params.clone(),
        &local_auth,
    )
    .await
    .unwrap();
    let writer_jobs = store.db.run_count();
    assert_eq!(
        writer_jobs, 1,
        "64-node, 10-criterion workflow launch must commit in exactly 1 SQLite writer job, got {writer_jobs}"
    );
    assert_eq!(resp["reused"], json!(false));
    assert_eq!(resp["graphVersion"], json!(1));
    assert!(resp["preflight"].is_object());
    let task_id = resp["taskId"].as_str().unwrap().to_string();

    // Subscriber receiving `task_created` must immediately observe complete workflow rows.
    let ev = tokio::time::timeout(Duration::from_secs(1), sub.recv())
        .await
        .expect("expected task_created event")
        .expect("hub broadcast ok");
    assert_eq!(ev.kind, "task_created");
    assert_eq!(ev.task_id.as_deref(), Some(task_id.as_str()));
    assert!(store.get_workflow_spec(&task_id).await.is_some());
    assert_eq!(store.list_workflow_nodes(&task_id).await.len(), 64);
    assert_eq!(store.list_work_units(&task_id).await.unwrap().len(), 10);
    assert_eq!(
        store
            .meta_get(&format!("task_origin:{task_id}"))
            .await
            .as_deref(),
        Some("local")
    );
    let history = store
        .list_workflow_graph_history(&task_id, 10)
        .await
        .unwrap();
    assert_eq!(history.versions.len(), 1);
    let tpl_after = invoke_method(
        &state,
        "workflow.getTemplate",
        json!({ "id": tpl_id }),
        &local_auth,
    )
    .await
    .unwrap();
    let use_count = tpl_after["template"]["useCount"].as_i64().unwrap();
    assert_eq!(use_count, 1);

    // Retrying with the same idempotencyKey returns reused=true and does NOT bump template use_count.
    store.db.reset_run_count();
    let retry_resp = invoke_method(&state, "workstation.launch", launch_params, &local_auth)
        .await
        .unwrap();
    assert_eq!(retry_resp["reused"], json!(true));
    assert_eq!(retry_resp["taskId"].as_str(), Some(task_id.as_str()));
    assert_eq!(store.db.run_count(), 1);
    let tpl_after_retry = invoke_method(
        &state,
        "workflow.getTemplate",
        json!({ "id": tpl_id }),
        &local_auth,
    )
    .await
    .unwrap();
    let use_count_after = tpl_after_retry["template"]["useCount"].as_i64().unwrap();
    assert_eq!(use_count_after, 1);
}

#[tokio::test]
async fn workflow_launch_64_nodes_10_criteria_latency_benchmark_20_iters() {
    let _serial = perf_test_lock().lock().await;
    use std::sync::Arc;
    use workstation_server::{
        AppState, ServerConfig,
        auth::AuthManager,
        db::Db,
        gitlab::GitlabClient,
        hub::Hub,
        server::{ConnAuth, invoke_method},
        store::Store,
        supervisor::Supervisor,
        types::now_ms,
        workspace::WorkspaceRootsCache,
    };

    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let ws = tmp.path().join("workspace");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&ws).unwrap();

    let hub = Arc::new(Hub::new());
    let db = Db::open(&home.join("launch_bench.db")).await.unwrap();
    let store = Store::new(db, hub.clone());
    let supervisor = Arc::new(Supervisor::new(home.clone(), None));
    let gitlab = GitlabClient::from_env().with_runtime(store.clone(), home.clone());
    let auth = AuthManager::load_or_init(store.clone(), &home);
    let cfg = ServerConfig {
        home: home.clone(),
        socket_path: home.join("workstation.sock"),
        ..Default::default()
    };
    let workspace_roots_cache = WorkspaceRootsCache::new(&cfg);
    let (shutdown_tx, _) = tokio::sync::watch::channel(false);
    let workspace_roots_cache = Arc::new(workspace_roots_cache);
    let state = Arc::new(AppState {
        app_runtime: Arc::new(workstation_server::app_runtime::AppRuntime::new(
            &cfg,
            &gitlab,
            workspace_roots_cache.clone(),
            store.clone(),
        )),
        config: cfg,
        store: store.clone(),
        hub,
        supervisor,
        gitlab,
        auth,
        workspace_roots_cache,
        started_at: now_ms(),
        shutdown_tx,
    });

    let nodes: Vec<_> = (0..64)
        .map(|i| {
            let deps = if i == 0 {
                vec![]
            } else {
                vec![format!("n{}", i - 1)]
            };
            json!({
                "id": format!("n{i}"),
                "title": format!("Step {i}"),
                "kind": "agent",
                "goal": format!("Execute step {i}"),
                "deps": deps,
            })
        })
        .collect();
    let criteria: Vec<_> = (0..10)
        .map(|i| json!({ "description": format!("Criterion {i}") }))
        .collect();
    let local_auth = ConnAuth {
        scopes: vec!["*".into()],
        full: true,
        principal: "local".into(),
        peer: "uds".into(),
    };

    let mut samples = Vec::with_capacity(20);
    for i in 0..20 {
        let params = json!({
            "goal": format!("Bench workflow launch {i}"),
            "mode": "workflow",
            "cwd": ws.to_string_lossy().to_string(),
            "autoStart": false,
            "workflowSpec": { "name": format!("bench-{i}"), "maxParallel": 4, "nodes": nodes },
            "acceptanceContract": { "criteria": criteria },
        });
        store.db.reset_run_count();
        let t0 = Instant::now();
        let resp = invoke_method(&state, "workstation.launch", params, &local_auth)
            .await
            .unwrap();
        let dt = t0.elapsed();
        assert_eq!(resp["reused"], json!(false));
        assert_eq!(store.db.run_count(), 1);
        samples.push(dt);
    }

    samples.sort();
    let p50 = samples[samples.len() / 2];
    let p95 = samples[(samples.len() * 95) / 100];
    eprintln!(
        "[workflow-launch-bench] 64 nodes + 10 criteria (20 iters, 1 writer job/launch): p50={p50:?} p95={p95:?}"
    );
    assert!(
        p50 < Duration::from_millis(100),
        "expected p50 batched 64-node launch < 100ms, got p50={p50:?} p95={p95:?}"
    );
    // Index 19 of 20 samples is the single worst outlier; allow headroom for
    // shared CI runner scheduling and `cargo llvm-cov` instrumentation jitter.
    assert!(
        p95 < Duration::from_millis(1_000),
        "expected p95 batched 64-node launch < 1000ms, got p50={p50:?} p95={p95:?}"
    );
}
