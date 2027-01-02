use super::*;

pub(in crate::verify) fn resolve_shell_with<F>(exists: F) -> (&'static str, &'static str)
where
    F: Fn(&Path) -> bool,
{
    for &(shell, flag) in &[("/bin/zsh", "-lc"), ("/bin/bash", "-lc"), ("/bin/sh", "-c")] {
        if exists(Path::new(shell)) {
            return (shell, flag);
        }
    }
    ("/bin/sh", "-c")
}

pub(crate) fn resolve_shell() -> (&'static str, &'static str) {
    resolve_shell_with(|p| p.is_file())
}

pub(crate) async fn run_shell_capture(
    cmd_str: &str,
    cwd: &Path,
    timeout_ms: u64,
) -> CommandOutcome {
    run_shell_capture_with_cancel(cmd_str, cwd, timeout_ms, None).await
}

pub(crate) async fn run_shell_capture_with_cancel(
    cmd_str: &str,
    cwd: &Path,
    timeout_ms: u64,
    cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
) -> CommandOutcome {
    run_shell_capture_with_policy(cmd_str, cwd, timeout_ms, cancel, "A3").await
}

pub async fn run_shell_capture_with_policy(
    cmd_str: &str,
    cwd: &Path,
    timeout_ms: u64,
    cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    autonomy_profile: &str,
) -> CommandOutcome {
    use std::sync::atomic::Ordering;
    let started = std::time::Instant::now();
    let cwd_str = cwd.to_string_lossy();
    let (decision, analysis) = workstation_application::policy::evaluate_shell_with_analysis(
        cmd_str,
        &cwd_str,
        autonomy_profile,
    );
    let parse_blocked =
        !analysis.parse_ok && workstation_application::policy::autonomy_rank(autonomy_profile) < 3;
    if !decision.allowed_without_gate || parse_blocked {
        return CommandOutcome {
            command: cmd_str.to_string(),
            exit_code: 126,
            timed_out: false,
            cancelled: false,
            duration_ms: started.elapsed().as_millis() as i64,
            stdout: String::new(),
            stderr: format!(
                "blocked by shell policy (risk={}, profile={}, parse_ok={}): {}",
                decision.risk_class, autonomy_profile, analysis.parse_ok, decision.reason
            ),
        };
    }
    let (shell, flag) = resolve_shell();
    let mut cmd = Command::new(shell);
    cmd.arg(flag)
        .arg(cmd_str)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    {
        cmd.process_group(0);
    }
    cmd.env("GIT_TERMINAL_PROMPT", "0").env("GIT_PAGER", "cat");

    let child_res = cmd.spawn();
    let mut child = match child_res {
        Ok(c) => c,
        Err(e) => {
            return CommandOutcome {
                command: cmd_str.to_string(),
                exit_code: 127,
                timed_out: false,
                cancelled: false,
                duration_ms: started.elapsed().as_millis() as i64,
                stdout: String::new(),
                stderr: format!("spawn failed: {}", e),
            };
        }
    };
    let pgid = child.id().unwrap_or(0) as i32;
    let mut out = child.stdout.take().unwrap();
    let mut err = child.stderr.take().unwrap();
    let out_buf = std::sync::Arc::new(tokio::sync::Mutex::new(Vec::new()));
    let err_buf = std::sync::Arc::new(tokio::sync::Mutex::new(Vec::new()));

    let mut out_t = {
        let ob = out_buf.clone();
        tokio::spawn(async move {
            let mut tmp = [0u8; 16384];
            loop {
                match out.read(&mut tmp).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let mut v = ob.lock().await;
                        if v.len() < MAX_CAPTURE_BYTES {
                            let take = n.min(MAX_CAPTURE_BYTES - v.len());
                            v.extend_from_slice(&tmp[..take]);
                        }
                    }
                }
            }
        })
    };
    let mut err_t = {
        let eb = err_buf.clone();
        tokio::spawn(async move {
            let mut tmp = [0u8; 16384];
            loop {
                match err.read(&mut tmp).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let mut v = eb.lock().await;
                        if v.len() < MAX_CAPTURE_BYTES {
                            let take = n.min(MAX_CAPTURE_BYTES - v.len());
                            v.extend_from_slice(&tmp[..take]);
                        }
                    }
                }
            }
        })
    };

    let mut timed_out = false;
    let mut cancelled = false;
    let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms);
    let exit_code = loop {
        let is_cancel = cancel
            .as_ref()
            .map(|c| c.load(Ordering::SeqCst))
            .unwrap_or(false);
        if is_cancel {
            cancelled = true;
            #[cfg(unix)]
            if pgid > 0 {
                unsafe {
                    libc::kill(-pgid, libc::SIGKILL);
                }
            }
            let _ = child.kill().await;
            break -9;
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            timed_out = true;
            #[cfg(unix)]
            if pgid > 0 {
                unsafe {
                    libc::kill(-pgid, libc::SIGKILL);
                }
            }
            let _ = child.kill().await;
            break -9;
        }
        let remaining = deadline.saturating_duration_since(now);
        let wait_step = if cancel.is_some() {
            remaining.min(Duration::from_millis(10))
        } else {
            remaining
        };
        tokio::select! {
            res = child.wait() => {
                break match res {
                    Ok(st) => st.code().unwrap_or(-1) as i64,
                    Err(_) => -1,
                };
            }
            _ = tokio::time::sleep(wait_step) => {}
        }
    };
    let drain_timeout = if timed_out || cancelled {
        Duration::from_millis(100)
    } else {
        Duration::from_secs(2)
    };
    if tokio::time::timeout(drain_timeout, &mut out_t)
        .await
        .is_err()
    {
        out_t.abort();
    }
    if tokio::time::timeout(drain_timeout, &mut err_t)
        .await
        .is_err()
    {
        err_t.abort();
    }
    let stdout = String::from_utf8_lossy(&out_buf.lock().await).into_owned();
    let mut stderr = String::from_utf8_lossy(&err_buf.lock().await).into_owned();
    if cancelled {
        if !stderr.is_empty() {
            stderr.push('\n');
        }
        stderr.push_str("verification cancelled by user");
    }
    CommandOutcome {
        command: cmd_str.to_string(),
        exit_code,
        timed_out,
        cancelled,
        duration_ms: started.elapsed().as_millis() as i64,
        stdout,
        stderr,
    }
}

pub struct VerificationRunResult {
    pub status: String,
    pub tree_hash: String,
    pub protected_violations: Vec<String>,
    pub log_digest: Value,
    pub signature_hash: String,
    pub full_log: String,
    pub summary: String,
}

pub async fn execute_verification(
    commands: &[String],
    cwd: &Path,
    protected: &ProtectedSnapshot,
    timeout_ms: u64,
) -> VerificationRunResult {
    execute_verification_with_policy(commands, cwd, protected, timeout_ms, None, "A3").await
}

pub(crate) async fn execute_verification_with_policy(
    commands: &[String],
    cwd: &Path,
    protected: &ProtectedSnapshot,
    timeout_ms: u64,
    cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    autonomy_profile: &str,
) -> VerificationRunResult {
    let mut protected_violations = check_and_restore_protected_async(cwd, protected).await;
    let (tree_hash, _) = tree_hash_of(cwd).await;
    let cmds: Vec<String> = if commands.is_empty() {
        detect_verify_commands_async(cwd).await
    } else {
        commands.to_vec()
    };

    let mut all_logs = String::new();
    let mut all_pass = protected_violations.is_empty();
    let mut per_cmd = Vec::new();
    let mut first_failure_summary = String::new();
    let mut cancelled = false;
    let mut run_acc = LogDigestAccumulator::new(DigestLimits::default());

    for c in &cmds {
        if cancel
            .as_ref()
            .map(|f| f.load(std::sync::atomic::Ordering::SeqCst))
            .unwrap_or(false)
        {
            cancelled = true;
            break;
        }
        let r = run_shell_capture_with_policy(c, cwd, timeout_ms, cancel.clone(), autonomy_profile)
            .await;
        if r.cancelled {
            cancelled = true;
        }
        let passed = r.exit_code == 0 && !r.timed_out && !r.cancelled;
        if !passed {
            all_pass = false;
        }
        let header = format!(
            "=== COMMAND: {} (exit={}, timeout={}) ===\n",
            c, r.exit_code, r.timed_out
        );
        let mut cmd_acc = LogDigestAccumulator::new(DigestLimits::default());
        {
            let reader = BufReader::new(std::io::Read::chain(
                std::io::Read::chain(
                    std::io::Read::chain(
                        std::io::Read::chain(
                            Cursor::new(header.as_bytes()),
                            Cursor::new(r.stdout.as_bytes()),
                        ),
                        Cursor::new(b"\n".as_slice()),
                    ),
                    Cursor::new(r.stderr.as_bytes()),
                ),
                Cursor::new(b"\n".as_slice()),
            ));
            cmd_acc.feed_reader(reader);
        }
        let cmd_summary = cmd_acc.summary();
        run_acc.merge(cmd_acc);
        if !passed && !r.cancelled && first_failure_summary.is_empty() {
            first_failure_summary = format!(
                "验收命令 `{}` 失败(exit={}, timeout={}): {}",
                c, r.exit_code, r.timed_out, cmd_summary
            );
        }
        all_logs.push_str(&header);
        all_logs.push_str(&r.stdout);
        all_logs.push('\n');
        all_logs.push_str(&r.stderr);
        all_logs.push('\n');
        per_cmd.push(json!({ "command": c, "exitCode": r.exit_code, "timedOut": r.timed_out, "durationMs": r.duration_ms, "passed": passed, "summary": cmd_summary }));
        if cancelled {
            break;
        }
    }

    for v in check_and_restore_protected_async(cwd, protected).await {
        if !protected_violations.contains(&v) {
            protected_violations.push(v);
        }
    }
    protected_violations.sort();
    if !protected_violations.is_empty() {
        all_pass = false;
    }

    if cancelled {
        return VerificationRunResult {
            status: "cancelled".into(),
            tree_hash,
            protected_violations,
            log_digest: json!({ "summary": "验收已取消", "perCommand": per_cmd }),
            signature_hash: "cancelled".into(),
            full_log: all_logs,
            summary: "验收已被用户取消".into(),
        };
    }

    if cmds.is_empty() {
        return VerificationRunResult {
            status: if all_pass {
                "none_configured".into()
            } else {
                "failed".into()
            },
            tree_hash,
            protected_violations,
            log_digest: json!({ "summary": "未配置独立验收命令", "signatureHash": "none" }),
            signature_hash: "none".into(),
            full_log: String::new(),
            summary: if all_pass {
                "未配置独立验收命令（需要人工补充验收命令或显式确认接受未验证交付）".into()
            } else {
                "检测到受保护文件被修改，已自动还原".into()
            },
        };
    }

    let d = run_acc.finalize();
    let mut fail_tail_for_sig = String::new();
    for line in all_logs
        .lines()
        .rev()
        .take(12)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        if line.contains("AssertionError")
            || line.contains("Error")
            || line.contains("FAIL")
            || line.contains("expected")
            || line.contains("got")
        {
            fail_tail_for_sig.push_str(line);
            fail_tail_for_sig.push('\n');
        }
    }
    if fail_tail_for_sig.is_empty() {
        for l in d.tail.iter() {
            fail_tail_for_sig.push_str(l);
            fail_tail_for_sig.push('\n');
        }
    }
    let signature_hash = if all_pass {
        String::new()
    } else if !protected_violations.is_empty() {
        crate::types::sha256_hex(
            format!("protected-violation:{}", protected_violations.join(",")).as_bytes(),
        )
    } else {
        crate::types::sha256_hex(
            format!("{}{}", signature_cmd_anchor(&cmds), fail_tail_for_sig).as_bytes(),
        )
    };
    let mut d_json = serde_json::to_value(&d).unwrap_or(json!({}));
    if let Some(obj) = d_json.as_object_mut() {
        obj.insert(
            "summary".into(),
            Value::String(if !protected_violations.is_empty() {
                format!(
                    "检测到受保护文件被修改并已还原: {}",
                    protected_violations.join(", ")
                )
            } else if first_failure_summary.is_empty() {
                d.summary.clone()
            } else {
                first_failure_summary.clone()
            }),
        );
        obj.insert(
            "perCommand".into(),
            serde_json::to_value(&per_cmd).unwrap_or(Value::Null),
        );
    }
    let summary = if !protected_violations.is_empty() {
        format!(
            "检测到受保护文件被修改，已自动还原: {}",
            protected_violations.join(", ")
        )
    } else if all_pass {
        format!("{} 条独立验收命令全部通过", cmds.len())
    } else {
        first_failure_summary
    };

    VerificationRunResult {
        status: if all_pass {
            "passed".into()
        } else {
            "failed".into()
        },
        tree_hash,
        protected_violations,
        log_digest: d_json,
        signature_hash,
        full_log: all_logs,
        summary,
    }
}

pub(crate) async fn write_artifact_async(
    artifacts_dir: &Path,
    task_id: &str,
    name: &str,
    content: &str,
) -> Option<String> {
    let dir = artifacts_dir.join(task_id);
    tokio::fs::create_dir_all(&dir).await.ok()?;
    let path: PathBuf = dir.join(name);
    tokio::fs::write(&path, content.as_bytes()).await.ok()?;
    Some(path.to_string_lossy().into_owned())
}

fn signature_cmd_anchor(cmds: &[String]) -> String {
    cmds.join(" && ")
}
