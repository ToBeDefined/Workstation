use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::time::Duration;
use tokio::net::UnixStream;
use workstation_server::ServerConfig;
use workstation_server::ndjson::{NdjsonReader, write_json_line};
use workstation_server::server::start_server;

#[tokio::test]
async fn throttled_client_receives_rpc_reply_ahead_of_saturated_push_queue() {
    let tmp = tempfile::tempdir().unwrap();
    let sock = tmp.path().join("priority.sock");
    let handle = start_server(ServerConfig {
        home: tmp.path().join("home"),
        socket_path: sock.clone(),
        ..Default::default()
    })
    .await
    .unwrap();

    let stream = UnixStream::connect(&sock).await.unwrap();
    let (r, mut w) = tokio::io::split(stream);
    let mut reader = NdjsonReader::new(r);

    // Subscribe to high-volume task_stream topic.
    write_json_line(
        &mut w,
        &json!({
            "id": "sub-1",
            "method": "live.subscribe",
            "params": { "channel": "stream", "topic": "task_stream:t1" }
        }),
    )
    .await
    .unwrap();
    let sub_ack = tokio::time::timeout(Duration::from_secs(5), reader.next_value())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(sub_ack["id"], "sub-1");
    assert_eq!(sub_ack["result"]["subscribed"], true);

    // Stop reading from the socket and flood 800 2-KiB topic deltas (~1.6 MiB) so
    // both the OS UDS socket buffer AND the 512-slot push_tx queue saturate.
    let pad = "x".repeat(2048);
    for i in 0..800 {
        handle.state.hub.publish_push(
            "task_stream:t1",
            json!({ "kind": "text_delta", "seq": i, "pad": pad }),
        );
    }
    // Give the forwarder a moment to fill push_tx.
    tokio::time::sleep(Duration::from_millis(50)).await;

    // Now send an interactive RPC (bridge.ping) while push_tx is saturated.
    write_json_line(
        &mut w,
        &json!({ "id": "ping-priority", "method": "bridge.ping", "params": {} }),
    )
    .await
    .unwrap();

    // Biased writer_task must deliver the RPC reply ahead of the queued push_tx frames,
    // and queued pushes must continue arriving AFTER the ping reply.
    let mut pushes_before_ping = 0usize;
    let mut got_ping = false;
    for _ in 0..900 {
        let frame = tokio::time::timeout(Duration::from_secs(5), reader.next_value())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        if frame.get("id").and_then(Value::as_str) == Some("ping-priority") {
            assert_eq!(frame["result"]["ok"], true);
            got_ping = true;
            break;
        }
        pushes_before_ping += 1;
    }
    assert!(got_ping, "bridge.ping reply must arrive");
    // Verify pushes are still queued behind the ping reply (proving ping bypassed push_tx).
    let mut pushes_after_ping = 0usize;
    while let Ok(Ok(Some(frame))) =
        tokio::time::timeout(Duration::from_millis(150), reader.next_value()).await
    {
        if frame.get("channel").and_then(Value::as_str) == Some("stream") {
            pushes_after_ping += 1;
        }
    }
    assert!(
        pushes_after_ping >= 100,
        "expected bridge.ping to overtake queued push_tx frames (before={pushes_before_ping}, after={pushes_after_ping})"
    );

    handle.shutdown().await;
}

#[tokio::test]
async fn concurrent_bridge_subscribe_large_backlog_does_not_block_subsequent_rpc() {
    let tmp = tempfile::tempdir().unwrap();
    let sock = tmp.path().join("async-sub.sock");
    let handle = start_server(ServerConfig {
        home: tmp.path().join("home"),
        socket_path: sock.clone(),
        ..Default::default()
    })
    .await
    .unwrap();

    // Seed 1,500 persisted events in SQLite.
    for i in 0..1500 {
        handle
            .state
            .store
            .record_domain_event(None, None, "log_chunk", json!({ "idx": i }))
            .await
            .unwrap();
    }

    let stream = UnixStream::connect(&sock).await.unwrap();
    let (r, mut w) = tokio::io::split(stream);
    let mut reader = NdjsonReader::new(r);

    // Send bridge.subscribe (with 1,500-row backlog) immediately followed by bridge.ping
    // on the same connection without waiting.
    write_json_line(
        &mut w,
        &json!({
            "id": "sub-backlog",
            "method": "bridge.subscribe",
            "params": {
                "channel": "ev",
                "method": "events.subscribe",
                "params": { "afterSeq": 0 }
            }
        }),
    )
    .await
    .unwrap();
    write_json_line(
        &mut w,
        &json!({ "id": "ping-concurrent", "method": "bridge.ping", "params": {} }),
    )
    .await
    .unwrap();

    let mut saw_ping = false;
    let mut saw_sub_ack = false;
    let mut ping_before_sub_ack = false;
    let mut replayed_count = 0usize;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    while !(saw_ping && saw_sub_ack && replayed_count >= 1500) {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let frame = tokio::time::timeout(remaining, reader.next_value())
            .await
            .expect("timed out waiting for concurrent subscribe + ping")
            .unwrap()
            .unwrap();
        if frame.get("id").and_then(Value::as_str) == Some("ping-concurrent") {
            assert_eq!(frame["result"]["ok"], true);
            saw_ping = true;
            if !saw_sub_ack {
                ping_before_sub_ack = true;
            }
        } else if frame.get("id").and_then(Value::as_str) == Some("sub-backlog") {
            assert_eq!(frame["result"]["subscribed"], true);
            saw_sub_ack = true;
        } else if frame.get("channel").and_then(Value::as_str) == Some("ev") {
            replayed_count += 1;
        }
    }

    assert!(saw_ping);
    assert!(saw_sub_ack);
    assert!(
        ping_before_sub_ack,
        "bridge.ping sent right after large bridge.subscribe must complete before subscribe replay finishes"
    );
    assert_eq!(replayed_count, 1500);

    handle.shutdown().await;
}

#[tokio::test]
async fn overflowed_events_subscription_recovers_all_missed_seqs_in_ascending_order() {
    let tmp = tempfile::tempdir().unwrap();
    let sock = tmp.path().join("lag-recover.sock");
    let handle = start_server(ServerConfig {
        home: tmp.path().join("home"),
        socket_path: sock.clone(),
        ..Default::default()
    })
    .await
    .unwrap();

    let stream = UnixStream::connect(&sock).await.unwrap();
    let (r, mut w) = tokio::io::split(stream);
    let mut reader = NdjsonReader::new(r);

    // Subscribe to live events starting at seq 0.
    write_json_line(
        &mut w,
        &json!({
            "id": "sub-live",
            "method": "bridge.subscribe",
            "params": {
                "channel": "ev",
                "method": "events.subscribe",
                "params": { "afterSeq": 0 }
            }
        }),
    )
    .await
    .unwrap();
    let ack = tokio::time::timeout(Duration::from_secs(5), reader.next_value())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(ack["id"], "sub-live");
    assert_eq!(ack["result"]["subscribed"], true);

    // Pause reading and burst 1,200 persisted events (exceeds 512-slot push_tx queue,
    // forcing push_tx TrySendError::Full and coalesced SQLite catch-up).
    let mut expected_seqs = BTreeSet::new();
    for i in 0..1200 {
        let ev = handle
            .state
            .store
            .record_domain_event(
                None,
                None,
                "burst_event",
                json!({ "i": i, "pad": "x".repeat(512) }),
            )
            .await
            .unwrap();
        expected_seqs.insert(ev.seq);
    }

    // Resume reading and verify every single seq arrives in strictly ascending order.
    let mut received = Vec::with_capacity(1200);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    while received.len() < 1200 {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let frame = tokio::time::timeout(remaining, reader.next_value())
            .await
            .expect("timed out waiting for recovered events")
            .unwrap()
            .unwrap();
        if frame.get("channel").and_then(Value::as_str) == Some("ev") {
            let seq = frame["data"]["seq"].as_i64().unwrap();
            if let Some(&prev) = received.last() {
                assert!(
                    seq > prev,
                    "events must be strictly ascending without duplicates: prev={prev}, got={seq}"
                );
            }
            received.push(seq);
        }
    }

    let received_set: BTreeSet<i64> = received.into_iter().collect();
    assert_eq!(
        received_set, expected_seqs,
        "lagged/overflowed events subscription must recover every missed seq without gaps"
    );

    handle.shutdown().await;
}

#[tokio::test]
async fn idle_sessions_do_not_receive_unmatched_events_and_stay_responsive() {
    let tmp = tempfile::tempdir().unwrap();
    let sock = tmp.path().join("idle-fanout.sock");
    let handle = start_server(ServerConfig {
        home: tmp.path().join("home"),
        socket_path: sock.clone(),
        ..Default::default()
    })
    .await
    .unwrap();

    // Connect 10 idle sessions (no subscriptions).
    let mut idle_conns = Vec::new();
    for _ in 0..10 {
        let s = UnixStream::connect(&sock).await.unwrap();
        let (r, w) = tokio::io::split(s);
        idle_conns.push((NdjsonReader::new(r), w));
    }

    // Publish 200 events and 200 topic pushes while idle sessions have zero subscriptions.
    for i in 0..200 {
        handle
            .state
            .store
            .record_domain_event(None, None, "tick", json!({ "i": i }))
            .await
            .unwrap();
        handle.state.hub.publish_push(
            "task_stream:t-idle",
            json!({ "kind": "text_delta", "i": i }),
        );
    }

    // Every idle session must respond immediately to bridge.ping with zero spurious notifications.
    for (idx, (reader, w)) in idle_conns.iter_mut().enumerate() {
        let id = format!("idle-ping-{idx}");
        write_json_line(
            w,
            &json!({ "id": id, "method": "bridge.ping", "params": {} }),
        )
        .await
        .unwrap();
        let resp = tokio::time::timeout(Duration::from_secs(5), reader.next_value())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(resp["id"], format!("idle-ping-{idx}"));
        assert_eq!(resp["result"]["ok"], true);
    }

    handle.shutdown().await;
}
