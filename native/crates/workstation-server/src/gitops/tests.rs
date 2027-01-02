use super::*;
use crate::verify::tree_hash_of;

async fn init_git_repo(dir: &Path) {
    let (c, _, e) = run_git(dir, &["init", "-q"], 10_000).await;
    assert_eq!(c, 0, "git init failed: {e}");
    let (c, _, _) = run_git(
        dir,
        &["config", "user.email", "test@workstation.local"],
        10_000,
    )
    .await;
    assert_eq!(c, 0);
    let (c, _, _) = run_git(dir, &["config", "user.name", "Test User"], 10_000).await;
    assert_eq!(c, 0);
}

#[tokio::test]
async fn snapshot_and_restore_preserves_git_state_and_matches_tree_hash() {
    let work = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let repo = work.path();
    init_git_repo(repo).await;

    std::fs::write(repo.join(".gitignore"), "ignored_build/\n").unwrap();
    std::fs::write(repo.join("tracked.txt"), "v1\n").unwrap();
    std::fs::write(repo.join("to_delete.txt"), "keep me\n").unwrap();
    let (c, _, e) = run_git(
        repo,
        &["add", ".gitignore", "tracked.txt", "to_delete.txt"],
        10_000,
    )
    .await;
    assert_eq!(c, 0, "{e}");
    let (c, _, e) = run_git(repo, &["commit", "-q", "-m", "initial"], 10_000).await;
    assert_eq!(c, 0, "{e}");

    // Add an untracked file and ignored/build dirs before snapshot
    std::fs::write(repo.join("untracked_pre.txt"), "pre-turn untracked\n").unwrap();
    std::fs::create_dir_all(repo.join("ignored_build")).unwrap();
    std::fs::write(repo.join("ignored_build/cache.bin"), "build-cache").unwrap();
    std::fs::create_dir_all(repo.join("target")).unwrap();
    std::fs::write(repo.join("target/artifact.o"), "rust-artifact").unwrap();

    let (head_before, _, _) = run_git(repo, &["rev-parse", "HEAD"], 10_000).await;
    assert_eq!(head_before, 0);
    let (_, head_sha_before, _) = run_git(repo, &["rev-parse", "HEAD"], 10_000).await;
    let (_, status_before, _) = run_git(repo, &["status", "--porcelain=v1"], 10_000).await;
    let (_, branches_before, _) = run_git(repo, &["branch", "--list"], 10_000).await;
    let (_, stash_before, _) = run_git(repo, &["stash", "list"], 10_000).await;
    let (hash_before, _) = tree_hash_of(repo).await;

    // Capture shadow-tree snapshot
    let snap = create_checkpoint_snapshot(repo, home.path(), "task_1", "run_1")
        .await
        .expect("snapshot should succeed")
        .expect("git repo should produce snapshot");
    let (tree_oid, ref_name) = snap;
    assert_eq!(ref_name, "refs/workbench/checkpoints/task_1/run_1");

    // Verify snapshot did not alter treeHash, git status, HEAD, branches, or stash
    let (hash_after_snap, _) = tree_hash_of(repo).await;
    assert_eq!(hash_before, hash_after_snap);
    let (_, status_after_snap, _) = run_git(repo, &["status", "--porcelain=v1"], 10_000).await;
    assert_eq!(status_before, status_after_snap);
    let (_, head_sha_after_snap, _) = run_git(repo, &["rev-parse", "HEAD"], 10_000).await;
    assert_eq!(head_sha_before, head_sha_after_snap);
    let (_, branches_after_snap, _) = run_git(repo, &["branch", "--list"], 10_000).await;
    assert_eq!(branches_before, branches_after_snap);
    let (_, stash_after_snap, _) = run_git(repo, &["stash", "list"], 10_000).await;
    assert_eq!(stash_before, stash_after_snap);

    // Verify ref is pinned
    let (c, ref_oid, _) = run_git(repo, &["rev-parse", &ref_name], 10_000).await;
    assert_eq!(c, 0);
    assert_eq!(ref_oid.trim(), tree_oid);

    // Simulate agent turn making unwanted edits: modify, delete, create nested untracked file, update build cache
    std::fs::write(repo.join("tracked.txt"), "BROKEN v2\n").unwrap();
    std::fs::remove_file(repo.join("to_delete.txt")).unwrap();
    std::fs::write(repo.join("untracked_pre.txt"), "corrupted\n").unwrap();
    std::fs::create_dir_all(repo.join("src/extra")).unwrap();
    std::fs::write(repo.join("src/extra/new_file.rs"), "fn bad() {}\n").unwrap();
    std::fs::write(repo.join("ignored_build/cache.bin"), "build-cache-v2").unwrap();
    std::fs::write(repo.join("target/artifact.o"), "rust-artifact-v2").unwrap();

    let (hash_dirty, _) = tree_hash_of(repo).await;
    assert_ne!(hash_dirty, hash_before);

    // Restore to checkpoint
    let removed = restore_checkpoint_snapshot(repo, home.path(), "task_1", &tree_oid)
        .await
        .expect("restore should succeed");
    assert!(
        removed.iter().any(|p| p == "src/extra/new_file.rs"),
        "removed={removed:?}"
    );

    // Verify files & treeHash match snapshot exactly
    assert_eq!(
        std::fs::read_to_string(repo.join("tracked.txt")).unwrap(),
        "v1\n"
    );
    assert_eq!(
        std::fs::read_to_string(repo.join("to_delete.txt")).unwrap(),
        "keep me\n"
    );
    assert_eq!(
        std::fs::read_to_string(repo.join("untracked_pre.txt")).unwrap(),
        "pre-turn untracked\n"
    );
    assert!(!repo.join("src/extra/new_file.rs").exists());
    assert!(!repo.join("src/extra").exists());

    // Ignored & build directories must be preserved untouched
    assert_eq!(
        std::fs::read_to_string(repo.join("ignored_build/cache.bin")).unwrap(),
        "build-cache-v2"
    );
    assert_eq!(
        std::fs::read_to_string(repo.join("target/artifact.o")).unwrap(),
        "rust-artifact-v2"
    );

    let (hash_restored, _) = tree_hash_of(repo).await;
    assert_eq!(hash_restored, hash_before);

    // Real git index, HEAD, branches, and stash must still be untouched
    let (_, head_sha_after, _) = run_git(repo, &["rev-parse", "HEAD"], 10_000).await;
    assert_eq!(head_sha_before, head_sha_after);
    let (_, status_after, _) = run_git(repo, &["status", "--porcelain=v1"], 10_000).await;
    assert_eq!(status_before, status_after);

    // Delete ref & cleanup dir
    delete_checkpoint_ref(repo, &ref_name).await;
    let (c, _, _) = run_git(repo, &["rev-parse", "--verify", &ref_name], 10_000).await;
    assert_ne!(c, 0);
    cleanup_checkpoint_dir(home.path(), "task_1");
    assert!(!home.path().join("checkpoints/task_1").exists());
}

#[tokio::test]
async fn non_git_workspace_returns_none_on_snapshot_and_rejects_restore() {
    let dir = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("hello.txt"), "world\n").unwrap();

    let snap = create_checkpoint_snapshot(dir.path(), home.path(), "task_ng", "run_1")
        .await
        .expect("non-git snapshot should return Ok(None)");
    assert!(snap.is_none());

    let err = restore_checkpoint_snapshot(dir.path(), home.path(), "task_ng", "deadbeef")
        .await
        .expect_err("non-git restore must fail");
    assert_eq!(err.code, "INVALID_INPUT");
    assert_eq!(err.reason_code.as_deref(), Some("not_git_repo"));
}

#[test]
fn parse_remote_provider_handles_github_gitlab_and_sanitizes_credentials() {
    let (p, slug, clean) = parse_remote_provider("https://github.com/ToBeDefined/Workstation.git");
    assert_eq!(p, "github");
    assert_eq!(slug.as_deref(), Some("ToBeDefined/Workstation"));
    assert_eq!(clean, "https://github.com/ToBeDefined/Workstation.git");

    let (p, slug, clean) =
        parse_remote_provider("https://user:secret_tok@github.com/acme/demo.git");
    assert_eq!(p, "github");
    assert_eq!(slug.as_deref(), Some("acme/demo"));
    assert!(!clean.contains("secret_tok"));

    let (p, slug, _) = parse_remote_provider("git@github.com:org/repo.git");
    assert_eq!(p, "github");
    assert_eq!(slug.as_deref(), Some("org/repo"));

    let (p, slug, _) = parse_remote_provider("git@gitlab.company.internal:team/sub/app.git");
    assert_eq!(p, "gitlab");
    assert_eq!(slug.as_deref(), Some("team/sub/app"));

    let (p, slug, _) = parse_remote_provider("https://gitlab.com/group/project");
    assert_eq!(p, "gitlab");
    assert_eq!(slug.as_deref(), Some("group/project"));

    let (p, slug, _) = parse_remote_provider("/tmp/local-bare.git");
    assert_eq!(p, "unknown");
    assert_eq!(slug, None);
}

#[test]
fn validate_branch_name_syntax_blocks_flag_injection_and_invalid_refs() {
    for ok in [
        "feat/local-git-pr",
        "workstation/task_123",
        "fix-issue-42",
        "release/v1.2.3",
    ] {
        assert!(
            validate_branch_name_syntax(ok).is_ok(),
            "expected valid branch name: {ok}"
        );
    }
    for bad in [
        "",
        "   ",
        "--force",
        "-f",
        "--exec=sh",
        "HEAD",
        "@",
        "feat..bad",
        "feat@{0}",
        "feat//bad",
        "/leading",
        "trailing/",
        ".hidden",
        "branch.lock",
        "has space",
        "bad~1",
        "bad^2",
        "bad:ref",
    ] {
        assert!(
            validate_branch_name_syntax(bad).is_err(),
            "expected invalid branch name to be rejected: {bad:?}"
        );
    }
}

#[test]
fn parse_pr_url_and_number_extracts_github_pull_url() {
    let (url, num) = parse_pr_url_and_number(
        "Creating draft pull request...\nhttps://github.com/org/repo/pull/412\n",
    );
    assert_eq!(url, "https://github.com/org/repo/pull/412");
    assert_eq!(num, Some(412));
}

async fn seed_commit_for_checkpoint_tests(repo: &Path) -> String {
    init_git_repo(repo).await;
    std::fs::write(repo.join("file.txt"), "hello\n").unwrap();
    let (c, _, e) = run_git(repo, &["add", "file.txt"], 10_000).await;
    assert_eq!(c, 0, "{e}");
    let (c, _, e) = run_git(repo, &["commit", "-q", "-m", "init"], 10_000).await;
    assert_eq!(c, 0, "{e}");
    let (c, tree_oid, e) = run_git(repo, &["rev-parse", "HEAD^{tree}"], 10_000).await;
    assert_eq!(c, 0, "{e}");
    tree_oid.trim().to_string()
}

async fn create_refs_batch(repo: &Path, ref_names: &[String], oid: &str) {
    use tokio::io::AsyncWriteExt;

    let mut cmd = Command::new("git");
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
        "create_refs_batch failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn parse_porcelain_v2_status_handles_clean_attached_with_ab() {
    let out = concat!(
        "# branch.oid 0123456789abcdef0123456789abcdef01234567\0",
        "# branch.head feat/fast-branch-info\0",
        "# branch.upstream origin/feat/fast-branch-info\0",
        "# branch.ab +3 -2\0",
    );
    let parsed = parse_porcelain_v2_status(out);
    assert_eq!(
        parsed.oid.as_deref(),
        Some("0123456789abcdef0123456789abcdef01234567")
    );
    assert_eq!(parsed.branch.as_deref(), Some("feat/fast-branch-info"));
    assert!(!parsed.detached);
    assert_eq!(parsed.ahead_behind, Some((3, 2)));
    assert_eq!(parsed.dirty_count, 0);
    assert_eq!(parsed.staged_count, 0);
    assert_eq!(parsed.unstaged_count, 0);
}

#[test]
fn parse_porcelain_v2_status_handles_detached_and_unborn_branches() {
    let detached_out = concat!(
        "# branch.oid deadbeef0123456789abcdef0123456789abcdef\0",
        "# branch.head (detached)\0",
    );
    let parsed = parse_porcelain_v2_status(detached_out);
    assert_eq!(parsed.branch, None);
    assert!(parsed.detached);
    assert_eq!(
        parsed.oid.as_deref(),
        Some("deadbeef0123456789abcdef0123456789abcdef")
    );
    assert_eq!(parsed.ahead_behind, None);

    let unborn_out = concat!("# branch.oid (initial)\0", "# branch.head main\0",);
    let unborn = parse_porcelain_v2_status(unborn_out);
    assert_eq!(unborn.branch.as_deref(), Some("main"));
    assert!(!unborn.detached);
    assert_eq!(unborn.oid.as_deref(), Some("(initial)"));

    let initial_detached = concat!("# branch.oid (initial)\0", "# branch.head (detached)\0",);
    let init_det = parse_porcelain_v2_status(initial_detached);
    assert_eq!(init_det.branch, None);
    assert!(!init_det.detached);
}

#[test]
fn parse_porcelain_v2_status_counts_staged_unstaged_untracked_renames_and_conflicts() {
    let out = concat!(
        "# branch.oid 0123456789abcdef0123456789abcdef01234567\0",
        "# branch.head main\0",
        // Staged only (M.)
        "1 M. N... 100644 100644 100644 aaaaaaa bbbbbbb staged.rs\0",
        // Unstaged only (.M)
        "1 .M N... 100644 100644 100644 aaaaaaa bbbbbbb unstaged.rs\0",
        // Both staged and unstaged (MM)
        "1 MM N... 100644 100644 100644 aaaaaaa bbbbbbb both.rs\0",
        // Rename (2 R.) with trailing NUL-separated origPath that must be skipped (even if named like an entry)
        "2 R. N... 100644 100644 100644 aaaaaaa bbbbbbb R100 new_name.rs\0? fake_orig_path.rs\0",
        // Unmerged conflict (u UU) -> staged + unstaged
        "u UU N... 100644 100644 100644 100644 aaaaaaa bbbbbbb ccccccc conflict.rs\0",
        // Untracked file (including 1-char filename)
        "? a\0",
        // Ignored file must not be counted
        "! ignored.log\0",
    );
    let parsed = parse_porcelain_v2_status(out);
    assert_eq!(parsed.dirty_count, 6);
    // Staged: staged.rs (M.), both.rs (MM), new_name.rs (R.), conflict.rs (UU) = 4
    assert_eq!(parsed.staged_count, 4);
    // Unstaged: unstaged.rs (.M), both.rs (MM), conflict.rs (UU), a (?) = 4
    assert_eq!(parsed.unstaged_count, 4);
}

#[test]
fn resolve_default_target_branch_follows_exact_priority_order() {
    // 1. refs/remotes/<remote>/HEAD wins over everything
    let all_refs = concat!(
        "refs/heads/main\t\n",
        "refs/heads/master\t\n",
        "refs/remotes/origin/HEAD\torigin/develop\n",
        "refs/remotes/origin/main\t\n",
        "refs/remotes/origin/master\t\n",
    );
    assert_eq!(resolve_default_target_branch(all_refs, "origin"), "develop");

    // Slash in remote HEAD branch name
    let slash_head = "refs/remotes/upstream/HEAD\tupstream/release/v2\n";
    assert_eq!(
        resolve_default_target_branch(slash_head, "upstream"),
        "release/v2"
    );

    // 2. Local refs/heads/main beats master
    let local_main_and_master = "refs/heads/master\t\nrefs/heads/main\t\n";
    assert_eq!(
        resolve_default_target_branch(local_main_and_master, "origin"),
        "main"
    );

    // 3. Remote refs/remotes/<remote>/main beats local master
    let remote_main_and_local_master = "refs/heads/master\t\nrefs/remotes/origin/main\t\n";
    assert_eq!(
        resolve_default_target_branch(remote_main_and_local_master, "origin"),
        "main"
    );

    // 4. Local refs/heads/master beats remote master
    let local_master = "refs/heads/master\t\n";
    assert_eq!(
        resolve_default_target_branch(local_master, "origin"),
        "master"
    );

    // 5. Remote refs/remotes/<remote>/master
    let remote_master = "refs/remotes/origin/master\t\n";
    assert_eq!(
        resolve_default_target_branch(remote_master, "origin"),
        "master"
    );

    // 6. Fallback to "main" when no refs match
    assert_eq!(resolve_default_target_branch("", "origin"), "main");
    assert_eq!(
        resolve_default_target_branch("refs/remotes/other/master\t\n", "origin"),
        "main"
    );
}

#[test]
fn parse_remote_v_prefers_origin_then_first_remote_and_handles_empty() {
    let with_origin_second = concat!(
        "alpha\thttps://github.com/org/alpha.git (fetch)\n",
        "alpha\thttps://github.com/org/alpha.git (push)\n",
        "origin\thttps://github.com/org/origin.git (fetch)\n",
        "origin\thttps://github.com/org/origin.git (push)\n",
    );
    assert_eq!(
        parse_remote_v(with_origin_second),
        (
            Some("origin".to_string()),
            Some("https://github.com/org/origin.git".to_string())
        )
    );

    let without_origin = concat!(
        "upstream\t/tmp/my repo/bare.git (fetch)\n",
        "upstream\t/tmp/my repo/bare.git (push)\n",
        "zeta\thttps://gitlab.com/org/zeta.git (fetch)\n",
    );
    assert_eq!(
        parse_remote_v(without_origin),
        (
            Some("upstream".to_string()),
            Some("/tmp/my repo/bare.git".to_string())
        )
    );

    assert_eq!(parse_remote_v(""), (None, None));
}

#[tokio::test]
async fn repo_branch_info_subprocess_budget_regression_and_non_git_dir() {
    let tmp = tempfile::tempdir().unwrap();

    // 1. Non-git directory returns is_git_repo=false with exact defaults
    let non_git = tmp.path().join("plain_dir");
    std::fs::create_dir_all(&non_git).unwrap();
    let non_git_info = repo_branch_info(&non_git, Some("task-1")).await.unwrap();
    assert!(!non_git_info.is_git_repo);
    assert_eq!(non_git_info.branch, None);
    assert!(!non_git_info.detached);
    assert_eq!(non_git_info.default_target_branch, "main");
    assert_eq!(non_git_info.provider, "unknown");
    assert_eq!(non_git_info.suggested_branch, None);

    // 2. Setup bare remote + attached repo with upstream
    let bare = tmp.path().join("remote.git");
    std::fs::create_dir_all(&bare).unwrap();
    let (c, _, e) = run_git(&bare, &["init", "--bare", "-b", "main"], 10_000).await;
    assert_eq!(c, 0, "bare init failed: {e}");

    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    init_git_repo(&repo).await;
    let (c, _, _) = run_git(&repo, &["branch", "-M", "main"], 10_000).await;
    assert_eq!(c, 0);
    std::fs::write(repo.join("a.txt"), "v1\n").unwrap();
    let (c, _, _) = run_git(&repo, &["add", "a.txt"], 10_000).await;
    assert_eq!(c, 0);
    let (c, _, _) = run_git(&repo, &["commit", "-q", "-m", "init"], 10_000).await;
    assert_eq!(c, 0);
    let (c, _, _) = run_git(
        &repo,
        &["remote", "add", "origin", bare.to_str().unwrap()],
        10_000,
    )
    .await;
    assert_eq!(c, 0);
    let (c, _, _) = run_git(&repo, &["push", "-u", "origin", "main"], 10_000).await;
    assert_eq!(c, 0);

    // Add one local commit so ahead == 1
    std::fs::write(repo.join("a.txt"), "v2\n").unwrap();
    let (c, _, _) = run_git(&repo, &["commit", "-q", "-am", "second"], 10_000).await;
    assert_eq!(c, 0);

    // Attached branch with upstream MUST spawn at most 3 git subprocesses
    let (attached_info, attached_spawns) = TEST_GIT_SPAWN_COUNT
        .scope(std::sync::atomic::AtomicUsize::new(0), async {
            let info = repo_branch_info(&repo, None).await.unwrap();
            let n = TEST_GIT_SPAWN_COUNT.with(|cnt| cnt.load(std::sync::atomic::Ordering::Relaxed));
            (info, n)
        })
        .await;
    assert!(
        attached_spawns <= 3,
        "attached branch with upstream spawned {attached_spawns} git subprocesses (budget: <= 3)"
    );
    assert!(attached_info.is_git_repo);
    assert_eq!(attached_info.branch.as_deref(), Some("main"));
    assert!(!attached_info.detached);
    assert_eq!(attached_info.ahead, 1);
    assert_eq!(attached_info.behind, 0);
    assert_eq!(attached_info.default_target_branch, "main");
    assert_eq!(attached_info.remote_name.as_deref(), Some("origin"));

    // 3. Detached worktree MUST spawn at most 4 git subprocesses
    let wt = tmp.path().join("wt_detached");
    let (c, _, e) = run_git(
        &repo,
        &["worktree", "add", "--detach", wt.to_str().unwrap(), "HEAD"],
        10_000,
    )
    .await;
    assert_eq!(c, 0, "worktree add failed: {e}");
    let (_, expected_sha, _) = run_git(&wt, &["rev-parse", "--short=7", "HEAD"], 10_000).await;

    let (detached_info, detached_spawns) = TEST_GIT_SPAWN_COUNT
        .scope(std::sync::atomic::AtomicUsize::new(0), async {
            let info = repo_branch_info(&wt, None).await.unwrap();
            let n = TEST_GIT_SPAWN_COUNT.with(|cnt| cnt.load(std::sync::atomic::Ordering::Relaxed));
            (info, n)
        })
        .await;
    assert!(
        detached_spawns <= 4,
        "detached worktree spawned {detached_spawns} git subprocesses (budget: <= 4)"
    );
    assert!(detached_info.is_git_repo);
    assert_eq!(detached_info.branch, None);
    assert!(detached_info.detached);
    assert_eq!(detached_info.ahead, 1);
    assert_eq!(detached_info.behind, 0);
    assert_eq!(
        detached_info.suggested_branch.as_deref(),
        Some(format!("workstation/{}", expected_sha.trim()).as_str())
    );

    // Detached worktree with valid task_hint uses sanitized task_hint
    let hinted = repo_branch_info(&wt, Some("task_42")).await.unwrap();
    assert_eq!(
        hinted.suggested_branch.as_deref(),
        Some("workstation/task_42")
    );
}

#[tokio::test]
async fn is_git_repo_detects_standard_nested_worktree_submodule_and_edge_cases() {
    let root_tmp = tempfile::tempdir().unwrap();
    let repo = root_tmp.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    init_git_repo(&repo).await;
    std::fs::write(repo.join("README.md"), "hello\n").unwrap();
    let (c, _, e) = run_git(&repo, &["add", "README.md"], 10_000).await;
    assert_eq!(c, 0, "{e}");
    let (c, _, e) = run_git(&repo, &["commit", "-q", "-m", "init"], 10_000).await;
    assert_eq!(c, 0, "{e}");

    // 1. Standard repository root
    assert!(is_git_repo(&repo).await);

    // 2. Nested subdirectory
    let nested = repo.join("a/b/c");
    std::fs::create_dir_all(&nested).unwrap();
    assert!(is_git_repo(&nested).await);

    // 3. Linked worktree created by create_worktree
    let wt_dir = root_tmp.path().join("linked-wt");
    create_worktree(&repo, &wt_dir)
        .await
        .expect("create_worktree should succeed");
    assert!(is_git_repo(&wt_dir).await);
    let wt_nested = wt_dir.join("sub/dir");
    std::fs::create_dir_all(&wt_nested).unwrap();
    assert!(is_git_repo(&wt_nested).await);

    // 4. Submodule-style relative gitdir: file
    let sub_dir = root_tmp.path().join("submodule-worktree");
    let sub_git_dir = root_tmp.path().join("modules/sub");
    std::fs::create_dir_all(&sub_dir).unwrap();
    std::fs::create_dir_all(&sub_git_dir).unwrap();
    std::fs::write(sub_git_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(sub_dir.join(".git"), "gitdir: ../modules/sub\n").unwrap();
    assert!(is_git_repo(&sub_dir).await);
    let sub_nested = sub_dir.join("pkg/src");
    std::fs::create_dir_all(&sub_nested).unwrap();
    assert!(is_git_repo(&sub_nested).await);

    // 5. Paths inside a .git metadata directory must return false
    assert!(!is_git_repo(&repo.join(".git")).await);
    assert!(!is_git_repo(&repo.join(".git/objects")).await);

    // 6. Symlinked workspace paths
    #[cfg(unix)]
    {
        let link_to_repo = root_tmp.path().join("repo-symlink");
        std::os::unix::fs::symlink(&nested, &link_to_repo).unwrap();
        assert!(is_git_repo(&link_to_repo).await);

        let link_to_git_meta = root_tmp.path().join("git-meta-symlink");
        std::os::unix::fs::symlink(repo.join(".git"), &link_to_git_meta).unwrap();
        assert!(!is_git_repo(&link_to_git_meta).await);
    }

    // 7. Non-git directory
    let non_git = root_tmp.path().join("plain-dir");
    std::fs::create_dir_all(&non_git).unwrap();
    assert!(!is_git_repo(&non_git).await);

    // 8. Missing path and regular file path
    assert!(!is_git_repo(&root_tmp.path().join("does-not-exist")).await);
    assert!(!is_git_repo(&repo.join("README.md")).await);

    // 9. Empty .git directory (no HEAD file)
    let empty_dot_git_dir = root_tmp.path().join("empty-dot-git");
    std::fs::create_dir_all(empty_dot_git_dir.join(".git")).unwrap();
    assert!(!is_git_repo(&empty_dot_git_dir).await);

    // 10. Dangling .git file (points to non-existent target)
    let dangling_dir = root_tmp.path().join("dangling-gitfile");
    std::fs::create_dir_all(&dangling_dir).unwrap();
    std::fs::write(dangling_dir.join(".git"), "gitdir: ../nonexistent/gitdir\n").unwrap();
    assert!(!is_git_repo(&dangling_dir).await);

    // 11. Malformed .git files (missing prefix, empty target, invalid UTF-8)
    let bad_prefix_dir = root_tmp.path().join("bad-prefix-gitfile");
    std::fs::create_dir_all(&bad_prefix_dir).unwrap();
    std::fs::write(bad_prefix_dir.join(".git"), "not-a-gitdir-pointer\n").unwrap();
    assert!(!is_git_repo(&bad_prefix_dir).await);

    let empty_target_dir = root_tmp.path().join("empty-target-gitfile");
    std::fs::create_dir_all(&empty_target_dir).unwrap();
    std::fs::write(empty_target_dir.join(".git"), "gitdir:   \n").unwrap();
    assert!(!is_git_repo(&empty_target_dir).await);

    let binary_gitfile_dir = root_tmp.path().join("binary-gitfile");
    std::fs::create_dir_all(&binary_gitfile_dir).unwrap();
    std::fs::write(binary_gitfile_dir.join(".git"), [0xff, 0xfe, 0x00, 0x80]).unwrap();
    assert!(!is_git_repo(&binary_gitfile_dir).await);
}

#[tokio::test]
async fn is_git_repo_and_build_mission_latency_improves_over_subprocess() {
    use crate::auth::AuthManager;
    use crate::db::Db;
    use crate::gitlab::GitlabClient;
    use crate::hub::Hub;
    use crate::read_model::build_mission;
    use crate::store::Store;
    use crate::supervisor::Supervisor;
    use crate::{AppState, ServerConfig};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("bench-repo");
    std::fs::create_dir_all(&repo).unwrap();
    init_git_repo(&repo).await;
    let nested = repo.join("src/nested");
    std::fs::create_dir_all(&nested).unwrap();

    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let db = Db::open(&home.join("bench.db")).await.unwrap();
    let hub = Arc::new(Hub::new());
    let store = Store::new(db, hub.clone());
    let auth = AuthManager::load_or_init(store.clone(), &home);
    let supervisor = Arc::new(Supervisor::new(home.clone(), None));
    let cfg = ServerConfig {
        home: home.clone(),
        socket_path: home.join("workstation.sock"),
        ..Default::default()
    };
    let (shutdown_tx, _) = tokio::sync::watch::channel(false);
    let workspace_roots_cache = crate::workspace::WorkspaceRootsCache::new(&cfg);
    let gitlab = GitlabClient::from_env();
    let workspace_roots_cache = Arc::new(workspace_roots_cache);
    let state = Arc::new(AppState {
        app_runtime: Arc::new(crate::app_runtime::AppRuntime::new(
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

    let req: LaunchRequest = serde_json::from_value(json!({
        "goal": "latency benchmark task",
        "cwd": nested.to_string_lossy().to_string(),
    }))
    .unwrap();
    let (task, _) = store.create_task(&req, "autonomy").await.unwrap();

    const ITERS: usize = 50;
    // Warm up blocking thread pool and SQLite read pool.
    assert!(is_git_repo(&nested).await);
    let _ = build_mission(&state, &task.id, true).await.unwrap();

    let mut subprocess_samples = Vec::with_capacity(ITERS);
    for _ in 0..ITERS {
        let t0 = Instant::now();
        let (code, _, _) = run_git(&nested, &["rev-parse", "--is-inside-work-tree"], 10_000).await;
        assert_eq!(code, 0);
        subprocess_samples.push(t0.elapsed());
    }

    let mut sync_in_process_samples = Vec::with_capacity(ITERS);
    for _ in 0..ITERS {
        let t0 = Instant::now();
        assert!(is_git_repo_in_process(&nested));
        sync_in_process_samples.push(t0.elapsed());
    }

    let mut in_process_samples = Vec::with_capacity(ITERS);
    for _ in 0..ITERS {
        let t0 = Instant::now();
        assert!(is_git_repo(&nested).await);
        in_process_samples.push(t0.elapsed());
    }

    let mut mission_samples = Vec::with_capacity(ITERS);
    for _ in 0..ITERS {
        let t0 = Instant::now();
        let mission = build_mission(&state, &task.id, true).await.unwrap();
        assert_eq!(mission["isGitRepo"], json!(true));
        mission_samples.push(t0.elapsed());
    }

    subprocess_samples.sort_unstable();
    sync_in_process_samples.sort_unstable();
    in_process_samples.sort_unstable();
    mission_samples.sort_unstable();

    let sub_med = subprocess_samples[ITERS / 2];
    let sync_med = sync_in_process_samples[ITERS / 2];
    let inproc_med = in_process_samples[ITERS / 2];
    let mission_med = mission_samples[ITERS / 2];

    eprintln!(
        "is_git_repo 50-iter median: subprocess={:.3}ms, sync_in_process={:.4}ms, async_is_git_repo={:.4}ms, build_mission={:.3}ms",
        sub_med.as_secs_f64() * 1000.0,
        sync_med.as_secs_f64() * 1000.0,
        inproc_med.as_secs_f64() * 1000.0,
        mission_med.as_secs_f64() * 1000.0,
    );

    assert!(
        sync_med < Duration::from_micros(500),
        "expected in-process git discovery median < 0.5ms, got {:?}",
        sync_med
    );
    assert!(
        inproc_med < Duration::from_millis(2) && inproc_med * 2 < sub_med,
        "expected async is_git_repo ({:?}) to be < 2ms and >2x faster than subprocess ({:?})",
        inproc_med,
        sub_med
    );
    // Note: `build_mission` executes instrumented SQLite + read-model JSON work in addition
    // to `is_git_repo`, whereas `run_git` invokes an uninstrumented external `git` binary.
    // Under `cargo-llvm-cov` or CI load, racing `mission_med` against `sub_med` is brittle,
    // so we assert `build_mission` correctness above and log `mission_med` for diagnostics.
}

#[tokio::test]
async fn repo_diff_non_git_directory_returns_empty_summary() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("plain.txt"), "hello\n").unwrap();

    let (files, patch, summary) = repo_diff(dir.path()).await.unwrap();
    assert!(files.is_empty());
    assert!(patch.is_empty());
    assert_eq!(summary["isGitRepo"], json!(false));
    assert_eq!(summary["files"], json!(0));
    assert_eq!(summary["cwd"], json!(dir.path()));
}

#[tokio::test]
async fn repo_diff_covers_modified_added_deleted_renamed_and_untracked_files() {
    let work = tempfile::tempdir().unwrap();
    let repo = work.path();
    init_git_repo(repo).await;

    std::fs::write(repo.join("mod.txt"), "a\nb\n").unwrap();
    std::fs::write(repo.join("del.txt"), "bye\n").unwrap();
    std::fs::write(repo.join("old_name.txt"), "keep\nline2\n").unwrap();
    let (c, _, e) = run_git(repo, &["add", "."], 10_000).await;
    assert_eq!(c, 0, "{e}");
    let (c, _, e) = run_git(repo, &["commit", "-q", "-m", "initial"], 10_000).await;
    assert_eq!(c, 0, "{e}");

    std::fs::write(repo.join("mod.txt"), "a\nb2\nc\n").unwrap();
    std::fs::remove_file(repo.join("del.txt")).unwrap();
    let (c, _, e) = run_git(repo, &["mv", "old_name.txt", "new_name.txt"], 10_000).await;
    assert_eq!(c, 0, "{e}");
    std::fs::write(repo.join("staged_add.txt"), "staged\n").unwrap();
    let (c, _, e) = run_git(repo, &["add", "staged_add.txt"], 10_000).await;
    assert_eq!(c, 0, "{e}");
    std::fs::write(repo.join("untracked.txt"), "fresh1\nfresh2\n").unwrap();

    let (files, patch, summary) = repo_diff(repo).await.unwrap();
    assert_eq!(summary["isGitRepo"], json!(true));
    assert_eq!(summary["files"], json!(5));
    assert_eq!(summary["truncated"], json!(false));
    assert_eq!(files.len(), 5);

    let mod_f = files.iter().find(|f| f.path == "mod.txt").unwrap();
    assert_eq!(mod_f.status, "modified");
    assert_eq!(mod_f.old_content, "a\nb\n");
    assert_eq!(mod_f.new_content, "a\nb2\nc\n");
    assert_eq!(mod_f.additions, 2);
    assert_eq!(mod_f.deletions, 1);

    let del_f = files.iter().find(|f| f.path == "del.txt").unwrap();
    assert_eq!(del_f.status, "deleted");
    assert_eq!(del_f.old_content, "bye\n");
    assert_eq!(del_f.new_content, "");
    assert_eq!(del_f.deletions, 1);

    let ren_f = files.iter().find(|f| f.path == "new_name.txt").unwrap();
    assert_eq!(ren_f.status, "renamed");
    assert_eq!(ren_f.old_path.as_deref(), Some("old_name.txt"));
    assert_eq!(ren_f.old_content, "keep\nline2\n");
    assert_eq!(ren_f.new_content, "keep\nline2\n");

    let add_f = files.iter().find(|f| f.path == "staged_add.txt").unwrap();
    assert_eq!(add_f.status, "added");
    assert!(add_f.staged);
    assert_eq!(add_f.old_content, "");
    assert_eq!(add_f.new_content, "staged\n");
    assert_eq!(add_f.additions, 1);

    let untracked_f = files.iter().find(|f| f.path == "untracked.txt").unwrap();
    assert_eq!(untracked_f.status, "added");
    assert!(!untracked_f.staged);
    assert!(untracked_f.unstaged);
    assert_eq!(untracked_f.old_content, "");
    assert_eq!(untracked_f.new_content, "fresh1\nfresh2\n");
    assert_eq!(untracked_f.additions, 2);

    assert!(patch.contains("mod.txt"));
    assert!(patch.contains("del.txt"));
    assert!(patch.contains("staged_add.txt"));
    assert!(patch.contains("--- /dev/null\n+++ b/untracked.txt\n"));
}

#[tokio::test]
async fn repo_diff_unborn_head_staged_diff() {
    let work = tempfile::tempdir().unwrap();
    let repo = work.path();
    init_git_repo(repo).await;

    std::fs::write(repo.join("first_staged.txt"), "staged line\n").unwrap();
    let (c, _, e) = run_git(repo, &["add", "first_staged.txt"], 10_000).await;
    assert_eq!(c, 0, "{e}");

    let (files, patch, summary) = repo_diff(repo).await.unwrap();
    assert_eq!(summary["isGitRepo"], json!(true));
    assert_eq!(summary["files"], json!(1));
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "first_staged.txt");
    assert_eq!(files[0].status, "added");
    assert!(files[0].staged);
    assert_eq!(files[0].old_content, "");
    assert_eq!(files[0].new_content, "staged line\n");
    assert_eq!(files[0].additions, 1);
    assert!(patch.contains("first_staged.txt"));
}

#[cfg(unix)]
#[tokio::test]
async fn repo_diff_skips_escaping_symlinks_and_sensitive_components() {
    use std::os::unix::fs::symlink;

    let work = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let repo = work.path();
    init_git_repo(repo).await;

    std::fs::write(repo.join("base.txt"), "init\n").unwrap();
    let (c, _, e) = run_git(repo, &["add", "base.txt"], 10_000).await;
    assert_eq!(c, 0, "{e}");
    let (c, _, e) = run_git(repo, &["commit", "-q", "-m", "init"], 10_000).await;
    assert_eq!(c, 0, "{e}");

    // Outside-root symlink must yield empty new_content.
    let secret_outside = outside.path().join("outside_secret.txt");
    std::fs::write(&secret_outside, "TOP SECRET OUTSIDE\n").unwrap();
    symlink(&secret_outside, repo.join("escape_link.txt")).unwrap();

    // Direct sensitive directory file must be excluded from entries.
    std::fs::create_dir_all(repo.join(".ssh")).unwrap();
    std::fs::write(repo.join(".ssh/id_rsa"), "PRIVATE KEY\n").unwrap();

    // Symlink with benign name pointing into a sensitive directory must yield empty new_content.
    symlink(repo.join(".ssh/id_rsa"), repo.join("benign_link.txt")).unwrap();

    let (files, _patch, _summary) = repo_diff(repo).await.unwrap();
    assert!(
        !files.iter().any(|f| f.path.contains(".ssh")),
        "sensitive paths must be excluded: {:?}",
        files.iter().map(|f| &f.path).collect::<Vec<_>>()
    );

    let escape_entry = files
        .iter()
        .find(|f| f.path == "escape_link.txt")
        .expect("escape_link.txt entry present");
    assert_eq!(escape_entry.new_content, "");

    let benign_link_entry = files
        .iter()
        .find(|f| f.path == "benign_link.txt")
        .expect("benign_link.txt entry present");
    assert_eq!(benign_link_entry.new_content, "");
}

#[tokio::test]
async fn repo_diff_truncates_oversized_files_on_utf8_boundary() {
    let work = tempfile::tempdir().unwrap();
    let repo = work.path();
    init_git_repo(repo).await;

    std::fs::write(repo.join("seed.txt"), "seed\n").unwrap();
    let (c, _, e) = run_git(repo, &["add", "seed.txt"], 10_000).await;
    assert_eq!(c, 0, "{e}");
    let (c, _, e) = run_git(repo, &["commit", "-q", "-m", "init"], 10_000).await;
    assert_eq!(c, 0, "{e}");

    // Build >1 MiB content with a 3-byte UTF-8 character straddling MAX_DIFF_FILE_BYTES.
    let mut oversized = "a".repeat(MAX_DIFF_FILE_BYTES - 1);
    oversized.push_str("中extra_tail_bytes\n");
    std::fs::write(repo.join("oversized.txt"), &oversized).unwrap();

    let (files, _patch, _summary) = repo_diff(repo).await.unwrap();
    let entry = files
        .iter()
        .find(|f| f.path == "oversized.txt")
        .expect("oversized.txt present");
    assert_eq!(entry.new_content.len(), MAX_DIFF_FILE_BYTES - 1);
    assert!(!entry.new_content.contains('\u{FFFD}'));
}

#[test]
fn repo_diff_regression_no_per_file_tokio_fs_and_no_runtime_starvation() {
    // Guard against reintroducing per-file tokio::fs calls in repo_diff.
    let src = include_str!("diff.rs");
    let start = src
        .find("pub async fn repo_diff(")
        .expect("repo_diff function present");
    let end = src[start..]
        .find("\npub(super) fn format_untracked_patch(")
        .expect("format_untracked_patch follows repo_diff");
    let repo_diff_body = &src[start..start + end];
    assert!(
        !repo_diff_body.contains("tokio::fs::"),
        "repo_diff must not use per-file tokio::fs calls"
    );
    assert!(
        !repo_diff_body.contains("read_capped_async"),
        "repo_diff must use synchronous read_capped_sync inside spawn_blocking"
    );

    // Verify a single-threaded Tokio runtime stays responsive during a large multi-file diff.
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let work = tempfile::tempdir().unwrap();
        let repo = work.path();
        init_git_repo(repo).await;

        for i in 0..50 {
            let content: String = (0..250)
                .map(|j| format!("file_{i:02} line_{j:03} baseline payload\n"))
                .collect();
            std::fs::write(repo.join(format!("f_{i:02}.txt")), content).unwrap();
        }
        let (c, _, e) = run_git(repo, &["add", "."], 10_000).await;
        assert_eq!(c, 0, "{e}");
        let (c, _, e) = run_git(repo, &["commit", "-q", "-m", "seed"], 10_000).await;
        assert_eq!(c, 0, "{e}");

        for i in 0..50 {
            let content: String = (0..250)
                .map(|j| format!("file_{i:02} line_{j:03} modified_{j} payload\n"))
                .collect();
            std::fs::write(repo.join(format!("f_{i:02}.txt")), content).unwrap();
        }

        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_c = stop.clone();
        let ticks = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let ticks_c = ticks.clone();
        let max_gap_ms = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let gap_c = max_gap_ms.clone();

        let ticker = tokio::spawn(async move {
            let mut last = std::time::Instant::now();
            while !stop_c.load(std::sync::atomic::Ordering::Relaxed) {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                let now = std::time::Instant::now();
                let gap = now.duration_since(last).as_millis() as u64;
                gap_c.fetch_max(gap, std::sync::atomic::Ordering::Relaxed);
                ticks_c.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                last = now;
            }
        });

        let (files, _patch, summary) = repo_diff(repo).await.unwrap();
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = ticker.await;

        assert_eq!(files.len(), 50);
        assert_eq!(summary["files"], json!(50));
        assert!(
            ticks.load(std::sync::atomic::Ordering::Relaxed) >= 1,
            "concurrent async timer task should make progress during repo_diff"
        );
        let worst_gap = max_gap_ms.load(std::sync::atomic::Ordering::Relaxed);
        assert!(
            worst_gap < 250,
            "single-threaded Tokio runtime stalled for {worst_gap}ms during repo_diff"
        );
    });
}

#[derive(Default)]
struct FakeCommandRunner {
    git_responses: std::sync::Mutex<std::collections::HashMap<Vec<String>, (i64, String, String)>>,
    gh_outcomes: std::sync::Mutex<std::collections::VecDeque<GhCommandOutcome>>,
    git_calls: std::sync::Mutex<Vec<Vec<String>>>,
    gh_calls: std::sync::Mutex<Vec<Vec<String>>>,
}

impl FakeCommandRunner {
    fn new() -> Self {
        Self::default()
    }

    fn git_repo() -> Self {
        Self::new().with_git(&["rev-parse", "--is-inside-work-tree"], 0, "true\n", "")
    }

    fn with_git(self, args: &[&str], code: i64, stdout: &str, stderr: &str) -> Self {
        self.git_responses.lock().unwrap().insert(
            args.iter().map(|s| (*s).to_string()).collect(),
            (code, stdout.to_string(), stderr.to_string()),
        );
        self
    }

    fn with_gh(self, outcome: GhCommandOutcome) -> Self {
        self.gh_outcomes.lock().unwrap().push_back(outcome);
        self
    }

    fn git_calls(&self) -> Vec<Vec<String>> {
        self.git_calls.lock().unwrap().clone()
    }

    fn gh_calls(&self) -> Vec<Vec<String>> {
        self.gh_calls.lock().unwrap().clone()
    }
}

impl CommandRunner for FakeCommandRunner {
    async fn run_git_with_profile(
        &self,
        _cwd: &Path,
        args: &[&str],
        _envs: &[(&str, &str)],
        _profile: GitCommandProfile,
        _timeout_ms: u64,
    ) -> (i64, String, String) {
        let key: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        self.git_calls.lock().unwrap().push(key.clone());
        self.git_responses
            .lock()
            .unwrap()
            .get(&key)
            .cloned()
            .unwrap_or_else(|| (1, String::new(), format!("unmocked git args: {key:?}")))
    }

    async fn run_gh(&self, _cwd: &Path, args: &[&str], _timeout_ms: u64) -> GhCommandOutcome {
        let key: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        self.gh_calls.lock().unwrap().push(key);
        self.gh_outcomes
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(GhCommandOutcome::NotFound)
    }
}

#[tokio::test]
async fn fake_runner_repo_branch_info_handles_non_git_directory() {
    let runner = FakeCommandRunner::new().with_git(
        &["rev-parse", "--is-inside-work-tree"],
        128,
        "",
        "fatal: not a git repository",
    );
    let info = repo_branch_info_with_runner(&runner, Path::new("/virtual/non-git"), None)
        .await
        .expect("non-git should return Ok");
    assert!(!info.is_git_repo);
    assert_eq!(info.branch, None);
    assert!(!info.detached);
    assert_eq!(info.default_target_branch, "main");
    assert_eq!(info.provider, "unknown");
    assert_eq!(info.suggested_branch, None);
    assert_eq!(runner.git_calls().len(), 4);
}

#[tokio::test]
async fn fake_runner_repo_branch_info_handles_normal_branch_and_remote() {
    let status_v2 = concat!(
        "# branch.oid 0123456789abcdef0123456789abcdef01234567\0",
        "# branch.head feat/runner-seam\0",
        "# branch.upstream origin/feat/runner-seam\0",
        "# branch.ab +3 -1\0",
        "1 M. N... 100644 100644 100644 aaaaaaa bbbbbbb src/a.rs\0",
        "1 .M N... 100644 100644 100644 aaaaaaa bbbbbbb src/b.rs\0",
        "? src/c.rs\0",
    );
    let runner = FakeCommandRunner::new()
        .with_git(
            &[
                "status",
                "--porcelain=v2",
                "--branch",
                "-z",
                "--untracked-files=all",
            ],
            0,
            status_v2,
            "",
        )
        .with_git(
            &["remote", "-v"],
            0,
            "origin\thttps://github.com/ToBeDefined/Workstation.git (fetch)\norigin\thttps://github.com/ToBeDefined/Workstation.git (push)\n",
            "",
        )
        .with_git(
            &[
                "for-each-ref",
                "--format=%(refname)%09%(symref:short)",
                "refs/heads/main",
                "refs/heads/master",
                "refs/remotes/*/HEAD",
                "refs/remotes/*/main",
                "refs/remotes/*/master",
            ],
            0,
            "refs/remotes/origin/HEAD\torigin/main\n",
            "",
        );

    let info = repo_branch_info_with_runner(&runner, Path::new("/virtual/repo"), None)
        .await
        .expect("branch info should succeed");
    assert!(info.is_git_repo);
    assert_eq!(info.branch.as_deref(), Some("feat/runner-seam"));
    assert!(!info.detached);
    assert_eq!(info.default_target_branch, "main");
    assert_eq!(info.dirty_count, 3);
    assert_eq!(info.staged_count, 1);
    assert_eq!(info.unstaged_count, 2);
    assert_eq!(info.ahead, 3);
    assert_eq!(info.behind, 1);
    assert_eq!(info.remote_name.as_deref(), Some("origin"));
    assert_eq!(info.provider, "github");
    assert_eq!(info.repo_slug.as_deref(), Some("ToBeDefined/Workstation"));
    assert_eq!(info.suggested_branch.as_deref(), Some("feat/runner-seam"));
    assert_eq!(runner.git_calls().len(), 3);
}

#[tokio::test]
async fn fake_runner_repo_branch_info_handles_detached_head_and_task_hint() {
    let status_v2 = concat!(
        "# branch.oid abc1234567890abcdef0123456789abcdef01234\0",
        "# branch.head (detached)\0",
    );
    let runner = FakeCommandRunner::new()
        .with_git(
            &[
                "status",
                "--porcelain=v2",
                "--branch",
                "-z",
                "--untracked-files=all",
            ],
            0,
            status_v2,
            "",
        )
        .with_git(&["remote", "-v"], 0, "", "")
        .with_git(
            &[
                "for-each-ref",
                "--format=%(refname)%09%(symref:short)",
                "refs/heads/main",
                "refs/heads/master",
                "refs/remotes/*/HEAD",
                "refs/remotes/*/main",
                "refs/remotes/*/master",
            ],
            0,
            "refs/heads/master\t\n",
            "",
        );

    let info_with_hint =
        repo_branch_info_with_runner(&runner, Path::new("/virtual/detached"), Some("task/42 fix"))
            .await
            .expect("detached branch info with hint should succeed");
    assert!(info_with_hint.is_git_repo);
    assert!(info_with_hint.detached);
    assert_eq!(info_with_hint.branch, None);
    assert_eq!(info_with_hint.default_target_branch, "master");
    assert_eq!(
        info_with_hint.suggested_branch.as_deref(),
        Some("workstation/task_42_fix")
    );

    let info_without_hint =
        repo_branch_info_with_runner(&runner, Path::new("/virtual/detached"), None)
            .await
            .expect("detached branch info without hint should succeed");
    assert_eq!(
        info_without_hint.suggested_branch.as_deref(),
        Some("workstation/abc1234")
    );
}

#[tokio::test]
async fn delete_checkpoint_refs_removes_50_refs_in_batch() {
    let work = tempfile::tempdir().unwrap();
    let repo = work.path();
    let tree_oid = seed_commit_for_checkpoint_tests(repo).await;

    let ref_names: Vec<String> = (0..50)
        .map(|i| checkpoint_ref_name("task_batch", &format!("run_{i:03}")))
        .collect();
    create_refs_batch(repo, &ref_names, &tree_oid).await;

    for r in &ref_names {
        let (c, _, _) = run_git(repo, &["rev-parse", "--verify", r], 10_000).await;
        assert_eq!(c, 0, "expected ref {r} to exist before deletion");
    }

    let ref_slices: Vec<&str> = ref_names.iter().map(String::as_str).collect();
    delete_checkpoint_refs(repo, &ref_slices).await;

    for r in &ref_names {
        let (c, _, _) = run_git(repo, &["rev-parse", "--verify", r], 10_000).await;
        assert_ne!(c, 0, "expected ref {r} to be deleted");
    }
}

#[tokio::test]
async fn delete_checkpoint_refs_handles_missing_empty_and_duplicate_refs() {
    let work = tempfile::tempdir().unwrap();
    let repo = work.path();
    let tree_oid = seed_commit_for_checkpoint_tests(repo).await;

    let existing: Vec<String> = (0..5)
        .map(|i| checkpoint_ref_name("task_mix", &format!("run_{i}")))
        .collect();
    create_refs_batch(repo, &existing, &tree_oid).await;

    let missing_a = checkpoint_ref_name("task_mix", "missing_a");
    let missing_b = checkpoint_ref_name("task_mix", "missing_b");
    let input: Vec<&str> = vec![
        "",
        existing[0].as_str(),
        existing[0].as_str(),
        missing_a.as_str(),
        existing[1].as_str(),
        "",
        existing[2].as_str(),
        existing[2].as_str(),
        missing_b.as_str(),
        existing[3].as_str(),
        existing[4].as_str(),
    ];

    delete_checkpoint_refs(repo, &input).await;

    for r in &existing {
        let (c, _, _) = run_git(repo, &["rev-parse", "--verify", r], 10_000).await;
        assert_ne!(c, 0, "expected existing ref {r} to be deleted");
    }
}

#[tokio::test]
async fn delete_checkpoint_refs_handles_non_git_dir_and_empty_list() {
    let dir = tempfile::tempdir().unwrap();
    let some_ref = checkpoint_ref_name("task_ng", "run_1");

    // Non-Git directory returns cleanly without error
    delete_checkpoint_refs(dir.path(), &[some_ref.as_str()]).await;

    // Empty and all-empty ref lists return cleanly without invoking Git
    let missing_dir = dir.path().join("does_not_exist");
    delete_checkpoint_refs(&missing_dir, &[]).await;
    delete_checkpoint_refs(&missing_dir, &["", ""]).await;
}

#[tokio::test]
async fn delete_checkpoint_refs_falls_back_per_ref_on_batch_failure() {
    let work = tempfile::tempdir().unwrap();
    let repo = work.path();
    let tree_oid = seed_commit_for_checkpoint_tests(repo).await;

    let valid_refs: Vec<String> = (0..5)
        .map(|i| checkpoint_ref_name("task_fallback", &format!("run_{i}")))
        .collect();
    create_refs_batch(repo, &valid_refs, &tree_oid).await;

    // Mix an invalid ref name ("..") that causes `git update-ref --stdin` to fail the batch
    let mixed: Vec<&str> = vec![
        valid_refs[0].as_str(),
        valid_refs[1].as_str(),
        "refs/workbench/checkpoints/task_fallback/bad..ref",
        valid_refs[2].as_str(),
        valid_refs[3].as_str(),
        valid_refs[4].as_str(),
    ];

    delete_checkpoint_refs(repo, &mixed).await;

    for r in &valid_refs {
        let (c, _, _) = run_git(repo, &["rev-parse", "--verify", r], 10_000).await;
        assert_ne!(
            c, 0,
            "expected valid ref {r} to be deleted via per-ref fallback"
        );
    }
}

#[tokio::test]
async fn fake_runner_repo_commit_rejects_non_git_empty_message_and_detached_head() {
    let non_git = FakeCommandRunner::new().with_git(
        &["rev-parse", "--is-inside-work-tree"],
        128,
        "",
        "not a git repo",
    );
    let base_req = RepoCommitRequest {
        cwd: Some("/virtual/repo".into()),
        repo_path: None,
        task_id: None,
        message: "feat: test".into(),
        branch: None,
        stage_all: Some(true),
        paths: vec![],
    };
    let err = repo_commit_with_runner(&non_git, Path::new("/virtual/repo"), &base_req)
        .await
        .expect_err("non-git commit must fail");
    assert_eq!(err.code, "INVALID_INPUT");
    assert_eq!(err.reason_code.as_deref(), Some("not_git_repo"));

    let empty_msg_req = RepoCommitRequest {
        message: "   ".into(),
        ..base_req.clone()
    };
    let err = repo_commit_with_runner(
        &FakeCommandRunner::git_repo(),
        Path::new("/virtual/repo"),
        &empty_msg_req,
    )
    .await
    .expect_err("empty message must fail");
    assert_eq!(err.code, "INVALID_INPUT");
    assert_eq!(err.reason_code.as_deref(), Some("empty_commit_message"));

    let detached = FakeCommandRunner::git_repo().with_git(
        &["symbolic-ref", "--quiet", "--short", "HEAD"],
        1,
        "",
        "",
    );
    let err = repo_commit_with_runner(&detached, Path::new("/virtual/repo"), &base_req)
        .await
        .expect_err("detached HEAD without branch must fail");
    assert_eq!(err.code, "INVALID_INPUT");
    assert_eq!(
        err.reason_code.as_deref(),
        Some("detached_head_branch_required")
    );
}

#[tokio::test]
async fn fake_runner_repo_commit_detects_branch_collision_and_commits_new_branch() {
    let collision_runner = FakeCommandRunner::git_repo()
        .with_git(&["symbolic-ref", "--quiet", "--short", "HEAD"], 1, "", "")
        .with_git(
            &["check-ref-format", "--branch", "feat/existing"],
            0,
            "",
            "",
        )
        .with_git(
            &[
                "add",
                "-A",
                "--",
                ".",
                ":(exclude).workstation",
                ":(exclude).workbench",
            ],
            0,
            "",
            "",
        )
        .with_git(
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--cached",
                "--name-only",
                "-z",
            ],
            0,
            "src/lib.rs\0",
            "",
        )
        .with_git(
            &[
                "show-ref",
                "--verify",
                "--quiet",
                "refs/heads/feat/existing",
            ],
            0,
            "",
            "",
        );
    let collision_req = RepoCommitRequest {
        cwd: Some("/virtual/repo".into()),
        repo_path: None,
        task_id: None,
        message: "feat: commit".into(),
        branch: Some("feat/existing".into()),
        stage_all: Some(true),
        paths: vec![],
    };
    let err = repo_commit_with_runner(
        &collision_runner,
        Path::new("/virtual/repo"),
        &collision_req,
    )
    .await
    .expect_err("existing branch collision must fail");
    assert_eq!(err.code, "BRANCH_EXISTS");
    assert_eq!(err.reason_code.as_deref(), Some("branch_already_exists"));

    let success_runner = FakeCommandRunner::git_repo()
        .with_git(&["symbolic-ref", "--quiet", "--short", "HEAD"], 1, "", "")
        .with_git(
            &["check-ref-format", "--branch", "feat/new-branch"],
            0,
            "",
            "",
        )
        .with_git(
            &[
                "add",
                "-A",
                "--",
                ".",
                ":(exclude).workstation",
                ":(exclude).workbench",
            ],
            0,
            "",
            "",
        )
        .with_git(
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--cached",
                "--name-only",
                "-z",
            ],
            0,
            "src/a.rs\0src/b.rs\0",
            "",
        )
        .with_git(
            &[
                "show-ref",
                "--verify",
                "--quiet",
                "refs/heads/feat/new-branch",
            ],
            1,
            "",
            "",
        )
        .with_git(&["checkout", "-b", "feat/new-branch"], 0, "", "")
        .with_git(&["commit", "-m", "feat: new branch"], 0, "", "")
        .with_git(
            &["rev-parse", "HEAD"],
            0,
            "1234567890abcdef1234567890abcdef12345678\n",
            "",
        );
    let success_req = RepoCommitRequest {
        cwd: Some("/virtual/repo".into()),
        repo_path: None,
        task_id: None,
        message: "feat: new branch".into(),
        branch: Some("feat/new-branch".into()),
        stage_all: Some(true),
        paths: vec![],
    };
    let resp = repo_commit_with_runner(&success_runner, Path::new("/virtual/repo"), &success_req)
        .await
        .expect("commit on new branch should succeed");
    assert!(resp.ok);
    assert_eq!(resp.branch, "feat/new-branch");
    assert_eq!(resp.short_sha, "1234567");
    assert!(resp.created_branch);
    assert_eq!(resp.committed_files, 2);
}

#[tokio::test]
async fn fake_runner_repo_push_enforces_guardrails_and_handles_non_fast_forward() {
    let non_git = FakeCommandRunner::new().with_git(
        &["rev-parse", "--is-inside-work-tree"],
        128,
        "",
        "not a git repo",
    );
    let base_req = RepoPushRequest {
        cwd: Some("/virtual/repo".into()),
        repo_path: None,
        task_id: None,
        remote: Some("origin".into()),
        branch: None,
        force: None,
        force_with_lease: None,
    };
    let err = repo_push_with_runner(&non_git, Path::new("/virtual/repo"), &base_req)
        .await
        .expect_err("non-git push must fail");
    assert_eq!(err.code, "INVALID_INPUT");
    assert_eq!(err.reason_code.as_deref(), Some("not_git_repo"));

    for (force, force_with_lease) in [(Some(true), None), (None, Some(true))] {
        let req = RepoPushRequest {
            force,
            force_with_lease,
            ..base_req.clone()
        };
        let err = repo_push_with_runner(
            &FakeCommandRunner::git_repo(),
            Path::new("/virtual/repo"),
            &req,
        )
        .await
        .expect_err("force push must be denied");
        assert_eq!(err.code, "POLICY_DENIED");
        assert_eq!(err.reason_code.as_deref(), Some("force_push_forbidden"));
    }

    let detached = FakeCommandRunner::git_repo().with_git(
        &["symbolic-ref", "--quiet", "--short", "HEAD"],
        1,
        "",
        "",
    );
    let err = repo_push_with_runner(&detached, Path::new("/virtual/repo"), &base_req)
        .await
        .expect_err("detached push without branch must fail");
    assert_eq!(err.code, "INVALID_INPUT");
    assert_eq!(err.reason_code.as_deref(), Some("detached_head"));

    let protected = FakeCommandRunner::git_repo().with_git(
        &["symbolic-ref", "--quiet", "--short", "HEAD"],
        0,
        "main\n",
        "",
    );
    let err = repo_push_with_runner(&protected, Path::new("/virtual/repo"), &base_req)
        .await
        .expect_err("protected branch push must be denied");
    assert_eq!(err.code, "POLICY_DENIED");
    assert_eq!(err.reason_code.as_deref(), Some("protected_branch"));

    let rejected = FakeCommandRunner::git_repo()
        .with_git(
            &["symbolic-ref", "--quiet", "--short", "HEAD"],
            0,
            "feat/topic\n",
            "",
        )
        .with_git(
            &["push", "-u", "origin", "feat/topic"],
            1,
            "",
            " ! [rejected]        feat/topic -> feat/topic (non-fast-forward)\nerror: failed to push some refs",
        );
    let err = repo_push_with_runner(&rejected, Path::new("/virtual/repo"), &base_req)
        .await
        .expect_err("non-fast-forward push must return PUSH_REJECTED");
    assert_eq!(err.code, "PUSH_REJECTED");
    assert_eq!(err.reason_code.as_deref(), Some("non_fast_forward"));

    let ok_runner = FakeCommandRunner::git_repo()
        .with_git(
            &["symbolic-ref", "--quiet", "--short", "HEAD"],
            0,
            "feat/topic\n",
            "",
        )
        .with_git(
            &["push", "-u", "origin", "feat/topic"],
            0,
            "",
            "Branch 'feat/topic' set up to track 'origin/feat/topic'.\n",
        );
    let resp = repo_push_with_runner(&ok_runner, Path::new("/virtual/repo"), &base_req)
        .await
        .expect("normal push should succeed");
    assert!(resp.ok);
    assert_eq!(resp.upstream, "origin/feat/topic");
    assert_eq!(resp.branch, "feat/topic");
}

#[tokio::test]
async fn fake_runner_github_create_draft_pr_covers_policies_errors_and_success() {
    let base_req = GithubCreateDraftPrRequest {
        cwd: Some("/virtual/repo".into()),
        repo_path: None,
        task_id: None,
        source_branch: "feat/isolated-pr".into(),
        target_branch: Some("main".into()),
        title: "Draft: isolated test".into(),
        body: Some("Body text".into()),
        draft: Some(true),
        auto_merge: Some(false),
    };

    let non_git = FakeCommandRunner::new().with_git(
        &["rev-parse", "--is-inside-work-tree"],
        128,
        "",
        "not a git repo",
    );
    let err = github_create_draft_pr_with_runner(&non_git, Path::new("/virtual/repo"), &base_req)
        .await
        .expect_err("non-git PR creation must fail");
    assert_eq!(err.code, "INVALID_INPUT");
    assert_eq!(err.reason_code.as_deref(), Some("not_git_repo"));

    let non_draft_req = GithubCreateDraftPrRequest {
        draft: Some(false),
        ..base_req.clone()
    };
    let err = github_create_draft_pr_with_runner(
        &FakeCommandRunner::git_repo(),
        Path::new("/virtual/repo"),
        &non_draft_req,
    )
    .await
    .expect_err("non-draft PR must be denied");
    assert_eq!(err.code, "POLICY_DENIED");
    assert_eq!(err.reason_code.as_deref(), Some("draft_only_policy"));

    let auto_merge_req = GithubCreateDraftPrRequest {
        auto_merge: Some(true),
        ..base_req.clone()
    };
    let err = github_create_draft_pr_with_runner(
        &FakeCommandRunner::git_repo(),
        Path::new("/virtual/repo"),
        &auto_merge_req,
    )
    .await
    .expect_err("auto_merge must be denied");
    assert_eq!(err.code, "POLICY_DENIED");
    assert_eq!(err.reason_code.as_deref(), Some("auto_merge_forbidden"));

    let validated_git = || {
        FakeCommandRunner::git_repo()
            .with_git(
                &["check-ref-format", "--branch", "feat/isolated-pr"],
                0,
                "",
                "",
            )
            .with_git(&["check-ref-format", "--branch", "main"], 0, "", "")
    };

    let missing_gh = validated_git().with_gh(GhCommandOutcome::NotFound);
    let err =
        github_create_draft_pr_with_runner(&missing_gh, Path::new("/virtual/repo"), &base_req)
            .await
            .expect_err("missing gh must fail");
    assert_eq!(err.code, "GH_CLI_UNAVAILABLE");
    assert_eq!(err.reason_code.as_deref(), Some("gh_not_found"));

    let unauth_gh = validated_git().with_gh(GhCommandOutcome::Output {
        success: false,
        stdout: String::new(),
        stderr: "To get started with GitHub CLI, please run:  gh auth login\n".into(),
    });
    let err = github_create_draft_pr_with_runner(&unauth_gh, Path::new("/virtual/repo"), &base_req)
        .await
        .expect_err("unauthenticated gh must fail");
    assert_eq!(err.code, "GH_AUTH_REQUIRED");
    assert_eq!(err.reason_code.as_deref(), Some("gh_auth_required"));

    let timeout_gh = validated_git().with_gh(GhCommandOutcome::TimedOut);
    let err =
        github_create_draft_pr_with_runner(&timeout_gh, Path::new("/virtual/repo"), &base_req)
            .await
            .expect_err("gh timeout must fail");
    assert_eq!(err.code, "GH_TIMEOUT");
    assert_eq!(err.reason_code.as_deref(), Some("gh_timeout"));

    let ok_gh = validated_git().with_gh(GhCommandOutcome::Output {
        success: true,
        stdout: "https://github.com/ToBeDefined/Workstation/pull/321\n".into(),
        stderr: String::new(),
    });
    let resp = github_create_draft_pr_with_runner(&ok_gh, Path::new("/virtual/repo"), &base_req)
        .await
        .expect("draft PR creation should succeed");
    assert!(resp.draft);
    assert_eq!(resp.number, Some(321));
    assert_eq!(
        resp.url,
        "https://github.com/ToBeDefined/Workstation/pull/321"
    );
    assert_eq!(resp.source_branch, "feat/isolated-pr");
    assert_eq!(resp.target_branch, "main");
    assert_eq!(
        ok_gh.gh_calls(),
        vec![vec![
            "pr",
            "create",
            "--draft",
            "--base",
            "main",
            "--head",
            "feat/isolated-pr",
            "--title",
            "Draft: isolated test",
            "--body",
            "Body text",
        ]]
    );
}

async fn init_temp_git_repo_with_commit(dir: &Path) {
    let (c, _, e) = run_git(dir, &["init", "-q"], 10_000).await;
    assert_eq!(c, 0, "git init failed: {e}");
    let _ = run_git(dir, &["config", "user.email", "test@example.com"], 10_000).await;
    let _ = run_git(dir, &["config", "user.name", "Test User"], 10_000).await;
    std::fs::write(dir.join("README.md"), "hello\n").unwrap();
    let (c, _, e) = run_git(dir, &["add", "."], 10_000).await;
    assert_eq!(c, 0, "git add failed: {e}");
    let (c, _, e) = run_git(dir, &["commit", "-m", "initial"], 10_000).await;
    assert_eq!(c, 0, "git commit failed: {e}");
}

#[tokio::test]
async fn worktree_inspect_safe_remove_dirty_refusal_force_and_prune() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    init_temp_git_repo_with_commit(&repo).await;

    let wt1 = tmp.path().join("wt-clean");
    create_worktree(&repo, &wt1).await.unwrap();

    // Clean worktree inspection & repo root resolution
    let resolved_root = resolve_worktree_repo_root(&wt1)
        .await
        .expect("resolve_worktree_repo_root should find parent repo");
    assert_eq!(
        std::fs::canonicalize(&resolved_root).unwrap(),
        std::fs::canonicalize(&repo).unwrap()
    );
    let insp = inspect_worktree(Some(&repo), &wt1).await;
    assert!(insp.exists);
    assert!(insp.clean);
    assert_eq!(insp.dirty_count, 0);
    assert_eq!(insp.untracked_count, 0);
    assert_eq!(insp.ahead_of_repo_head, 0);

    // Untracked file makes worktree dirty -> non-forced remove refused with WORKTREE_DIRTY
    std::fs::write(wt1.join("untracked.txt"), "wip\n").unwrap();
    let insp_dirty = inspect_worktree(Some(&repo), &wt1).await;
    assert!(!insp_dirty.clean);
    assert_eq!(insp_dirty.dirty_count, 1);
    assert_eq!(insp_dirty.untracked_count, 1);

    let err = remove_worktree_safe(&repo, &wt1, false)
        .await
        .expect_err("dirty worktree must refuse non-forced removal");
    assert_eq!(err.code, "WORKTREE_DIRTY");
    assert_eq!(err.reason_code.as_deref(), Some("worktree_dirty"));
    assert!(wt1.exists());

    // Forced removal succeeds and prunes metadata
    let res = remove_worktree_safe(&repo, &wt1, true)
        .await
        .expect("forced removal must succeed");
    assert!(res.removed);
    assert!(res.pruned);
    assert!(!res.already_missing);
    assert!(!wt1.exists());

    // Commits ahead of main repo HEAD also trigger WORKTREE_DIRTY
    let wt2 = tmp.path().join("wt-ahead");
    create_worktree(&repo, &wt2).await.unwrap();
    std::fs::write(wt2.join("committed.txt"), "ahead\n").unwrap();
    let (c, _, _) = run_git(&wt2, &["add", "committed.txt"], 10_000).await;
    assert_eq!(c, 0);
    let (c, _, _) = run_git(&wt2, &["commit", "-m", "worktree commit"], 10_000).await;
    assert_eq!(c, 0);
    let insp_ahead = inspect_worktree(Some(&repo), &wt2).await;
    assert!(!insp_ahead.clean);
    assert_eq!(insp_ahead.dirty_count, 0);
    assert_eq!(insp_ahead.ahead_of_repo_head, 1);

    let err_ahead = remove_worktree_safe(&repo, &wt2, false)
        .await
        .expect_err("worktree ahead of main HEAD must refuse non-forced removal");
    assert_eq!(err_ahead.code, "WORKTREE_DIRTY");
    assert!(wt2.exists());

    // Manually deleting worktree dir + calling remove_worktree_safe succeeds idempotently and prunes
    std::fs::remove_dir_all(&wt2).unwrap();
    let res_missing = remove_worktree_safe(&repo, &wt2, false)
        .await
        .expect("missing worktree removal must succeed idempotently");
    assert!(!res_missing.removed);
    assert!(res_missing.pruned);
    assert!(res_missing.already_missing);

    // Clean worktree removes cleanly without force and prunes git metadata
    let wt3 = tmp.path().join("wt-clean-remove");
    create_worktree(&repo, &wt3).await.unwrap();
    let res_clean = remove_worktree_safe(&repo, &wt3, false)
        .await
        .expect("clean worktree removal must succeed");
    assert!(res_clean.removed);
    assert!(res_clean.pruned);
    assert!(!wt3.exists());

    prune_worktrees(&repo).await.unwrap();
    let (_, list_out, _) = run_git(&repo, &["worktree", "list", "--porcelain"], 10_000).await;
    assert!(!list_out.contains("wt-clean"));
    assert!(!list_out.contains("wt-ahead"));
    assert!(!list_out.contains("wt-clean-remove"));
}

#[tokio::test]
async fn create_worktree_from_tree_restores_checkpoint_without_mutating_source() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let home = dir.path().join("home");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&home).unwrap();

    let (code, _, err) = run_git(&repo, &["init"], 10_000).await;
    assert_eq!(code, 0, "git init failed: {err}");
    let _ = run_git(&repo, &["config", "user.email", "test@example.com"], 10_000).await;
    let _ = run_git(&repo, &["config", "user.name", "Test User"], 10_000).await;

    std::fs::write(repo.join("app.txt"), "v1\n").unwrap();
    let (code, _, err) = run_git(&repo, &["add", "."], 10_000).await;
    assert_eq!(code, 0, "git add failed: {err}");
    let (code, _, err) = run_git(&repo, &["commit", "-m", "initial"], 10_000).await;
    assert_eq!(code, 0, "git commit failed: {err}");

    // Snapshot at v1 + extra checkpoint file
    std::fs::write(repo.join("app.txt"), "checkpoint-v1\n").unwrap();
    std::fs::write(repo.join("cp_only.txt"), "at-checkpoint\n").unwrap();
    let (tree_oid, _ref_name) = create_checkpoint_snapshot(&repo, &home, "task_src", "run_1")
        .await
        .unwrap()
        .expect("git repo should produce checkpoint");

    // Mutate source repo after checkpoint
    std::fs::write(repo.join("app.txt"), "later-v2\n").unwrap();
    std::fs::write(repo.join("later.txt"), "created-later\n").unwrap();
    std::fs::remove_file(repo.join("cp_only.txt")).unwrap();

    let wt_dir = home.join("worktrees").join("task_fork");
    let wt_path = create_worktree_from_tree(&repo, &wt_dir, &home, "task_fork", &tree_oid)
        .await
        .expect("create_worktree_from_tree should succeed");
    assert_eq!(PathBuf::from(&wt_path), wt_dir);

    // Forked worktree matches checkpoint exactly
    assert_eq!(
        std::fs::read_to_string(wt_dir.join("app.txt")).unwrap(),
        "checkpoint-v1\n"
    );
    assert_eq!(
        std::fs::read_to_string(wt_dir.join("cp_only.txt")).unwrap(),
        "at-checkpoint\n"
    );
    assert!(!wt_dir.join("later.txt").exists());

    // Source repo remains untouched
    assert_eq!(
        std::fs::read_to_string(repo.join("app.txt")).unwrap(),
        "later-v2\n"
    );
    assert_eq!(
        std::fs::read_to_string(repo.join("later.txt")).unwrap(),
        "created-later\n"
    );
    assert!(!repo.join("cp_only.txt").exists());
}

#[tokio::test]
async fn create_worktree_from_tree_cleans_up_worktree_on_invalid_tree_oid() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let home = dir.path().join("home");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&home).unwrap();

    let (code, _, _) = run_git(&repo, &["init"], 10_000).await;
    assert_eq!(code, 0);
    let _ = run_git(&repo, &["config", "user.email", "test@example.com"], 10_000).await;
    let _ = run_git(&repo, &["config", "user.name", "Test User"], 10_000).await;
    std::fs::write(repo.join("app.txt"), "v1\n").unwrap();
    let _ = run_git(&repo, &["add", "."], 10_000).await;
    let _ = run_git(&repo, &["commit", "-m", "initial"], 10_000).await;

    let wt_dir = home.join("worktrees").join("task_bad_fork");
    let err = create_worktree_from_tree(
        &repo,
        &wt_dir,
        &home,
        "task_bad_fork",
        "0000000000000000000000000000000000000000",
    )
    .await
    .expect_err("invalid tree_oid must fail");
    assert_eq!(err.code, "NOT_FOUND");
    assert!(
        !wt_dir.exists(),
        "failed worktree directory must be cleaned up"
    );
}

#[tokio::test]
async fn repo_apply_to_base_applies_tracked_and_untracked_and_keeps_worktree() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("base");
    let wt = tmp.path().join("wt_task_1");
    std::fs::create_dir_all(&base).unwrap();
    init_git_repo(&base).await;

    std::fs::write(base.join("lib.rs"), "pub fn v() -> i32 { 1 }\n").unwrap();
    let (c, _, e) = run_git(&base, &["add", "."], 10_000).await;
    assert_eq!(c, 0, "{e}");
    let (c, _, e) = run_git(&base, &["commit", "-m", "initial"], 10_000).await;
    assert_eq!(c, 0, "{e}");

    create_worktree(&base, &wt).await.unwrap();

    // Modify tracked file and create a nested untracked file in worktree.
    std::fs::write(wt.join("lib.rs"), "pub fn v() -> i32 { 2 }\n").unwrap();
    std::fs::create_dir_all(wt.join("nested")).unwrap();
    std::fs::write(wt.join("nested/new.txt"), "hello\nworld\n").unwrap();

    let resp = repo_apply_to_base_with_options(&wt, &base, "task_1", GitTrustOptions::default())
        .await
        .expect("clean apply should succeed");

    assert!(resp.ok);
    assert!(resp.worktree_kept);
    assert_eq!(resp.applied_files, vec!["lib.rs", "nested/new.txt"]);
    assert_eq!(resp.untracked_files, vec!["nested/new.txt"]);
    assert_eq!(resp.additions, 3);
    assert_eq!(resp.deletions, 1);

    // Base checkout now has both changes.
    assert_eq!(
        std::fs::read_to_string(base.join("lib.rs")).unwrap(),
        "pub fn v() -> i32 { 2 }\n"
    );
    assert_eq!(
        std::fs::read_to_string(base.join("nested/new.txt")).unwrap(),
        "hello\nworld\n"
    );
    // Worktree remains intact.
    assert!(wt.exists());
    assert_eq!(
        std::fs::read_to_string(wt.join("lib.rs")).unwrap(),
        "pub fn v() -> i32 { 2 }\n"
    );
}

#[tokio::test]
async fn repo_apply_to_base_rejects_dirty_base_with_zero_writes() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("base");
    let wt = tmp.path().join("wt_task_dirty");
    std::fs::create_dir_all(&base).unwrap();
    init_git_repo(&base).await;

    std::fs::write(base.join("a.txt"), "one\n").unwrap();
    let (c, _, _) = run_git(&base, &["add", "."], 10_000).await;
    assert_eq!(c, 0);
    let (c, _, _) = run_git(&base, &["commit", "-m", "init"], 10_000).await;
    assert_eq!(c, 0);

    create_worktree(&base, &wt).await.unwrap();
    std::fs::write(wt.join("a.txt"), "from-worktree\n").unwrap();
    std::fs::write(wt.join("new.txt"), "new-file\n").unwrap();

    // Make base checkout dirty.
    std::fs::write(base.join("local.tmp"), "uncommitted\n").unwrap();

    let err = repo_apply_to_base_with_options(&wt, &base, "task_dirty", GitTrustOptions::default())
        .await
        .unwrap_err();
    assert_eq!(err.code, "DIRTY_BASE");
    assert_eq!(err.reason_code.as_deref(), Some("dirty_base_checkout"));
    assert!(err.message.contains("local.tmp"));

    // Zero writes performed on base checkout.
    assert_eq!(
        std::fs::read_to_string(base.join("a.txt")).unwrap(),
        "one\n"
    );
    assert!(!base.join("new.txt").exists());
}

#[tokio::test]
async fn repo_apply_to_base_rejects_conflicting_hunk_with_zero_writes() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("base");
    let wt = tmp.path().join("wt_task_conflict");
    std::fs::create_dir_all(&base).unwrap();
    init_git_repo(&base).await;

    std::fs::write(base.join("conflict.txt"), "line1\nline2\n").unwrap();
    let (c, _, _) = run_git(&base, &["add", "."], 10_000).await;
    assert_eq!(c, 0);
    let (c, _, _) = run_git(&base, &["commit", "-m", "init"], 10_000).await;
    assert_eq!(c, 0);

    create_worktree(&base, &wt).await.unwrap();
    // Worktree edits conflict.txt and adds an untracked file.
    std::fs::write(wt.join("conflict.txt"), "worktree-edit\nline2\n").unwrap();
    std::fs::write(wt.join("extra.txt"), "should-not-be-copied\n").unwrap();

    // Base advances with a conflicting commit so base is clean, but patch fails --check.
    std::fs::write(base.join("conflict.txt"), "base-diverged\nline2\n").unwrap();
    let (c, _, _) = run_git(&base, &["add", "."], 10_000).await;
    assert_eq!(c, 0);
    let (c, _, _) = run_git(&base, &["commit", "-m", "diverge"], 10_000).await;
    assert_eq!(c, 0);

    let err =
        repo_apply_to_base_with_options(&wt, &base, "task_conflict", GitTrustOptions::default())
            .await
            .unwrap_err();
    assert_eq!(err.code, "APPLY_CONFLICT");
    assert_eq!(err.reason_code.as_deref(), Some("patch_conflict"));
    assert!(err.message.contains("conflict.txt"));

    // Zero partial writes on base checkout (neither conflict.txt nor extra.txt mutated).
    assert_eq!(
        std::fs::read_to_string(base.join("conflict.txt")).unwrap(),
        "base-diverged\nline2\n"
    );
    assert!(!base.join("extra.txt").exists());
}

#[tokio::test]
async fn fake_runner_github_read_only_pr_rpcs_parse_list_view_diff_checks_and_comments() {
    let list_json = serde_json::json!([
        {
            "number": 142,
            "title": "Add GitHub PR status and CI check polling",
            "state": "OPEN",
            "isDraft": true,
            "headRefName": "feat/github-pr-loop",
            "baseRefName": "main",
            "url": "https://github.com/ToBeDefined/Workstation/pull/142",
            "author": { "login": "alice" },
            "body": "Implements background polling",
            "headRefOid": "abc1234",
            "updatedAt": "2027-01-01T00:00:00Z",
            "statusCheckRollup": [
                { "name": "cargo fmt", "status": "COMPLETED", "conclusion": "SUCCESS" },
                { "name": "cargo clippy", "status": "COMPLETED", "conclusion": "SUCCESS" },
                { "name": "cargo test", "status": "COMPLETED", "conclusion": "FAILURE" }
            ]
        }
    ])
    .to_string();
    let list_runner = FakeCommandRunner::git_repo().with_gh(GhCommandOutcome::Output {
        success: true,
        stdout: list_json,
        stderr: String::new(),
    });
    let listed = github_list_prs_with_runner(
        &list_runner,
        Path::new("/virtual/repo"),
        Some("opened"),
        Some(20),
    )
    .await
    .expect("listPrs should succeed");
    assert_eq!(listed.repo.as_deref(), Some("ToBeDefined/Workstation"));
    assert_eq!(listed.prs.len(), 1);
    assert_eq!(listed.prs[0].number, 142);
    assert_eq!(listed.prs[0].state, "open");
    assert!(listed.prs[0].draft);
    assert_eq!(listed.prs[0].ci_status, "fail");
    assert_eq!(listed.prs[0].checks_passed, 2);
    assert_eq!(listed.prs[0].checks_failed, 1);

    // gh pr checks often exits non-zero (1 or 8) while emitting valid JSON on stdout
    let checks_json = serde_json::json!([
        { "name": "cargo fmt", "state": "SUCCESS", "bucket": "pass", "workflow": "CI", "link": "https://example.com/1" },
        { "name": "cargo test", "state": "FAILURE", "bucket": "fail", "workflow": "CI", "description": "1 test failed", "link": "https://example.com/2" },
        { "name": "desktop-e2e", "state": "PENDING", "bucket": "pending", "workflow": "CI", "link": "https://example.com/3" }
    ])
    .to_string();
    let checks_runner = FakeCommandRunner::git_repo().with_gh(GhCommandOutcome::Output {
        success: false,
        stdout: checks_json,
        stderr: String::new(),
    });
    let checks = github_get_pr_checks_with_runner(&checks_runner, Path::new("/virtual/repo"), 142)
        .await
        .expect("getPrChecks should parse valid JSON even on non-zero exit");
    assert_eq!(checks.summary.total, 3);
    assert_eq!(checks.summary.passed, 1);
    assert_eq!(checks.summary.failed, 1);
    assert_eq!(checks.summary.pending, 1);
    assert_eq!(checks.summary.ci_status, "fail");

    // Unified diff parsing
    let sample_diff = concat!(
        "diff --git a/src/server/gitops.rs b/src/server/gitops.rs\n",
        "index 1111111..2222222 100644\n",
        "--- a/src/server/gitops.rs\n",
        "+++ b/src/server/gitops.rs\n",
        "@@ -1,2 +1,3 @@\n",
        " fn a() {}\n",
        "-fn old() {}\n",
        "+fn new1() {}\n",
        "+fn new2() {}\n",
    );
    let diff_runner = FakeCommandRunner::git_repo().with_gh(GhCommandOutcome::Output {
        success: true,
        stdout: sample_diff.into(),
        stderr: String::new(),
    });
    let (files, patch, summary) =
        github_get_pr_diff_with_runner(&diff_runner, Path::new("/virtual/repo"), 142)
            .await
            .expect("getPrDiff should succeed");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "src/server/gitops.rs");
    assert_eq!(files[0].additions, 2);
    assert_eq!(files[0].deletions, 1);
    assert_eq!(summary["additions"], 2);
    assert!(patch.contains("fn new2()"));

    // Both inline review comments and issue comments merged
    let review_json = serde_json::json!([
        {
            "id": 101,
            "user": { "login": "mchen-arch" },
            "body": "Handle gh CLI timeout cleanly here",
            "path": "src/server/gitops.rs",
            "line": 42,
            "created_at": "2027-01-01T00:01:00Z",
            "html_url": "https://github.com/ToBeDefined/Workstation/pull/142#discussion_r101"
        }
    ])
    .to_string();
    let issue_json = serde_json::json!([
        {
            "id": 202,
            "user": { "login": "elena-rostova" },
            "body": "Please add unit tests for auth failures",
            "created_at": "2027-01-01T00:02:00Z",
            "html_url": "https://github.com/ToBeDefined/Workstation/pull/142#issuecomment-202"
        }
    ])
    .to_string();
    let comments_runner = FakeCommandRunner::git_repo()
        .with_gh(GhCommandOutcome::Output {
            success: true,
            stdout: review_json,
            stderr: String::new(),
        })
        .with_gh(GhCommandOutcome::Output {
            success: true,
            stdout: issue_json,
            stderr: String::new(),
        });
    let comments =
        github_get_pr_comments_with_runner(&comments_runner, Path::new("/virtual/repo"), 142)
            .await
            .expect("getPrComments should succeed");
    assert_eq!(comments.comments.len(), 2);
    assert_eq!(comments.comments[0].kind, "review");
    assert_eq!(
        comments.comments[0].path.as_deref(),
        Some("src/server/gitops.rs")
    );
    assert_eq!(comments.comments[0].line, Some(42));
    assert_eq!(comments.comments[1].kind, "issue");
    assert_eq!(comments.comments[1].path, None);

    // Verify all gh api calls are strictly GET
    for call in comments_runner.gh_calls() {
        assert_eq!(call[0], "api");
        assert_eq!(call[1], "-X");
        assert_eq!(call[2], "GET");
    }
}

#[test]
fn parse_numstat_z_handles_modified_binary_and_renamed_entries() {
    let raw = concat!(
        "12\t4\tsrc/main.rs\0",
        "-\t-\tassets/logo.png\0",
        "3\t1\t\0old/name.rs\0new/name.rs\0",
    );
    let stats = parse_numstat_z(raw);
    assert_eq!(stats.get("src/main.rs"), Some(&(12, 4)));
    assert_eq!(stats.get("assets/logo.png"), Some(&(0, 0)));
    assert_eq!(stats.get("new/name.rs"), Some(&(3, 1)));
    assert_eq!(stats.len(), 3);
}
