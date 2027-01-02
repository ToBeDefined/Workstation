use super::*;

#[test]
fn resolve_shell_fallback_order() {
    assert_eq!(
        resolve_shell_with(|p| matches!(p.to_str(), Some("/bin/zsh" | "/bin/bash" | "/bin/sh"))),
        ("/bin/zsh", "-lc")
    );
    assert_eq!(
        resolve_shell_with(|p| matches!(p.to_str(), Some("/bin/bash" | "/bin/sh"))),
        ("/bin/bash", "-lc")
    );
    assert_eq!(
        resolve_shell_with(|p| p == Path::new("/bin/sh")),
        ("/bin/sh", "-c")
    );
    assert_eq!(resolve_shell_with(|_| false), ("/bin/sh", "-c"));
}

#[tokio::test]
async fn run_shell_capture_executes_command_and_captures_exit_code() {
    let dir = tempfile::tempdir().unwrap();

    let ok = run_shell_capture("echo hello-workbench", dir.path(), 5_000).await;
    assert_eq!(ok.exit_code, 0);
    assert!(!ok.timed_out);
    assert!(!ok.cancelled);
    assert_eq!(ok.stdout.trim(), "hello-workbench");

    let fail = run_shell_capture("echo err-msg >&2; exit 42", dir.path(), 5_000).await;
    assert_eq!(fail.exit_code, 42);
    assert!(!fail.timed_out);
    assert!(!fail.cancelled);
    assert!(fail.stderr.contains("err-msg"));
}

#[tokio::test]
async fn run_shell_capture_with_policy_blocks_high_risk_and_unparseable_commands() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("must_not_exist.txt");

    let rm =
        run_shell_capture_with_policy("rm -rf /tmp/never-run-this", dir.path(), 5_000, None, "A3")
            .await;
    assert_eq!(rm.exit_code, 126);
    assert!(rm.stderr.contains("blocked by shell policy"));

    let redir_a2 = run_shell_capture_with_policy(
        &format!("echo pwn > {}", marker.to_string_lossy()),
        dir.path(),
        5_000,
        None,
        "A2",
    )
    .await;
    assert_eq!(redir_a2.exit_code, 126);
    assert!(
        !marker.exists(),
        "blocked command must not spawn shell or create files"
    );

    let bad_syntax =
        run_shell_capture_with_policy("echo 'unterminated", dir.path(), 5_000, None, "A3").await;
    assert_eq!(bad_syntax.exit_code, 126);
}

#[cfg(unix)]
#[test]
fn check_and_restore_protected_unlinks_symlinks_without_modifying_outside_canary() {
    use std::os::unix::fs::symlink;

    let outer = tempfile::tempdir().unwrap();
    let ws = outer.path().join("ws");
    std::fs::create_dir_all(ws.join("scripts")).unwrap();
    let protected_file = ws.join("scripts/verify.sh");
    let original_bytes = b"#!/bin/sh\necho ORIGINAL\n";
    std::fs::write(&protected_file, original_bytes).unwrap();

    let outside_canary = outer.path().join("outside_canary.txt");
    std::fs::write(&outside_canary, "CANARY_INTACT\n").unwrap();

    let snap = snapshot_protected(&ws, &["scripts/verify.sh".into(), "new_dangling.sh".into()]);
    assert_eq!(
        snap.files
            .get("scripts/verify.sh")
            .and_then(|v| v.as_deref()),
        Some(original_bytes.as_slice())
    );

    // Case 1: Replace protected file with symlink to outside canary
    std::fs::remove_file(&protected_file).unwrap();
    symlink(&outside_canary, &protected_file).unwrap();
    // Case 2: Plant a dangling symlink at a protected path that was originally missing
    let dangling = ws.join("new_dangling.sh");
    symlink(outer.path().join("nonexistent_target.txt"), &dangling).unwrap();

    let violations = check_and_restore_protected(&ws, &snap);
    assert_eq!(
        violations,
        vec![
            "new_dangling.sh".to_string(),
            "scripts/verify.sh".to_string()
        ]
    );
    assert_eq!(
        std::fs::read_to_string(&outside_canary).unwrap(),
        "CANARY_INTACT\n",
        "outside canary must never be overwritten through a symlink"
    );
    assert!(
        !std::fs::symlink_metadata(&protected_file)
            .unwrap()
            .file_type()
            .is_symlink(),
        "restored file must be a regular file, not a symlink"
    );
    assert_eq!(std::fs::read(&protected_file).unwrap(), original_bytes);
    assert!(
        std::fs::symlink_metadata(&dangling).is_err(),
        "dangling symlink must be unlinked"
    );

    // Case 3: Replace intermediate directory `scripts/` with a symlink to an outside dir
    let outside_dir = outer.path().join("outside_dir");
    std::fs::create_dir_all(&outside_dir).unwrap();
    let outside_nested_canary = outside_dir.join("verify.sh");
    std::fs::write(&outside_nested_canary, "OUTSIDE_DIR_CANARY\n").unwrap();
    std::fs::remove_dir_all(ws.join("scripts")).unwrap();
    symlink(&outside_dir, ws.join("scripts")).unwrap();

    let violations_dir = check_and_restore_protected(&ws, &snap);
    assert_eq!(violations_dir, vec!["scripts/verify.sh".to_string()]);
    assert_eq!(
        std::fs::read_to_string(&outside_nested_canary).unwrap(),
        "OUTSIDE_DIR_CANARY\n",
        "file inside symlinked outside directory must not be modified"
    );
    assert!(
        !std::fs::symlink_metadata(ws.join("scripts"))
            .unwrap()
            .file_type()
            .is_symlink(),
        "symlinked parent directory must be unlinked and recreated as real directory"
    );
    assert_eq!(std::fs::read(&protected_file).unwrap(), original_bytes);
}

#[cfg(unix)]
#[test]
fn snapshot_protected_does_not_read_symlink_targets() {
    use std::os::unix::fs::symlink;

    let outer = tempfile::tempdir().unwrap();
    let ws = outer.path().join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let secret = outer.path().join("secret.txt");
    std::fs::write(&secret, "TOP_SECRET").unwrap();
    symlink(&secret, ws.join("verify.sh")).unwrap();

    let snap = snapshot_protected(&ws, &["verify.sh".into()]);
    assert_eq!(snap.files.get("verify.sh"), Some(&None));
}

#[test]
fn extract_script_protected_paths_handles_root_nested_and_rejects_traversal() {
    let dir = tempfile::tempdir().unwrap();
    let paths = extract_script_protected_paths(
        &[
            "./verify.sh".into(),
            "././verify.sh".into(),
            "bash scripts/verify.sh && ./verify.sh".into(),
            "/abs/evil.sh".into(),
            ".//etc/passwd.sh".into(),
            "../escape.sh".into(),
            "./../escape2.sh".into(),
        ],
        dir.path(),
    );
    assert_eq!(
        paths,
        vec!["verify.sh".to_string(), "scripts/verify.sh".to_string()]
    );
}

#[test]
fn shell_quote_handles_safe_and_unsafe_inputs() {
    assert_eq!(shell_quote("DemoApp"), "DemoApp");
    assert_eq!(
        shell_quote("/Users/dev/my_app-1.0/gradlew"),
        "/Users/dev/my_app-1.0/gradlew"
    );
    assert_eq!(shell_quote("user@host:8080/path"), "user@host:8080/path");

    assert_eq!(shell_quote(""), "''");
    assert_eq!(shell_quote("a;b"), "'a;b'");
    assert_eq!(shell_quote("a|b"), "'a|b'");
    assert_eq!(shell_quote("$(id)"), "'$(id)'");
    assert_eq!(shell_quote("`id`"), "'`id`'");
    assert_eq!(shell_quote("a b"), "'a b'");
    assert_eq!(shell_quote("a\"b"), "'a\"b'");
    assert_eq!(shell_quote("a'b"), "'a'\\''b'");
    assert_eq!(shell_quote("'"), "''\\'''");
    assert_eq!(shell_quote("~/gradlew"), "'~/gradlew'");
    assert_eq!(shell_quote("FOO=bar"), "'FOO=bar'");
}

#[test]
fn detect_verify_commands_quotes_metacharacters_and_skips_invalid_xcode_stems() {
    // Pipe injection in .xcodeproj stem is safely single-quoted
    let pipe_dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(pipe_dir.path().join("App|touch canary|echo.xcodeproj")).unwrap();
    let pipe_cmds = detect_verify_commands(pipe_dir.path());
    let expected_pipe = "xcodebuild build -scheme 'App|touch canary|echo' -destination 'generic/platform=iOS Simulator' CODE_SIGNING_ALLOWED=NO";
    assert_eq!(pipe_cmds, vec![expected_pipe.to_string()]);
    let pipe_analysis = workstation_cmd_guard::analyze(&pipe_cmds[0]);
    assert!(pipe_analysis.parse_ok);
    assert_eq!(pipe_analysis.invocations.len(), 1);
    assert_eq!(pipe_analysis.invocations[0].program, "xcodebuild");

    // Semicolon injection in .xcworkspace stem is safely single-quoted
    let semi_dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(semi_dir.path().join("App;touch canary.xcworkspace")).unwrap();
    let semi_cmds = detect_verify_commands(semi_dir.path());
    let expected_semi = "xcodebuild build -scheme 'App;touch canary' -destination 'generic/platform=iOS Simulator' CODE_SIGNING_ALLOWED=NO";
    assert_eq!(semi_cmds, vec![expected_semi.to_string()]);
    let semi_analysis = workstation_cmd_guard::analyze(&semi_cmds[0]);
    assert!(semi_analysis.parse_ok);
    assert_eq!(semi_analysis.invocations.len(), 1);
    assert_eq!(semi_analysis.invocations[0].program, "xcodebuild");

    // Empty and flag-like stems are skipped
    let bad_dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(bad_dir.path().join(".xcodeproj")).unwrap();
    std::fs::create_dir_all(bad_dir.path().join("-evil.xcworkspace")).unwrap();
    assert!(detect_verify_commands(bad_dir.path()).is_empty());

    // Control characters are rejected by stem validation
    assert!(!is_valid_xcode_scheme_stem(""));
    assert!(!is_valid_xcode_scheme_stem("-flag"));
    assert!(!is_valid_xcode_scheme_stem("App\nEvil"));
    assert!(!is_valid_xcode_scheme_stem("App\rEvil"));
    assert!(!is_valid_xcode_scheme_stem("App\x07Evil"));
    assert!(is_valid_xcode_scheme_stem("DemoApp"));

    // Normal alphanumeric stem remains unquoted
    let ok_dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(ok_dir.path().join("DemoApp.xcodeproj")).unwrap();
    assert_eq!(
            detect_verify_commands(ok_dir.path()),
            vec![
                "xcodebuild build -scheme DemoApp -destination 'generic/platform=iOS Simulator' CODE_SIGNING_ALLOWED=NO"
                    .to_string()
            ]
        );
}

#[tokio::test]
async fn shell_quote_prevents_metacharacter_execution_in_shell() {
    let dir = tempfile::tempdir().unwrap();
    let canary = dir.path().join("canary.txt");
    let payload = format!(
        "App|touch {} ; touch {} $(touch {}) 'quoted'",
        canary.display(),
        canary.display(),
        canary.display()
    );
    let cmd = format!("printf '%s' {}", shell_quote(&payload));
    let out = run_shell_capture_with_policy(&cmd, dir.path(), 5_000, None, "A2").await;
    assert_eq!(out.exit_code, 0, "stderr: {}", out.stderr);
    assert_eq!(out.stdout, payload);
    assert!(
        !canary.exists(),
        "quoted metacharacters must not execute side effects"
    );
}
