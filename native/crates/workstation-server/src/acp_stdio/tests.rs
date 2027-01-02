use super::*;
use crate::ndjson::{NdjsonReader, write_json_line};
use std::collections::VecDeque;

struct MockPipeConnector {
    pipes: Mutex<VecDeque<anyhow::Result<RpcPipe>>>,
}

impl MockPipeConnector {
    fn new(pipes: Vec<anyhow::Result<RpcPipe>>) -> Arc<Self> {
        Arc::new(Self {
            pipes: Mutex::new(pipes.into()),
        })
    }
}

impl PipeConnector for MockPipeConnector {
    fn connect(&self) -> Pin<Box<dyn Future<Output = anyhow::Result<RpcPipe>> + Send + '_>> {
        Box::pin(async move {
            self.pipes
                .lock()
                .await
                .pop_front()
                .unwrap_or_else(|| Err(anyhow::anyhow!("no mock pipe available")))
        })
    }
}

fn make_pipe_pair() -> (RpcPipe, tokio::io::DuplexStream) {
    let (client, server) = tokio::io::duplex(16384);
    let (r, w) = tokio::io::split(client);
    let pipe = RpcPipe::from_halves_with_path(r, w, PathBuf::from("/tmp/acp-test.sock"));
    (pipe, server)
}

#[tokio::test]
async fn initialize_authenticate_unknown_method_and_malformed_frames() {
    let (control_pipe, _control_server) = make_pipe_pair();
    let connector = MockPipeConnector::new(vec![Ok(control_pipe)]);

    let (mut in_tx, in_rx) = tokio::io::duplex(4096);
    let (out_tx, out_rx) = tokio::io::duplex(4096);
    let mut out_reader = NdjsonReader::new(out_rx);

    let acp_task = tokio::spawn(run_acp_stdio_with_io(
        BufReader::new(in_rx),
        out_tx,
        connector,
        "/tmp/default".to_string(),
        "omp-rpc".to_string(),
    ));

    // Malformed JSON and empty-method frames must be skipped without closing the loop.
    in_tx.write_all(b"{malformed json\n").await.unwrap();
    write_json_line(&mut in_tx, &json!({ "jsonrpc": "2.0", "id": 0 }))
        .await
        .unwrap();
    write_json_line(
        &mut in_tx,
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
    )
    .await
    .unwrap();
    let init_resp = out_reader.next_value().await.unwrap().unwrap();
    assert_eq!(init_resp["id"], 1);
    assert_eq!(init_resp["result"]["protocolVersion"], 1);
    assert_eq!(
        init_resp["result"]["agentCapabilities"]["loadSession"],
        true
    );
    assert_eq!(
        init_resp["result"]["agentCapabilities"]["mcpCapabilities"]["http"],
        true
    );
    assert_eq!(
        init_resp["result"]["agentCapabilities"]["mcpCapabilities"]["sse"],
        true
    );
    assert_eq!(init_resp["result"]["agentInfo"]["name"], "workstation-omp");

    write_json_line(
        &mut in_tx,
        &json!({ "jsonrpc": "2.0", "id": 2, "method": "authenticate", "params": {} }),
    )
    .await
    .unwrap();
    let auth_resp = out_reader.next_value().await.unwrap().unwrap();
    assert_eq!(auth_resp["id"], 2);
    assert_eq!(auth_resp["result"], json!({}));

    write_json_line(
        &mut in_tx,
        &json!({ "jsonrpc": "2.0", "id": 3, "method": "does/not/exist" }),
    )
    .await
    .unwrap();
    let err_resp = out_reader.next_value().await.unwrap().unwrap();
    assert_eq!(err_resp["id"], 3);
    assert_eq!(err_resp["error"]["code"], -32601);
    assert!(
        err_resp["error"]["message"]
            .as_str()
            .unwrap()
            .contains("does/not/exist")
    );

    drop(in_tx);
    acp_task.await.unwrap().unwrap();
    assert_eq!(out_reader.next_value().await.unwrap(), None);
}

#[tokio::test]
async fn session_new_handles_success_missing_task_id_and_rpc_error() {
    let (control_pipe, control_server) = make_pipe_pair();
    let connector = MockPipeConnector::new(vec![Ok(control_pipe)]);

    let (sr, mut sw) = tokio::io::split(control_server);
    let mut srv_reader = NdjsonReader::new(sr);
    let server_task = tokio::spawn(async move {
        // 1. Success with explicit cwd and mcpServers
        let r1 = srv_reader.next_value().await.unwrap().unwrap();
        assert_eq!(r1["method"], "workstation.launch");
        assert_eq!(r1["params"]["cwd"], "/custom/dir");
        assert_eq!(
            r1["params"]["mcpServers"],
            json!([{ "type": "http", "name": "docs", "url": "https://mcp.example.com", "headers": [] }])
        );
        write_json_line(
            &mut sw,
            &json!({ "id": r1["id"], "result": { "taskId": "task-1" } }),
        )
        .await
        .unwrap();

        // 2. Missing taskId with default cwd
        let r2 = srv_reader.next_value().await.unwrap().unwrap();
        assert_eq!(r2["method"], "workstation.launch");
        assert_eq!(r2["params"]["cwd"], "/default/dir");
        write_json_line(&mut sw, &json!({ "id": r2["id"], "result": {} }))
            .await
            .unwrap();

        // 3. RPC error
        let r3 = srv_reader.next_value().await.unwrap().unwrap();
        assert_eq!(r3["method"], "workstation.launch");
        write_json_line(
            &mut sw,
            &json!({ "id": r3["id"], "error": { "code": "INTERNAL", "message": "launch failed" } }),
        )
        .await
        .unwrap();
    });

    let (mut in_tx, in_rx) = tokio::io::duplex(4096);
    let (out_tx, out_rx) = tokio::io::duplex(4096);
    let mut out_reader = NdjsonReader::new(out_rx);

    let acp_task = tokio::spawn(run_acp_stdio_with_io(
        BufReader::new(in_rx),
        out_tx,
        connector,
        "/default/dir".to_string(),
        "omp-rpc".to_string(),
    ));

    write_json_line(
            &mut in_tx,
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "session/new",
                "params": {
                    "cwd": "/custom/dir",
                    "mcpServers": [{ "type": "http", "name": "docs", "url": "https://mcp.example.com", "headers": [] }]
                }
            }),
        )
        .await
        .unwrap();
    let resp1 = out_reader.next_value().await.unwrap().unwrap();
    assert_eq!(resp1["id"], 1);
    assert_eq!(resp1["result"]["sessionId"], "task-1");

    write_json_line(
        &mut in_tx,
        &json!({ "jsonrpc": "2.0", "id": 2, "method": "session/new", "params": {} }),
    )
    .await
    .unwrap();
    let resp2 = out_reader.next_value().await.unwrap().unwrap();
    assert_eq!(resp2["id"], 2);
    assert_eq!(resp2["error"]["code"], -32603);
    assert_eq!(resp2["error"]["message"], "launch returned no taskId");

    write_json_line(
        &mut in_tx,
        &json!({ "jsonrpc": "2.0", "id": 3, "method": "session/new", "params": {} }),
    )
    .await
    .unwrap();
    let resp3 = out_reader.next_value().await.unwrap().unwrap();
    assert_eq!(resp3["id"], 3);
    assert_eq!(resp3["error"]["code"], -32603);
    assert_eq!(resp3["error"]["message"], "launch failed");

    drop(in_tx);
    acp_task.await.unwrap().unwrap();
    server_task.await.unwrap();
}

#[tokio::test]
async fn session_load_and_resume_replay_history_and_fallback_on_task_get_error() {
    let (control_pipe, control_server) = make_pipe_pair();
    let connector = MockPipeConnector::new(vec![Ok(control_pipe)]);

    let (sr, mut sw) = tokio::io::split(control_server);
    let mut srv_reader = NdjsonReader::new(sr);
    let server_task = tokio::spawn(async move {
        // session/load -> task.get resolves sid-1 -> resolved-tid
        let r1 = srv_reader.next_value().await.unwrap().unwrap();
        assert_eq!(r1["method"], "task.get");
        assert_eq!(r1["params"]["taskId"], "sid-1");
        write_json_line(
            &mut sw,
            &json!({ "id": r1["id"], "result": { "task": { "id": "resolved-tid" } } }),
        )
        .await
        .unwrap();

        let r2 = srv_reader.next_value().await.unwrap().unwrap();
        assert_eq!(r2["method"], "context.events");
        assert_eq!(r2["params"]["taskId"], "resolved-tid");
        write_json_line(
            &mut sw,
            &json!({
                "id": r2["id"],
                "result": {
                    "events": [
                        { "type": "prompt_submitted", "payload": { "text": "hello" } },
                        { "type": "agent_message", "payload": { "text": "world" } },
                        { "type": "ignored_event", "payload": {} }
                    ]
                }
            }),
        )
        .await
        .unwrap();

        // session/resume -> task.get fails, falls back to sid-2
        let r3 = srv_reader.next_value().await.unwrap().unwrap();
        assert_eq!(r3["method"], "task.get");
        write_json_line(
            &mut sw,
            &json!({ "id": r3["id"], "error": { "code": "NOT_FOUND", "message": "missing" } }),
        )
        .await
        .unwrap();

        let r4 = srv_reader.next_value().await.unwrap().unwrap();
        assert_eq!(r4["method"], "context.events");
        assert_eq!(r4["params"]["taskId"], "sid-2");
        write_json_line(
            &mut sw,
            &json!({
                "id": r4["id"],
                "result": {
                    "events": [
                        { "type": "agent_message", "payload": { "text": "resumed" } }
                    ]
                }
            }),
        )
        .await
        .unwrap();
    });

    let (mut in_tx, in_rx) = tokio::io::duplex(4096);
    let (out_tx, out_rx) = tokio::io::duplex(4096);
    let mut out_reader = NdjsonReader::new(out_rx);

    let acp_task = tokio::spawn(run_acp_stdio_with_io(
        BufReader::new(in_rx),
        out_tx,
        connector,
        "/tmp".to_string(),
        "omp-rpc".to_string(),
    ));

    write_json_line(
            &mut in_tx,
            &json!({ "jsonrpc": "2.0", "id": 10, "method": "session/load", "params": { "sessionId": "sid-1" } }),
        )
        .await
        .unwrap();

    let u1 = out_reader.next_value().await.unwrap().unwrap();
    assert_eq!(u1["method"], "session/update");
    assert_eq!(u1["params"]["sessionId"], "sid-1");
    assert_eq!(
        u1["params"]["update"]["sessionUpdate"],
        "user_message_chunk"
    );
    assert_eq!(u1["params"]["update"]["content"]["text"], "hello");

    let u2 = out_reader.next_value().await.unwrap().unwrap();
    assert_eq!(
        u2["params"]["update"]["sessionUpdate"],
        "agent_message_chunk"
    );
    assert_eq!(u2["params"]["update"]["content"]["text"], "world");

    let resp_load = out_reader.next_value().await.unwrap().unwrap();
    assert_eq!(resp_load["id"], 10);
    assert_eq!(resp_load["result"]["sessionId"], "sid-1");

    write_json_line(
            &mut in_tx,
            &json!({ "jsonrpc": "2.0", "id": 11, "method": "session/resume", "params": { "sessionId": "sid-2" } }),
        )
        .await
        .unwrap();

    let u3 = out_reader.next_value().await.unwrap().unwrap();
    assert_eq!(u3["params"]["sessionId"], "sid-2");
    assert_eq!(
        u3["params"]["update"]["sessionUpdate"],
        "agent_message_chunk"
    );
    assert_eq!(u3["params"]["update"]["content"]["text"], "resumed");

    let resp_resume = out_reader.next_value().await.unwrap().unwrap();
    assert_eq!(resp_resume["id"], 11);
    assert_eq!(resp_resume["result"]["sessionId"], "sid-2");

    drop(in_tx);
    acp_task.await.unwrap().unwrap();
    server_task.await.unwrap();
}

#[tokio::test]
async fn session_prompt_live_stream_tools_and_turn_completed() {
    let (control_pipe, control_server) = make_pipe_pair();
    let (watch_pipe, watch_server) = make_pipe_pair();
    let connector = MockPipeConnector::new(vec![Ok(control_pipe), Ok(watch_pipe)]);

    let (csr, mut csw) = tokio::io::split(control_server);
    let mut ctrl_reader = NdjsonReader::new(csr);
    let (prompt_submitted_tx, prompt_submitted_rx) = tokio::sync::oneshot::channel();

    let ctrl_task = tokio::spawn(async move {
        let launch = ctrl_reader.next_value().await.unwrap().unwrap();
        assert_eq!(launch["method"], "workstation.launch");
        write_json_line(
            &mut csw,
            &json!({ "id": launch["id"], "result": { "taskId": "task-live" } }),
        )
        .await
        .unwrap();

        let submit = ctrl_reader.next_value().await.unwrap().unwrap();
        assert_eq!(submit["method"], "prompt.submit");
        assert_eq!(submit["params"]["taskId"], "task-live");
        assert_eq!(submit["params"]["text"], "line one\nline two");
        write_json_line(
            &mut csw,
            &json!({ "id": submit["id"], "result": { "ok": true } }),
        )
        .await
        .unwrap();
        let _ = prompt_submitted_tx.send(());
    });

    let (wsr, mut wsw) = tokio::io::split(watch_server);
    let mut watch_reader = NdjsonReader::new(wsr);
    let watch_task = tokio::spawn(async move {
        let sub1 = watch_reader.next_value().await.unwrap().unwrap();
        assert_eq!(sub1["method"], "bridge.subscribe");
        let ch = sub1["params"]["channel"].as_str().unwrap().to_string();
        write_json_line(&mut wsw, &json!({ "id": sub1["id"], "result": {} }))
            .await
            .unwrap();

        let ov = watch_reader.next_value().await.unwrap().unwrap();
        assert_eq!(ov["method"], "overview.subscribe");
        let ch_s = ov["params"]["channel"].as_str().unwrap().to_string();
        write_json_line(&mut wsw, &json!({ "id": ov["id"], "result": {} }))
            .await
            .unwrap();

        let hist = watch_reader.next_value().await.unwrap().unwrap();
        assert_eq!(hist["method"], "context.events");
        write_json_line(
            &mut wsw,
            &json!({
                "id": hist["id"],
                "result": { "events": [{ "seq": 5, "type": "agent_message" }] }
            }),
        )
        .await
        .unwrap();

        let unsub = watch_reader.next_value().await.unwrap().unwrap();
        assert_eq!(unsub["method"], "bridge.unsubscribe");
        write_json_line(&mut wsw, &json!({ "id": unsub["id"], "result": {} }))
            .await
            .unwrap();

        let sub2 = watch_reader.next_value().await.unwrap().unwrap();
        assert_eq!(sub2["method"], "bridge.subscribe");
        assert_eq!(sub2["params"]["afterSeq"], 5);
        write_json_line(&mut wsw, &json!({ "id": sub2["id"], "result": {} }))
            .await
            .unwrap();

        prompt_submitted_rx.await.unwrap();

        // Stale seq <= 5 must be ignored.
        write_json_line(
                &mut wsw,
                &json!({ "type": "push", "channel": ch, "data": { "seq": 5, "type": "agent_message", "payload": { "text": "stale" } } }),
            )
            .await
            .unwrap();
        // Live text_delta sets streamed_live = true.
        write_json_line(
                &mut wsw,
                &json!({ "type": "push", "channel": ch_s, "data": { "kind": "text_delta", "text": "delta-chunk" } }),
            )
            .await
            .unwrap();
        // Subsequent agent_message must be suppressed because streamed_live is true.
        write_json_line(
                &mut wsw,
                &json!({ "type": "push", "channel": ch, "data": { "seq": 6, "type": "agent_message", "payload": { "text": "dup" } } }),
            )
            .await
            .unwrap();
        // tool_started -> tool_call
        write_json_line(
                &mut wsw,
                &json!({ "type": "push", "channel": ch, "data": { "seq": 7, "type": "tool_started", "payload": { "id": "tc-1", "toolName": "bash" } } }),
            )
            .await
            .unwrap();
        // tool_finished (success) -> tool_call_update completed
        write_json_line(
                &mut wsw,
                &json!({ "type": "push", "channel": ch, "data": { "seq": 8, "type": "tool_finished", "payload": { "id": "tc-1", "isError": false } } }),
            )
            .await
            .unwrap();
        // tool_finished (error) -> tool_call_update failed
        write_json_line(
                &mut wsw,
                &json!({ "type": "push", "channel": ch, "data": { "seq": 9, "type": "tool_finished", "payload": { "id": "tc-2", "isError": true } } }),
            )
            .await
            .unwrap();
        // turn_completed -> end_turn
        write_json_line(
                &mut wsw,
                &json!({ "type": "push", "channel": ch, "data": { "seq": 10, "type": "turn_completed", "payload": { "status": "completed" } } }),
            )
            .await
            .unwrap();
    });

    let (mut in_tx, in_rx) = tokio::io::duplex(4096);
    let (out_tx, out_rx) = tokio::io::duplex(4096);
    let mut out_reader = NdjsonReader::new(out_rx);

    let acp_task = tokio::spawn(run_acp_stdio_with_io(
        BufReader::new(in_rx),
        out_tx,
        connector,
        "/tmp".to_string(),
        "omp-rpc".to_string(),
    ));

    // Create session first.
    write_json_line(
        &mut in_tx,
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "session/new", "params": {} }),
    )
    .await
    .unwrap();
    let new_resp = out_reader.next_value().await.unwrap().unwrap();
    assert_eq!(new_resp["result"]["sessionId"], "task-live");

    // Submit prompt.
    write_json_line(
        &mut in_tx,
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "session/prompt",
            "params": {
                "sessionId": "task-live",
                "prompt": [{ "text": "line one" }, { "text": "line two" }]
            }
        }),
    )
    .await
    .unwrap();

    let delta = out_reader.next_value().await.unwrap().unwrap();
    assert_eq!(
        delta["params"]["update"]["sessionUpdate"],
        "agent_message_chunk"
    );
    assert_eq!(delta["params"]["update"]["content"]["text"], "delta-chunk");

    let tc = out_reader.next_value().await.unwrap().unwrap();
    assert_eq!(tc["params"]["update"]["sessionUpdate"], "tool_call");
    assert_eq!(tc["params"]["update"]["toolCallId"], "tc-1");
    assert_eq!(tc["params"]["update"]["title"], "bash");
    assert_eq!(tc["params"]["update"]["status"], "in_progress");

    let tc_ok = out_reader.next_value().await.unwrap().unwrap();
    assert_eq!(
        tc_ok["params"]["update"]["sessionUpdate"],
        "tool_call_update"
    );
    assert_eq!(tc_ok["params"]["update"]["toolCallId"], "tc-1");
    assert_eq!(tc_ok["params"]["update"]["status"], "completed");

    let tc_fail = out_reader.next_value().await.unwrap().unwrap();
    assert_eq!(
        tc_fail["params"]["update"]["sessionUpdate"],
        "tool_call_update"
    );
    assert_eq!(tc_fail["params"]["update"]["toolCallId"], "tc-2");
    assert_eq!(tc_fail["params"]["update"]["status"], "failed");

    let done = out_reader.next_value().await.unwrap().unwrap();
    assert_eq!(done["id"], 2);
    assert_eq!(done["result"]["stopReason"], "end_turn");

    drop(in_tx);
    acp_task.await.unwrap().unwrap();
    ctrl_task.await.unwrap();
    watch_task.await.unwrap();
}

#[tokio::test]
async fn session_prompt_unknown_session_watch_error_and_cancel() {
    let (control_pipe, control_server) = make_pipe_pair();
    let (watch_pipe, watch_server) = make_pipe_pair();
    let connector = MockPipeConnector::new(vec![
        Ok(control_pipe),
        Err(anyhow::anyhow!("watch down")),
        Ok(watch_pipe),
    ]);

    let (csr, mut csw) = tokio::io::split(control_server);
    let mut ctrl_reader = NdjsonReader::new(csr);
    let (interrupted_tx, interrupted_rx) = tokio::sync::oneshot::channel();

    let ctrl_task = tokio::spawn(async move {
        let launch = ctrl_reader.next_value().await.unwrap().unwrap();
        write_json_line(
            &mut csw,
            &json!({ "id": launch["id"], "result": { "taskId": "task-c" } }),
        )
        .await
        .unwrap();

        // First prompt (after watch connect error): prompt.submit succeeds.
        let sub1 = ctrl_reader.next_value().await.unwrap().unwrap();
        assert_eq!(sub1["method"], "prompt.submit");
        write_json_line(&mut csw, &json!({ "id": sub1["id"], "result": {} }))
            .await
            .unwrap();

        // Second prompt: prompt.submit succeeds, then session/cancel sends turn.interrupt.
        let sub2 = ctrl_reader.next_value().await.unwrap().unwrap();
        assert_eq!(sub2["method"], "prompt.submit");
        write_json_line(&mut csw, &json!({ "id": sub2["id"], "result": {} }))
            .await
            .unwrap();

        let interrupt = ctrl_reader.next_value().await.unwrap().unwrap();
        assert_eq!(interrupt["method"], "turn.interrupt");
        assert_eq!(interrupt["params"]["taskId"], "task-c");
        write_json_line(&mut csw, &json!({ "id": interrupt["id"], "result": {} }))
            .await
            .unwrap();
        let _ = interrupted_tx.send(());
    });

    let (wsr, mut wsw) = tokio::io::split(watch_server);
    let mut watch_reader = NdjsonReader::new(wsr);
    let watch_task = tokio::spawn(async move {
        let sub1 = watch_reader.next_value().await.unwrap().unwrap();
        let ch = sub1["params"]["channel"].as_str().unwrap().to_string();
        write_json_line(&mut wsw, &json!({ "id": sub1["id"], "result": {} }))
            .await
            .unwrap();
        let ov = watch_reader.next_value().await.unwrap().unwrap();
        write_json_line(&mut wsw, &json!({ "id": ov["id"], "result": {} }))
            .await
            .unwrap();
        let hist = watch_reader.next_value().await.unwrap().unwrap();
        write_json_line(
            &mut wsw,
            &json!({ "id": hist["id"], "result": { "events": [] } }),
        )
        .await
        .unwrap();
        let unsub = watch_reader.next_value().await.unwrap().unwrap();
        write_json_line(&mut wsw, &json!({ "id": unsub["id"], "result": {} }))
            .await
            .unwrap();
        let sub2 = watch_reader.next_value().await.unwrap().unwrap();
        write_json_line(&mut wsw, &json!({ "id": sub2["id"], "result": {} }))
            .await
            .unwrap();

        // Emit agent_message without prior text_delta (!streamed_live path).
        write_json_line(
                &mut wsw,
                &json!({ "type": "push", "channel": ch, "data": { "seq": 1, "type": "agent_message", "payload": { "text": "fallback-msg" } } }),
            )
            .await
            .unwrap();

        interrupted_rx.await.unwrap();
        write_json_line(
                &mut wsw,
                &json!({ "type": "push", "channel": ch, "data": { "seq": 2, "type": "task_cancelled", "payload": {} } }),
            )
            .await
            .unwrap();
    });

    let (mut in_tx, in_rx) = tokio::io::duplex(4096);
    let (out_tx, out_rx) = tokio::io::duplex(4096);
    let mut out_reader = NdjsonReader::new(out_rx);

    let acp_task = tokio::spawn(run_acp_stdio_with_io(
        BufReader::new(in_rx),
        out_tx,
        connector,
        "/tmp".to_string(),
        "omp-rpc".to_string(),
    ));

    // Unknown sessionId returns -32602.
    write_json_line(
            &mut in_tx,
            &json!({ "jsonrpc": "2.0", "id": 1, "method": "session/prompt", "params": { "sessionId": "nope", "prompt": [] } }),
        )
        .await
        .unwrap();
    let unk = out_reader.next_value().await.unwrap().unwrap();
    assert_eq!(unk["id"], 1);
    assert_eq!(unk["error"]["code"], -32602);

    // Register session.
    write_json_line(
        &mut in_tx,
        &json!({ "jsonrpc": "2.0", "id": 2, "method": "session/new", "params": {} }),
    )
    .await
    .unwrap();
    let _ = out_reader.next_value().await.unwrap().unwrap();

    // Watch connect failure emits -32603 "watch socket unavailable".
    write_json_line(
            &mut in_tx,
            &json!({ "jsonrpc": "2.0", "id": 3, "method": "session/prompt", "params": { "sessionId": "task-c", "prompt": [{ "text": "a" }] } }),
        )
        .await
        .unwrap();
    let werr = out_reader.next_value().await.unwrap().unwrap();
    assert_eq!(werr["id"], 3);
    assert_eq!(werr["error"]["code"], -32603);
    assert_eq!(werr["error"]["message"], "watch socket unavailable");

    // Second prompt receives agent_message fallback, then gets cancelled via session/cancel.
    write_json_line(
            &mut in_tx,
            &json!({ "jsonrpc": "2.0", "id": 4, "method": "session/prompt", "params": { "sessionId": "task-c", "prompt": [{ "text": "b" }] } }),
        )
        .await
        .unwrap();
    let msg = out_reader.next_value().await.unwrap().unwrap();
    assert_eq!(
        msg["params"]["update"]["sessionUpdate"],
        "agent_message_chunk"
    );
    assert_eq!(msg["params"]["update"]["content"]["text"], "fallback-msg");

    write_json_line(
            &mut in_tx,
            &json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": "task-c" } }),
        )
        .await
        .unwrap();
    let cancelled = out_reader.next_value().await.unwrap().unwrap();
    assert_eq!(cancelled["id"], 4);
    assert_eq!(cancelled["result"]["stopReason"], "cancelled");

    drop(in_tx);
    acp_task.await.unwrap().unwrap();
    ctrl_task.await.unwrap();
    watch_task.await.unwrap();
}
