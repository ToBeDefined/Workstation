use super::*;
use std::time::Duration;
use tokio::io::{AsyncWriteExt, duplex};

fn make_chunk_frames(chunk_id: &str, payload: &Value, parts: usize) -> Vec<Value> {
    let raw = serde_json::to_vec(payload).expect("serialize payload");
    let chunk_size = raw.len().div_ceil(parts);
    let mut frames = Vec::new();
    for (idx, slice) in raw.chunks(chunk_size).enumerate() {
        let data = base64::engine::general_purpose::STANDARD.encode(slice);
        frames.push(json!({
            "type": "rpc_chunk",
            "chunkId": chunk_id,
            "index": idx,
            "count": parts,
            "byteLength": raw.len(),
            "data": data,
        }));
    }
    frames
}

async fn read_json_line<R: AsyncBufRead + Unpin>(reader: &mut R) -> Value {
    let mut line = String::new();
    let n = tokio::time::timeout(Duration::from_secs(5), reader.read_line(&mut line))
        .await
        .expect("read_line timed out")
        .expect("read_line failed");
    assert!(n > 0, "unexpected EOF while waiting for JSON line");
    serde_json::from_str(&line).expect("valid JSON line")
}

async fn write_json_line<W: AsyncWrite + Unpin>(writer: &mut W, value: &Value) {
    let mut bytes = serde_json::to_vec(value).expect("serialize JSON");
    bytes.push(b'\n');
    writer.write_all(&bytes).await.expect("write JSON line");
    writer.flush().await.expect("flush JSON line");
}

async fn next_event(rx: &mut mpsc::UnboundedReceiver<AgentEvent>) -> AgentEvent {
    tokio::time::timeout(Duration::from_secs(5), rx.recv())
        .await
        .expect("event recv timed out")
        .expect("event channel closed unexpectedly")
}

#[test]
fn chunk_reassembler_valid_multi_chunk_and_non_chunk_passthrough() {
    let mut reasm = ChunkReassembler::new();

    // Non-chunk passes through directly
    let plain = json!({ "type": "message_update", "delta": "hi" });
    assert_eq!(reasm.push(&plain), Some(plain.clone()));

    // Valid 3-chunk reassembly
    let payload =
        json!({ "type": "response", "id": "r1", "data": { "text": "hello world from chunks" } });
    let frames = make_chunk_frames("c1", &payload, 3);
    assert_eq!(frames.len(), 3);
    assert_eq!(reasm.push(&frames[0]), None);
    assert_eq!(reasm.push(&frames[1]), None);
    assert_eq!(reasm.push(&frames[2]), Some(payload));
}

#[test]
fn chunk_reassembler_rejects_out_of_order_bounds_and_resets_cleanly() {
    let mut reasm = ChunkReassembler::new();
    let payload = json!({ "type": "event", "n": 42 });
    let frames = make_chunk_frames("c_ord", &payload, 2);

    // Out-of-order: index 1 before index 0
    assert_eq!(reasm.push(&frames[1]), None);
    // Valid sequence after reset works
    assert_eq!(reasm.push(&frames[0]), None);
    assert_eq!(reasm.push(&frames[1]), Some(payload.clone()));

    // Out-of-order mid-sequence (0 then 2 of 3)
    let frames3 = make_chunk_frames("c_mid", &payload, 3);
    assert_eq!(reasm.push(&frames3[0]), None);
    assert_eq!(reasm.push(&frames3[2]), None);

    // Mismatched chunkId mid-sequence resets state
    let other = make_chunk_frames("c_other", &payload, 2);
    assert_eq!(reasm.push(&frames[0]), None);
    assert_eq!(reasm.push(&other[1]), None);

    // Count bounds: < 2 and > 512 rejected
    let count_one = json!({
        "type": "rpc_chunk", "chunkId": "b1", "index": 0, "count": 1, "byteLength": 2, "data": "e30="
    });
    assert_eq!(reasm.push(&count_one), None);
    let count_too_big = json!({
        "type": "rpc_chunk", "chunkId": "b2", "index": 0, "count": 513, "byteLength": 2, "data": "e30="
    });
    assert_eq!(reasm.push(&count_too_big), None);

    // Byte-length bound: > 64 MiB rejected
    let bytes_too_big = json!({
        "type": "rpc_chunk",
        "chunkId": "b3",
        "index": 0,
        "count": 2,
        "byteLength": (64 * 1024 * 1024) + 1,
        "data": "e30="
    });
    assert_eq!(reasm.push(&bytes_too_big), None);

    // Non-chunk mid-sequence resets partial chunk and passes through
    assert_eq!(reasm.push(&frames[0]), None);
    let ping = json!({ "type": "ping" });
    assert_eq!(reasm.push(&ping), Some(ping));
    // Stale chunk 1 after reset is rejected
    assert_eq!(reasm.push(&frames[1]), None);

    // Fresh sequence still succeeds after all rejections/resets
    assert_eq!(reasm.push(&other[0]), None);
    assert_eq!(reasm.push(&other[1]), Some(payload));
}

#[test]
fn extract_assistant_text_handles_string_array_and_usage_variants() {
    let m1 = json!({
        "content": "hello",
        "usage": { "totalTokens": 123 }
    });
    assert_eq!(extract_assistant_text(&m1), ("hello".into(), 123));

    let m2 = json!({
        "content": [
            { "type": "thinking", "text": "ignored" },
            { "type": "text", "text": "part1 " },
            { "type": "text", "text": "part2" }
        ],
        "usageTokens": { "total_tokens": 456 }
    });
    assert_eq!(extract_assistant_text(&m2), ("part1 part2".into(), 456));

    let m3 = json!({});
    assert_eq!(extract_assistant_text(&m3), ("".into(), 0));
}

#[test]
fn validate_driver_binary_with_enforces_allowlists_and_rejects_bad_inputs() {
    // Null byte and empty command always rejected, even when allow_custom_binary is true
    let err =
        validate_driver_binary_with("omp-rpc", Some("omp\0evil"), None, true, &[]).unwrap_err();
    assert_eq!(
        err.reason_code.as_deref(),
        Some("driver_binary_not_allowed")
    );
    let err = validate_driver_binary_with("omp-rpc", Some("   "), None, true, &[]).unwrap_err();
    assert_eq!(err.code, "INVALID_INPUT");

    // Custom binary bypass
    assert!(
        validate_driver_binary_with("custom-kind", Some("/tmp/my-agent --flag"), None, true, &[])
            .is_ok()
    );

    // omp-rpc allowlist rules
    assert!(validate_driver_binary_with("omp-rpc", None, None, false, &[]).is_ok());
    assert!(validate_driver_binary_with("omp-rpc", Some("omp"), None, false, &[]).is_ok());
    assert!(
        validate_driver_binary_with(
            "omp-rpc",
            Some("/opt/tern/omp"),
            Some("/opt/tern/omp"),
            false,
            &[]
        )
        .is_ok()
    );
    let err = validate_driver_binary_with("omp-rpc", Some("/tmp/evil-omp"), None, false, &[])
        .unwrap_err();
    assert_eq!(
        err.reason_code.as_deref(),
        Some("driver_binary_not_allowed")
    );

    // Non-allowlisted driver kinds
    let err = validate_driver_binary_with("shell-exec", None, None, false, &[]).unwrap_err();
    assert_eq!(err.reason_code.as_deref(), Some("driver_kind_not_allowed"));
    let err = validate_driver_binary_with("acp-v99", None, None, false, &[]).unwrap_err();
    assert_eq!(err.reason_code.as_deref(), Some("driver_kind_not_allowed"));

    // Builtin ACP binaries
    for bin in ALLOWED_ACP_BINARIES {
        assert!(validate_driver_binary_with("acp-v1", Some(bin), None, false, &[]).is_ok());
    }
    assert!(validate_driver_binary_with("acp", None, None, false, &[]).is_ok());

    // Path to builtin ACP binary rejected unless explicitly in extra allowlist
    let err = validate_driver_binary_with(
        "acp-v1",
        Some("/usr/local/bin/claude-code-acp"),
        None,
        false,
        &[],
    )
    .unwrap_err();
    assert_eq!(
        err.reason_code.as_deref(),
        Some("driver_binary_not_allowed")
    );

    // Extra allowlist entry permits exact match (including full path)
    assert!(
        validate_driver_binary_with(
            "acp-v1",
            Some("/opt/custom/my-acp"),
            None,
            false,
            &[" /opt/custom/my-acp ", "other-acp"],
        )
        .is_ok()
    );

    // Custom arguments rejected for non-local ACP sessions
    let err = validate_driver_binary_with(
        "acp-v1",
        Some("claude-code-acp --dangerously-skip-permissions"),
        None,
        false,
        &[],
    )
    .unwrap_err();
    assert_eq!(
        err.reason_code.as_deref(),
        Some("driver_binary_not_allowed")
    );
}

#[test]
fn sanitize_env_from_strips_pi_and_omp_prefixes_and_appends_defaults_and_extra() {
    let base = vec![
        ("PATH", "/usr/bin"),
        ("HOME", "/home/tester"),
        ("PI_API_KEY", "secret1"),
        ("OMP_SESSION_TOKEN", "secret2"),
        ("KEEP_PI_INSIDE", "ok"),
    ];
    let mut extra = HashMap::new();
    extra.insert("CUSTOM_VAR".to_string(), "42".to_string());

    let sanitized = sanitize_env_from(base, &extra);
    let map: HashMap<String, String> = sanitized.into_iter().collect();

    assert_eq!(map.get("PATH").map(String::as_str), Some("/usr/bin"));
    assert_eq!(map.get("HOME").map(String::as_str), Some("/home/tester"));
    assert_eq!(map.get("KEEP_PI_INSIDE").map(String::as_str), Some("ok"));
    assert!(!map.contains_key("PI_API_KEY"));
    assert!(!map.contains_key("OMP_SESSION_TOKEN"));
    assert_eq!(
        map.get("GIT_TERMINAL_PROMPT").map(String::as_str),
        Some("0")
    );
    assert_eq!(map.get("GIT_PAGER").map(String::as_str), Some("cat"));
    assert_eq!(map.get("CUSTOM_VAR").map(String::as_str), Some("42"));
}

#[test]
fn resolve_omp_bin_with_follows_explicit_tern_and_path_fallback_order() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();

    // Create explicit binary
    let explicit_bin = root.join("custom-omp");
    std::fs::write(&explicit_bin, "#!/bin/sh\n").unwrap();

    // Create PATH directory with omp and named-omp
    let path_dir = root.join("bin");
    std::fs::create_dir_all(&path_dir).unwrap();
    let path_omp = path_dir.join("omp");
    let path_named = path_dir.join("my-omp");
    std::fs::write(&path_omp, "#!/bin/sh\n").unwrap();
    std::fs::write(&path_named, "#!/bin/sh\n").unwrap();

    // Create Tern managed binary under fake HOME
    let home_dir = root.join("home");
    let tern_omp = home_dir.join("Library/Application Support/Tern/omp/bin/omp");
    std::fs::create_dir_all(tern_omp.parent().unwrap()).unwrap();
    std::fs::write(&tern_omp, "#!/bin/sh\n").unwrap();

    let path_str = path_dir.to_string_lossy().into_owned();

    // 1. Explicit full path wins
    let resolved = resolve_omp_bin_with(
        Some(explicit_bin.to_str().unwrap()),
        Some(&home_dir),
        Some(&path_str),
    )
    .unwrap();
    assert_eq!(resolved, explicit_bin.to_string_lossy());

    // 2. Explicit bare name resolves via PATH
    let resolved = resolve_omp_bin_with(Some("my-omp"), Some(&home_dir), Some(&path_str)).unwrap();
    assert_eq!(resolved, path_named.to_string_lossy());

    // 3. Explicit missing binary errors (does not fall back to Tern or PATH omp)
    let err =
        resolve_omp_bin_with(Some("missing-omp"), Some(&home_dir), Some(&path_str)).unwrap_err();
    assert_eq!(err.code, "INFRA_ERROR");
    assert_eq!(err.reason_code.as_deref(), Some("omp_binary_not_found"));

    // 4. No explicit: Tern managed path preferred over PATH
    let resolved = resolve_omp_bin_with(None, Some(&home_dir), Some(&path_str)).unwrap();
    assert_eq!(resolved, tern_omp.to_string_lossy());

    // 5. No Tern managed path: falls back to PATH/omp
    let empty_home = root.join("empty-home");
    let resolved = resolve_omp_bin_with(None, Some(&empty_home), Some(&path_str)).unwrap();
    assert_eq!(resolved, path_omp.to_string_lossy());

    // 6. Neither exists: returns omp_binary_not_found
    let err =
        resolve_omp_bin_with(None, Some(&empty_home), Some("/nonexistent-dir-xyz")).unwrap_err();
    assert_eq!(err.code, "INFRA_ERROR");
    assert_eq!(err.reason_code.as_deref(), Some("omp_binary_not_found"));
}

#[test]
fn stderr_tail_buffer_multibyte_utf8_over_16kib_never_panics() {
    let mut buf = TailBuffer::new(STDERR_TAIL_MAX_BYTES);
    let cjk_line = "错误诊断信息：工具执行失败，正在重试🚀🔥\n";
    let repeats = (STDERR_TAIL_MAX_BYTES * 2 / cjk_line.len()) + 5;
    for _ in 0..repeats {
        buf.push_str(cjk_line);
    }
    let tail = buf.to_tail_string();
    assert!(tail.len() >= STDERR_TAIL_MAX_BYTES);
    assert!(tail.len() <= STDERR_TAIL_MAX_BYTES + 4);
    assert!(std::str::from_utf8(tail.as_bytes()).is_ok());
    assert!(tail.ends_with(cjk_line));
}

#[tokio::test]
async fn spawn_stderr_tail_reader_handles_multibyte_utf8_stream_over_16kib() {
    let (mut writer, reader) = duplex(8192);
    let tail = spawn_stderr_tail_reader(reader);

    let chunk = "日本語テスト🎉マルチバイト出力ライン\n";
    let repeats = (STDERR_TAIL_MAX_BYTES / chunk.len()) + 20;
    for _ in 0..repeats {
        writer.write_all(chunk.as_bytes()).await.unwrap();
    }
    writer
        .write_all("FINAL_TAIL_MARKER✅\n".as_bytes())
        .await
        .unwrap();
    writer.shutdown().await.unwrap();
    drop(writer);

    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if tail
                .lock()
                .await
                .as_tail()
                .ends_with("FINAL_TAIL_MARKER✅\n")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("stderr tail reader did not finish");

    let captured = tail.lock().await.to_tail_string();
    assert!(captured.len() >= STDERR_TAIL_MAX_BYTES);
    assert!(captured.len() <= STDERR_TAIL_MAX_BYTES + 4);
    assert!(captured.ends_with("FINAL_TAIL_MARKER✅\n"));
}

#[tokio::test]
async fn omp_handshake_prompt_ack_session_settled_and_eof_exit() {
    let (client_to_agent, agent_in) = duplex(64 * 1024);
    let (mut agent_out, agent_to_client) = duplex(64 * 1024);

    let mut stderr_buf = TailBuffer::new(STDERR_TAIL_MAX_BYTES);
    stderr_buf.push_str("omp diagnostic tail");
    let stderr_tail = Arc::new(Mutex::new(stderr_buf));
    let (exit_tx, exit_rx) = oneshot::channel::<i64>();
    let (close_tx, close_rx) = oneshot::channel::<()>();

    let agent_task = tokio::spawn(async move {
        let mut in_reader = BufReader::new(agent_in);

        // 1. Send ready frame
        write_json_line(&mut agent_out, &json!({ "type": "ready" })).await;

        // 2. Receive negotiate_protocol(2)
        let neg = read_json_line(&mut in_reader).await;
        assert_eq!(neg["type"], "negotiate_protocol");
        assert_eq!(neg["protocolVersion"], 2);
        let neg_id = neg["id"].as_str().unwrap().to_string();

        // Send an early frame before negotiate response to verify early buffering
        write_json_line(
            &mut agent_out,
            &json!({
                "type": "message_update",
                "assistantMessageEvent": { "type": "text_delta", "delta": "early-hello" }
            }),
        )
        .await;

        // Reply to negotiate_protocol
        write_json_line(
            &mut agent_out,
            &json!({
                "type": "response",
                "id": neg_id,
                "success": true,
                "data": { "protocolVersion": 2 }
            }),
        )
        .await;

        // 3. Receive prompt #1 and reply with agentInvoked: false
        let p1 = read_json_line(&mut in_reader).await;
        assert_eq!(p1["type"], "prompt");
        assert_eq!(p1["id"], "p1");
        write_json_line(
            &mut agent_out,
            &json!({
                "type": "response",
                "id": "p1",
                "success": true,
                "data": { "agentInvoked": false }
            }),
        )
        .await;

        // 4. Receive prompt #2, ack normally, emit prompt_result + session_settled
        let p2 = read_json_line(&mut in_reader).await;
        assert_eq!(p2["type"], "prompt");
        assert_eq!(p2["id"], "p2");
        write_json_line(
            &mut agent_out,
            &json!({
                "type": "response",
                "id": "p2",
                "success": true,
                "data": { "agentInvoked": true }
            }),
        )
        .await;
        write_json_line(
            &mut agent_out,
            &json!({
                "type": "prompt_result",
                "id": "p2",
                "status": "completed",
                "sessionSettled": false
            }),
        )
        .await;
        write_json_line(&mut agent_out, &json!({ "type": "session_settled" })).await;

        // 5. Expect get_state RPC triggered by session_settled
        let gs = read_json_line(&mut in_reader).await;
        assert_eq!(gs["type"], "get_state");
        let gs_id = gs["id"].as_str().unwrap().to_string();
        write_json_line(
            &mut agent_out,
            &json!({
                "type": "response",
                "id": gs_id,
                "success": true,
                "data": {
                    "isSettled": true,
                    "hasPendingAsyncWork": false,
                    "isStreaming": false,
                    "isCompacting": false,
                    "queuedMessageCount": 0
                }
            }),
        )
        .await;

        // 6. Wait for test to observe TurnSettled, then close stdout to simulate EOF
        let _ = close_rx.await;
        drop(agent_out);
        let _ = exit_tx.send(42);
    });

    let mut handle = start_omp_on_streams(
        BufReader::new(agent_to_client),
        client_to_agent,
        stderr_tail,
        "omp-thread-1".into(),
        0,
        async move { exit_rx.await.unwrap_or(-1) },
    )
    .await
    .expect("OMP handshake should succeed");

    assert_eq!(handle.thread_id, "omp-thread-1");
    assert_eq!(handle.driver_kind, "omp-rpc");

    // Early frame delivered first
    match next_event(&mut handle.events).await {
        AgentEvent::TextDelta(t) => assert_eq!(t, "early-hello"),
        other => panic!("expected early TextDelta, got {:?}", other),
    }

    // Prompt #1 with agentInvoked: false immediately emits TurnSettled
    let ack1 = handle.prompt("p1", "/help").await.expect("prompt 1 ack");
    assert_eq!(ack1["data"]["agentInvoked"], false);
    match next_event(&mut handle.events).await {
        AgentEvent::TurnSettled {
            status,
            error,
            prompt_id,
        } => {
            assert_eq!(status, "completed");
            assert_eq!(error, None);
            assert_eq!(prompt_id.as_deref(), Some("p1"));
        }
        other => panic!("expected TurnSettled for p1, got {:?}", other),
    }

    // Prompt #2 settles after session_settled + get_state confirmation
    let ack2 = handle.prompt("p2", "do work").await.expect("prompt 2 ack");
    assert_eq!(ack2["data"]["agentInvoked"], true);
    match next_event(&mut handle.events).await {
        AgentEvent::TurnSettled {
            status,
            error,
            prompt_id,
        } => {
            assert_eq!(status, "completed");
            assert_eq!(error, None);
            assert_eq!(prompt_id, None);
        }
        other => panic!(
            "expected TurnSettled after session_settled, got {:?}",
            other
        ),
    }

    // EOF triggers wait_exit hook and emits Exited with code & stderr_tail
    let _ = close_tx.send(());
    match next_event(&mut handle.events).await {
        AgentEvent::Exited { code, stderr_tail } => {
            assert_eq!(code, 42);
            assert_eq!(stderr_tail, "omp diagnostic tail");
        }
        other => panic!("expected Exited event, got {:?}", other),
    }

    agent_task.await.unwrap();
}

#[tokio::test]
async fn omp_handshake_rejects_unsupported_protocol_version() {
    let (client_to_agent, agent_in) = duplex(16 * 1024);
    let (mut agent_out, agent_to_client) = duplex(16 * 1024);

    let agent_task = tokio::spawn(async move {
        let mut in_reader = BufReader::new(agent_in);
        write_json_line(&mut agent_out, &json!({ "type": "ready" })).await;
        let neg = read_json_line(&mut in_reader).await;
        let neg_id = neg["id"].as_str().unwrap().to_string();
        write_json_line(
            &mut agent_out,
            &json!({
                "type": "response",
                "id": neg_id,
                "success": true,
                "data": { "protocolVersion": 1 }
            }),
        )
        .await;
    });

    let err = match start_omp_on_streams(
        BufReader::new(agent_to_client),
        client_to_agent,
        Arc::new(Mutex::new(TailBuffer::new(STDERR_TAIL_MAX_BYTES))),
        "omp-thread-bad".into(),
        0,
        async { 0 },
    )
    .await
    {
        Ok(_) => panic!("expected protocolVersion 1 to be rejected"),
        Err(e) => e,
    };
    assert_eq!(err.code, "UNSUPPORTED_CAPABILITY");
    assert_eq!(err.reason_code.as_deref(), Some("protocol_v2_rejected"));

    agent_task.await.unwrap();
}

#[tokio::test]
async fn acp_initialize_session_load_fallback_updates_fs_permission_and_unknown_method() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let workspace_dir = tmp.path().join("workspace");
    let outside_dir = tmp.path().join("outside");
    std::fs::create_dir_all(&workspace_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();

    let in_ws_file = workspace_dir.join("hello.txt");
    let out_ws_file = outside_dir.join("secret.txt");
    std::fs::write(&in_ws_file, "workspace file content").unwrap();
    std::fs::write(&out_ws_file, "outside secret").unwrap();

    let in_ws_path = in_ws_file.to_string_lossy().into_owned();
    let out_ws_path = out_ws_file.to_string_lossy().into_owned();

    let (client_to_agent, agent_in) = duplex(64 * 1024);
    let (mut agent_out, agent_to_client) = duplex(64 * 1024);
    let mut stderr_buf = TailBuffer::new(STDERR_TAIL_MAX_BYTES);
    stderr_buf.push_str("acp stderr");
    let stderr_tail = Arc::new(Mutex::new(stderr_buf));

    let agent_task = tokio::spawn(async move {
        let mut in_reader = BufReader::new(agent_in);

        // 1. initialize
        let init = read_json_line(&mut in_reader).await;
        assert_eq!(init["method"], "initialize");
        write_json_line(
            &mut agent_out,
            &json!({ "jsonrpc": "2.0", "id": init["id"], "result": { "protocolVersion": 1 } }),
        )
        .await;

        // 2. session/load -> respond with error to trigger fallback to session/new
        let load = read_json_line(&mut in_reader).await;
        assert_eq!(load["method"], "session/load");
        assert_eq!(load["params"]["sessionId"], "stale-session-id");
        write_json_line(
            &mut agent_out,
            &json!({
                "jsonrpc": "2.0",
                "id": load["id"],
                "error": { "code": -32000, "message": "session not found" }
            }),
        )
        .await;

        // 3. session/new fallback
        let new_s = read_json_line(&mut in_reader).await;
        assert_eq!(new_s["method"], "session/new");
        write_json_line(
            &mut agent_out,
            &json!({
                "jsonrpc": "2.0",
                "id": new_s["id"],
                "result": { "sessionId": "fresh-acp-sess-1" }
            }),
        )
        .await;

        // 4. Emit session/update events
        write_json_line(
            &mut agent_out,
            &json!({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": { "update": { "sessionUpdate": "agent_message_chunk", "content": { "text": "hello " } } }
            }),
        )
        .await;
        write_json_line(
            &mut agent_out,
            &json!({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": { "update": { "sessionUpdate": "agent_thought_chunk", "content": { "text": "pondering" } } }
            }),
        )
        .await;
        write_json_line(
            &mut agent_out,
            &json!({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": { "update": { "sessionUpdate": "tool_call", "toolCallId": "tc1", "title": "read_file", "rawInput": { "path": "a.rs" } } }
            }),
        )
        .await;
        write_json_line(
            &mut agent_out,
            &json!({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": { "update": { "sessionUpdate": "tool_call_update", "toolCallId": "tc1", "title": "read_file", "status": "completed", "content": "ok" } }
            }),
        )
        .await;
        write_json_line(
            &mut agent_out,
            &json!({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": { "update": { "sessionUpdate": "plan", "entries": [{ "content": "step 1", "status": "in_progress" }] } }
            }),
        )
        .await;

        // 5. fs/read_text_file inside workspace -> succeeds
        write_json_line(
            &mut agent_out,
            &json!({
                "jsonrpc": "2.0",
                "id": 10,
                "method": "fs/read_text_file",
                "params": { "path": in_ws_path }
            }),
        )
        .await;
        let fs_ok = read_json_line(&mut in_reader).await;
        assert_eq!(fs_ok["id"], 10);
        assert_eq!(fs_ok["result"]["content"], "workspace file content");

        // 6. fs/read_text_file outside workspace -> -32001 error
        write_json_line(
            &mut agent_out,
            &json!({
                "jsonrpc": "2.0",
                "id": 11,
                "method": "fs/read_text_file",
                "params": { "path": out_ws_path }
            }),
        )
        .await;
        let fs_err = read_json_line(&mut in_reader).await;
        assert_eq!(fs_err["id"], 11);
        assert_eq!(fs_err["error"]["code"], -32001);

        // 7. session/request_permission -> expect reply_acp back
        write_json_line(
            &mut agent_out,
            &json!({
                "jsonrpc": "2.0",
                "id": "perm-1",
                "method": "session/request_permission",
                "params": { "tool": "bash" }
            }),
        )
        .await;
        let perm_reply = read_json_line(&mut in_reader).await;
        assert_eq!(perm_reply["id"], "perm-1");
        assert_eq!(perm_reply["result"]["outcome"], "approved");

        // 8. Unknown method with id -> -32601 error
        write_json_line(
            &mut agent_out,
            &json!({
                "jsonrpc": "2.0",
                "id": 99,
                "method": "custom/unsupported_method",
                "params": {}
            }),
        )
        .await;
        let unk_err = read_json_line(&mut in_reader).await;
        assert_eq!(unk_err["id"], 99);
        assert_eq!(unk_err["error"]["code"], -32601);

        // 9. Receive session/prompt and settle turn
        let prompt_req = read_json_line(&mut in_reader).await;
        assert_eq!(prompt_req["method"], "session/prompt");
        write_json_line(
            &mut agent_out,
            &json!({
                "jsonrpc": "2.0",
                "id": prompt_req["id"],
                "result": { "stopReason": "end_turn" }
            }),
        )
        .await;

        // 10. Close stream -> EOF
        drop(agent_out);
    });

    let mut handle = start_acp_on_streams(
        BufReader::new(agent_to_client),
        client_to_agent,
        stderr_tail,
        AcpStartConfig {
            cwd: workspace_dir.to_string_lossy().into_owned(),
            resume_thread_id: Some("stale-session-id".into()),
            driver_kind: "acp-v1".into(),
            model: None,
            thinking_level: None,
            pgid: 0,
            mcp_servers: Vec::new(),
        },
    )
    .await
    .expect("ACP initialize + fallback should succeed");

    assert_eq!(handle.thread_id, "fresh-acp-sess-1");
    assert_eq!(handle.driver_kind, "acp-v1");

    // Verify session/update events in order
    match next_event(&mut handle.events).await {
        AgentEvent::TextDelta(t) => assert_eq!(t, "hello "),
        other => panic!("expected TextDelta, got {:?}", other),
    }
    match next_event(&mut handle.events).await {
        AgentEvent::ThoughtDelta(t) => assert_eq!(t, "pondering"),
        other => panic!("expected ThoughtDelta, got {:?}", other),
    }
    match next_event(&mut handle.events).await {
        AgentEvent::ToolStart { id, name, args } => {
            assert_eq!(id, "tc1");
            assert_eq!(name, "read_file");
            assert_eq!(args["path"], "a.rs");
        }
        other => panic!("expected ToolStart, got {:?}", other),
    }
    match next_event(&mut handle.events).await {
        AgentEvent::ToolEnd {
            id,
            name,
            is_error,
            preview,
        } => {
            assert_eq!(id, "tc1");
            assert_eq!(name, "read_file");
            assert!(!is_error);
            assert_eq!(preview, "ok");
        }
        other => panic!("expected ToolEnd, got {:?}", other),
    }
    match next_event(&mut handle.events).await {
        AgentEvent::PlanUpdated { items } => {
            assert_eq!(items[0]["content"], "step 1");
        }
        other => panic!("expected PlanUpdated, got {:?}", other),
    }

    // Verify permission UiRequest and send reply_acp
    match next_event(&mut handle.events).await {
        AgentEvent::UiRequest { method, params, .. } => {
            assert_eq!(method, "acp_permission");
            assert_eq!(params["rawId"], "perm-1");
            assert_eq!(params["acp"]["tool"], "bash");
            handle.reply_acp(params["rawId"].clone(), json!({ "outcome": "approved" }));
        }
        other => panic!("expected UiRequest for permission, got {:?}", other),
    }

    // Verify steer returns Ok(false) on ACP v1
    assert!(!handle.steer("mid-turn steer").await.expect("steer result"));

    // Verify prompt accepted and settled
    let ack = handle
        .prompt("unused", "run task")
        .await
        .expect("prompt ack");
    assert_eq!(ack["accepted"], true);
    match next_event(&mut handle.events).await {
        AgentEvent::TurnSettled { status, error, .. } => {
            assert_eq!(status, "end_turn");
            assert_eq!(error, None);
        }
        other => panic!("expected TurnSettled, got {:?}", other),
    }

    // Verify EOF Exited event
    match next_event(&mut handle.events).await {
        AgentEvent::Exited { code, stderr_tail } => {
            assert_eq!(code, -1);
            assert_eq!(stderr_tail, "acp stderr");
        }
        other => panic!("expected Exited, got {:?}", other),
    }

    agent_task.await.unwrap();
}

#[test]
fn build_omp_args_includes_model_and_thinking_only_when_set() {
    let mut spec = SpawnDriverSpec {
        driver_kind: "omp-rpc".into(),
        cwd: "/tmp/ws".into(),
        session_dir: "/tmp/sessions".into(),
        resume_thread_id: None,
        model: Some("anthropic/claude-opus-4-1".into()),
        thinking_level: Some("high".into()),
        autonomy_profile: "A2".into(),
        budget_usd: None,
        max_time: None,
        driver_command: None,
        env_extra: HashMap::new(),
        allow_custom_binary: true,
        server_default_omp: None,
        mcp_servers: Vec::new(),
    };
    let args = build_omp_args(
        &spec,
        Path::new("/tmp/overlay.yml"),
        "sess-1",
        false,
        Path::new("/tmp/sessions"),
    );
    let model_idx = args.iter().position(|a| a == "--model").expect("--model");
    assert_eq!(args[model_idx + 1], "anthropic/claude-opus-4-1");
    let thinking_idx = args
        .iter()
        .position(|a| a == "--thinking")
        .expect("--thinking");
    assert_eq!(args[thinking_idx + 1], "high");

    spec.model = None;
    spec.thinking_level = Some("default".into());
    let args_default = build_omp_args(
        &spec,
        Path::new("/tmp/overlay.yml"),
        "sess-1",
        false,
        Path::new("/tmp/sessions"),
    );
    assert!(!args_default.iter().any(|a| a == "--model"));
    assert!(!args_default.iter().any(|a| a == "--thinking"));
}

#[tokio::test]
async fn start_acp_applies_dynamic_config_options_for_codex_and_omp_and_legacy_set_model_for_claude()
 {
    // 1. codex-acp shape: category=thought_level has id="reasoning_effort"
    {
        let (client_to_agent, agent_in) = duplex(16 * 1024);
        let (mut agent_out, agent_to_client) = duplex(16 * 1024);
        let stderr_tail = Arc::new(Mutex::new(TailBuffer::new(1024)));

        let agent_task = tokio::spawn(async move {
            let mut in_reader = BufReader::new(agent_in);
            let init_req = read_json_line(&mut in_reader).await;
            assert_eq!(init_req["method"], "initialize");
            write_json_line(
                &mut agent_out,
                &json!({ "jsonrpc": "2.0", "id": init_req["id"], "result": { "protocolVersion": 1 } }),
            )
            .await;

            let new_req = read_json_line(&mut in_reader).await;
            assert_eq!(new_req["method"], "session/new");
            write_json_line(
                &mut agent_out,
                &json!({
                    "jsonrpc": "2.0",
                    "id": new_req["id"],
                    "result": {
                        "sessionId": "codex-sess-1",
                        "configOptions": [
                            { "category": "mode", "id": "mode", "type": "select", "currentValue": "auto" },
                            { "category": "model", "id": "model", "type": "select", "currentValue": "gpt-5.3-codex" },
                            { "category": "thought_level", "id": "reasoning_effort", "type": "select", "currentValue": "medium" }
                        ]
                    }
                }),
            )
            .await;

            let set_model = read_json_line(&mut in_reader).await;
            assert_eq!(set_model["method"], "session/set_config_option");
            assert_eq!(set_model["params"]["sessionId"], "codex-sess-1");
            assert_eq!(set_model["params"]["configId"], "model");
            assert_eq!(set_model["params"]["value"], "o3");
            write_json_line(
                &mut agent_out,
                &json!({
                    "jsonrpc": "2.0",
                    "id": set_model["id"],
                    "result": {
                        "configOptions": [
                            { "category": "model", "id": "model", "type": "select", "currentValue": "o3" },
                            { "category": "thought_level", "id": "reasoning_effort", "type": "select", "currentValue": "medium" }
                        ]
                    }
                }),
            )
            .await;

            let set_think = read_json_line(&mut in_reader).await;
            assert_eq!(set_think["method"], "session/set_config_option");
            assert_eq!(set_think["params"]["sessionId"], "codex-sess-1");
            assert_eq!(set_think["params"]["configId"], "reasoning_effort");
            assert_eq!(set_think["params"]["value"], "high");
            write_json_line(
                &mut agent_out,
                &json!({ "jsonrpc": "2.0", "id": set_think["id"], "result": { "configOptions": [] } }),
            )
            .await;
            drop(agent_out);
        });

        let handle = start_acp_on_streams(
            BufReader::new(agent_to_client),
            client_to_agent,
            stderr_tail,
            AcpStartConfig {
                cwd: "/tmp".into(),
                resume_thread_id: None,
                driver_kind: "codex-acp".into(),
                model: Some("o3".into()),
                thinking_level: Some("high".into()),
                pgid: 0,
                mcp_servers: Vec::new(),
            },
        )
        .await
        .expect("codex-acp startup should succeed");
        assert_eq!(handle.thread_id, "codex-sess-1");
        agent_task.await.unwrap();
    }

    // 2. omp-acp shape: category=thought_level has id="thinking"
    {
        let (client_to_agent, agent_in) = duplex(16 * 1024);
        let (mut agent_out, agent_to_client) = duplex(16 * 1024);
        let stderr_tail = Arc::new(Mutex::new(TailBuffer::new(1024)));

        let agent_task = tokio::spawn(async move {
            let mut in_reader = BufReader::new(agent_in);
            let init_req = read_json_line(&mut in_reader).await;
            write_json_line(
                &mut agent_out,
                &json!({ "jsonrpc": "2.0", "id": init_req["id"], "result": { "protocolVersion": 1 } }),
            )
            .await;

            let new_req = read_json_line(&mut in_reader).await;
            write_json_line(
                &mut agent_out,
                &json!({
                    "jsonrpc": "2.0",
                    "id": new_req["id"],
                    "result": {
                        "sessionId": "omp-acp-sess-1",
                        "configOptions": [
                            { "category": "model", "id": "model", "type": "select", "currentValue": "demo/demo" },
                            { "category": "thought_level", "id": "thinking", "type": "select", "currentValue": "medium" }
                        ]
                    }
                }),
            )
            .await;

            let set_think = read_json_line(&mut in_reader).await;
            assert_eq!(set_think["method"], "session/set_config_option");
            assert_eq!(set_think["params"]["configId"], "thinking");
            assert_eq!(set_think["params"]["value"], "low");
            write_json_line(
                &mut agent_out,
                &json!({ "jsonrpc": "2.0", "id": set_think["id"], "result": { "configOptions": [] } }),
            )
            .await;
            drop(agent_out);
        });

        let handle = start_acp_on_streams(
            BufReader::new(agent_to_client),
            client_to_agent,
            stderr_tail,
            AcpStartConfig {
                cwd: "/tmp".into(),
                resume_thread_id: None,
                driver_kind: "acp:omp acp".into(),
                model: None,
                thinking_level: Some("low".into()),
                pgid: 0,
                mcp_servers: Vec::new(),
            },
        )
        .await
        .expect("omp-acp startup should succeed");
        assert_eq!(handle.thread_id, "omp-acp-sess-1");
        agent_task.await.unwrap();
    }

    // 3. claude-code-acp legacy shape: models without configOptions (and no thought_level)
    {
        let (client_to_agent, agent_in) = duplex(16 * 1024);
        let (mut agent_out, agent_to_client) = duplex(16 * 1024);
        let stderr_tail = Arc::new(Mutex::new(TailBuffer::new(1024)));

        let agent_task = tokio::spawn(async move {
            let mut in_reader = BufReader::new(agent_in);
            let init_req = read_json_line(&mut in_reader).await;
            write_json_line(
                &mut agent_out,
                &json!({ "jsonrpc": "2.0", "id": init_req["id"], "result": { "protocolVersion": 1 } }),
            )
            .await;

            let new_req = read_json_line(&mut in_reader).await;
            write_json_line(
                &mut agent_out,
                &json!({
                    "jsonrpc": "2.0",
                    "id": new_req["id"],
                    "result": {
                        "sessionId": "claude-sess-1",
                        "models": {
                            "currentModelId": "default",
                            "availableModels": [
                                { "modelId": "default", "name": "Default" },
                                { "modelId": "opus", "name": "Opus" }
                            ]
                        }
                    }
                }),
            )
            .await;

            let set_model = read_json_line(&mut in_reader).await;
            assert_eq!(set_model["method"], "session/set_model");
            assert_eq!(set_model["params"]["sessionId"], "claude-sess-1");
            assert_eq!(set_model["params"]["modelId"], "opus");
            write_json_line(
                &mut agent_out,
                &json!({ "jsonrpc": "2.0", "id": set_model["id"], "result": {} }),
            )
            .await;
            drop(agent_out);
        });

        let handle = start_acp_on_streams(
            BufReader::new(agent_to_client),
            client_to_agent,
            stderr_tail,
            AcpStartConfig {
                cwd: "/tmp".into(),
                resume_thread_id: None,
                driver_kind: "claude-code-acp".into(),
                model: Some("opus".into()),
                thinking_level: Some("high".into()),
                pgid: 0,
                mcp_servers: Vec::new(),
            },
        )
        .await
        .expect("claude-code-acp startup should succeed even without thinking option");
        assert_eq!(handle.thread_id, "claude-sess-1");
        agent_task.await.unwrap();
    }
}

#[test]
fn acp_tool_preview_extracts_content_blocks_diff_raw_output_and_caps_at_4000_chars() {
    // 1. Nested ACP content blocks (text + diff)
    let upd_blocks = json!({
        "content": [
            { "type": "content", "content": { "type": "text", "text": "Read 42 lines" } },
            { "type": "diff", "path": "src/lib.rs", "oldText": "a", "newText": "pub fn ok() {}" }
        ],
        "rawOutput": { "formatted_output": "should not override content" }
    });
    let p = extract_acp_tool_preview(&upd_blocks);
    assert!(p.contains("Read 42 lines"));
    assert!(p.contains("diff: src/lib.rs"));
    assert!(p.contains("pub fn ok() {}"));
    assert!(!p.contains("should not override content"));

    // 2. Fallback to Codex-style rawOutput.formatted_output when content is empty/missing
    let upd_codex = json!({
        "content": [],
        "rawOutput": {
            "process_id": "p1",
            "formatted_output": "test result: ok. 12 passed; 0 failed"
        }
    });
    assert_eq!(
        extract_acp_tool_preview(&upd_codex),
        "test result: ok. 12 passed; 0 failed"
    );

    // 3. Fallback to rawOutput stdout + stderr
    let upd_stdio = json!({
        "rawOutput": { "stdout": "line1", "stderr": "warn1" }
    });
    assert_eq!(extract_acp_tool_preview(&upd_stdio), "line1\nwarn1");

    // 4. 4,000-character preview cap (with trailing ellipsis)
    let long_text = "x".repeat(4500);
    let upd_long = json!({
        "content": [{ "type": "text", "text": long_text }]
    });
    let capped = extract_acp_tool_preview(&upd_long);
    assert_eq!(capped.chars().count(), 4001);
    assert!(capped.ends_with('…'));
}
