use super::*;
use crate::types::TimelineItem;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

#[test]
fn timeline_pairs_tool_calls_and_marks_failures() {
    let evs = vec![
        json!({"type": "prompt_submitted", "seq": 1, "ts": 1000, "payload": {"text": "修复登录"}}),
        json!({"type": "tool_started", "seq": 2, "ts": 1100, "payload": {"id": "t1", "toolName": "bash", "args": {"command": "cargo test"}}}),
        json!({"type": "tool_finished", "seq": 3, "ts": 1200, "payload": {"id": "t1", "toolName": "bash", "isError": true, "preview": "assertion failed"}}),
        json!({"type": "agent_message", "seq": 4, "ts": 1300, "payload": {"text": "## 分析\n发现问题"}}),
        json!({"type": "verification_completed", "seq": 5, "ts": 1400, "payload": {"status": "passed", "verification": {"summary": "全部通过"}}}),
    ];
    let items = build_timeline(&evs);
    assert_eq!(items.len(), 4);
    assert_eq!(items[0].kind, "user");
    assert_eq!(items[1].kind, "tool");
    assert_eq!(items[1].state, "failed");
    assert_eq!(items[1].text, "cargo test");
    assert!(items[1].output.contains("assertion failed"));
    assert_eq!(items[2].title, "Agent");
    assert_eq!(items[3].tone, "ok");
}

#[test]
fn tool_finished_populates_output_for_success_and_error_while_preserving_args() {
    let long_ok_output = "a".repeat(3900);
    let over_limit_err = "e".repeat(4200);
    let evs = vec![
        json!({"type": "tool_started", "seq": 1, "ts": 1000, "payload": {"id": "t_ok", "toolName": "read", "args": {"path": "src/main.rs"}}}),
        json!({"type": "tool_finished", "seq": 2, "ts": 1100, "payload": {"id": "t_ok", "toolName": "read", "isError": false, "preview": long_ok_output}}),
        json!({"type": "tool_started", "seq": 3, "ts": 1200, "payload": {"id": "t_err", "toolName": "bash", "args": {"command": "cargo check"}}}),
        json!({"type": "tool_finished", "seq": 4, "ts": 1300, "payload": {"id": "t_err", "toolName": "bash", "isError": true, "preview": over_limit_err}}),
    ];
    let items = build_timeline(&evs);
    assert_eq!(items.len(), 2);

    // Non-error tool preserves args in text and stores full 3,900-char preview in output
    assert_eq!(items[0].kind, "tool");
    assert_eq!(items[0].state, "done");
    assert_eq!(items[0].text, "src/main.rs");
    assert_eq!(items[0].output.len(), 3900);

    // Error tool preserves args in text and stores truncated 4,000-char preview + ellipsis in output
    assert_eq!(items[1].kind, "tool");
    assert_eq!(items[1].state, "failed");
    assert_eq!(items[1].text, "cargo check");
    assert_eq!(items[1].output.chars().count(), 4001);
    assert!(items[1].output.ends_with('…'));
}

#[test]
fn mobile_steps_parse_chinese_dsl_and_json() {
    let steps = build_mobile_steps_from_text(
        "欢迎",
        "点击:登录\n输入: hello\n# 注释\n{\"action\":\"wait\",\"ms\":500}",
    );
    assert_eq!(steps.len(), 5);
    assert_eq!(steps[0]["action"], "tap_text");
    assert_eq!(steps[2]["ms"], 500);
    assert_eq!(steps[3]["text"], "欢迎");
    assert_eq!(steps[4]["action"], "screenshot");
}

#[test]
fn truncate_chars_handles_utf8_boundaries() {
    let s = "中文测试abc";
    assert_eq!(truncate_chars(s, 4), "中文测试…");
    assert_eq!(truncate_chars(s, 20), s);
}

#[test]
fn build_timeline_does_not_silently_truncate_past_120_items() {
    let evs: Vec<Value> = (1..=155)
        .map(|i| {
            json!({
                "type": "agent_message",
                "seq": i,
                "ts": 1000 + i,
                "payload": {"text": format!("step-{i}")}
            })
        })
        .collect();
    let items = build_timeline(&evs);
    assert_eq!(items.len(), 155);
    assert_eq!(items[0].text, "step-1");
    assert_eq!(items[154].text, "step-155");
}

#[test]
fn merge_timeline_events_dedups_sorts_and_pairs_across_page_boundary() {
    let mut raw = vec![
        json!({"type": "tool_finished", "seq": 101, "ts": 2100, "payload": {"id": "t_cross", "toolName": "bash", "isError": false, "preview": "ok"}}),
        json!({"type": "agent_message", "seq": 102, "ts": 2200, "payload": {"text": "after"}}),
    ];
    let older_page = vec![
        json!({"type": "prompt_submitted", "seq": 99, "ts": 1900, "payload": {"text": "start"}}),
        json!({"type": "tool_started", "seq": 100, "ts": 2000, "payload": {"id": "t_cross", "toolName": "bash", "args": {"command": "echo hi"}}}),
        // Duplicate seq 101 to verify dedup
        json!({"type": "tool_finished", "seq": 101, "ts": 2100, "payload": {"id": "t_cross", "toolName": "bash", "isError": false, "preview": "ok"}}),
    ];
    merge_timeline_events(&mut raw, older_page);
    assert_eq!(raw.len(), 4);
    assert_eq!(min_event_seq(&raw), Some(99));

    let items = build_timeline(&raw);
    assert_eq!(items.len(), 3);
    assert_eq!(items[0].kind, "user");
    assert_eq!(items[1].kind, "tool");
    assert_eq!(items[1].state, "done");
    assert_eq!(items[2].kind, "agent");
}

#[test]
fn check_newer_stream_terminal_event_only_triggers_on_newer_seq() {
    let evs = vec![
        json!({"type": "agent_message", "seq": 10, "ts": 1000, "payload": {"text": "turn1"}}),
        json!({"type": "tool_started", "seq": 11, "ts": 1100, "payload": {"id": "t1", "toolName": "bash"}}),
    ];
    assert_eq!(check_newer_stream_terminal_event(&evs, 0), (true, 11));
    assert_eq!(check_newer_stream_terminal_event(&evs, 10), (false, 11));
    let evs2 = vec![
        json!({"type": "agent_message", "seq": 10, "ts": 1000, "payload": {"text": "turn1"}}),
        json!({"type": "agent_message", "seq": 12, "ts": 1200, "payload": {"text": "turn2"}}),
    ];
    assert_eq!(check_newer_stream_terminal_event(&evs2, 11), (true, 12));
}

#[test]
fn split_protected_paths_handles_commas_semicolons_and_newlines() {
    assert_eq!(
        split_protected_paths("verify.sh, guard.spec"),
        vec!["verify.sh", "guard.spec"]
    );
    assert_eq!(
        split_protected_paths("verify.sh, guard.spec; tests/e2e.rs\nscripts/check.sh\r\n  "),
        vec![
            "verify.sh",
            "guard.spec",
            "tests/e2e.rs",
            "scripts/check.sh"
        ]
    );
    assert!(split_protected_paths(" , ; \n ").is_empty());
}

#[test]
fn split_verify_commands_preserves_commas_inside_shell_commands() {
    assert_eq!(
        split_verify_commands("cargo test --features a,b\n./verify.sh --tags x,y; echo ok"),
        vec![
            "cargo test --features a,b",
            "./verify.sh --tags x,y",
            "echo ok"
        ]
    );
}

#[test]
fn gate_resolved_uses_choice_label_or_falls_back_to_ui_copy() {
    let evs = vec![
        json!({
            "type": "gate_resolved",
            "seq": 1,
            "ts": 1000,
            "payload": {"gateId": "g1", "choice": "allow_once"}
        }),
        json!({
            "type": "gate_resolved",
            "seq": 2,
            "ts": 2000,
            "payload": {"gateId": "g2", "choice": "allow_once", "choiceLabel": "仅本次放行"}
        }),
        json!({
            "type": "gate_resolved",
            "seq": 3,
            "ts": 3000,
            "payload": {"gateId": "g3", "choice": "allow_for_task"}
        }),
        json!({
            "type": "gate_resolved",
            "seq": 4,
            "ts": 4000,
            "payload": {"gateId": "g4", "choice": "reject_once"}
        }),
        json!({
            "type": "gate_resolved",
            "seq": 5,
            "ts": 5000,
            "payload": {"gateId": "g5", "choice": "future_custom"}
        }),
    ];
    let items = build_timeline(&evs);
    assert_eq!(items.len(), 5);
    assert_eq!(items[0].text, "选择：批准一次");
    assert_eq!(items[1].text, "选择：仅本次放行");
    assert_eq!(items[2].text, "选择：本任务内同类自动允许");
    assert_eq!(items[3].text, "选择：拒绝");
    assert_eq!(items[4].text, "选择：future_custom");
}

#[test]
fn incremental_append_pairs_tools_identically_to_full_build() {
    let batch1 = vec![
        json!({"type": "prompt_submitted", "seq": 1, "ts": 1000, "payload": {"text": "修复测试"}}),
        json!({"type": "tool_started", "seq": 2, "ts": 1100, "payload": {"id": "call_9", "toolName": "bash", "args": {"command": "cargo test"}}}),
    ];
    let batch2 = vec![
        json!({"type": "tool_finished", "seq": 3, "ts": 1200, "payload": {"id": "call_9", "toolName": "bash", "isError": false, "preview": "ok"}}),
        json!({"type": "agent_message", "seq": 4, "ts": 1300, "payload": {"text": "全部通过"}}),
    ];

    let mut full = batch1.clone();
    full.extend(batch2.clone());
    let expected = build_timeline(&full);

    let (mut inc_items, mut open_tools) = build_timeline_with_open_tools(&batch1);
    assert_eq!(inc_items.len(), 2);
    assert_eq!(inc_items[1].state, "running");

    append_timeline_events(&mut inc_items, &mut open_tools, &batch2, None);
    assert_eq!(inc_items, expected);
    assert!(open_tools.is_empty());
}

#[test]
fn incremental_append_caps_at_120_and_preserves_open_tool_indices() {
    let mut items = Vec::new();
    let mut open_tools = HashMap::new();
    let mut evs: Vec<Value> = (1..=125)
        .map(|i| {
            json!({
                "type": "agent_message",
                "seq": i,
                "ts": 1000 + i,
                "payload": {"text": format!("msg-{i}")}
            })
        })
        .collect();
    evs.push(json!({
        "type": "tool_started",
        "seq": 126,
        "ts": 2000,
        "payload": {"id": "t_cap", "toolName": "bash", "args": {"command": "ls"}}
    }));
    append_timeline_events(&mut items, &mut open_tools, &evs, Some(120));
    assert_eq!(items.len(), 120);
    assert_eq!(items.last().unwrap().kind, "tool");
    assert_eq!(items.last().unwrap().state, "running");

    append_timeline_events(
        &mut items,
        &mut open_tools,
        &[json!({
            "type": "tool_finished",
            "seq": 127,
            "ts": 2100,
            "payload": {"id": "t_cap", "toolName": "bash", "isError": false, "preview": "ok"}
        })],
        Some(120),
    );
    assert_eq!(items.len(), 120);
    assert_eq!(items.last().unwrap().state, "done");
}

#[test]
fn indexed_raw_store_and_arc_append_match_full_build_across_edge_cases() {
    // 1. Out-of-order pages + duplicate seq + cross-page tool pairing + unsequenced events
    let newer_page = vec![
        json!({"type": "tool_finished", "seq": 102, "ts": 2200, "payload": {"id": "t_cross", "toolName": "bash", "isError": true, "preview": "exit 1"}}),
        json!({"type": "agent_message", "seq": 103, "ts": 2300, "payload": {"text": "after-v1"}}),
        json!({"type": "agent_message", "seq": 0, "ts": 2400, "payload": {"text": "unseq-1"}}),
    ];
    let older_page = vec![
        json!({"type": "prompt_submitted", "seq": 99, "ts": 1900, "payload": {"text": "start"}}),
        json!({"type": "tool_started", "seq": 100, "ts": 2000, "payload": {"id": "t_cross", "toolName": "bash", "args": {"command": "cargo test"}}}),
        json!({"type": "tool_started", "seq": 101, "ts": 2100, "payload": {"id": "t_open", "toolName": "read", "args": {"path": "src/lib.rs"}}}),
        // Duplicate seq 103 with updated text
        json!({"type": "agent_message", "seq": 103, "ts": 2300, "payload": {"text": "after-v2"}}),
    ];

    let mut legacy_raw = newer_page.clone();
    merge_timeline_events(&mut legacy_raw, older_page.clone());
    let expected_after_pages = build_timeline(&legacy_raw);

    let mut raw_store = TimelineRawStore::new();
    raw_store.insert_batch(newer_page);
    assert_eq!(raw_store.min_seq(), Some(102));
    raw_store.insert_batch(older_page);
    assert_eq!(raw_store.min_seq(), Some(99));
    assert_eq!(raw_store.len(), legacy_raw.len());

    let (arc_items, mut open_tools, mut fallback_seq) =
        build_timeline_arc_with_open_tools(raw_store.iter());
    let actual_after_pages: Vec<TimelineItem> = arc_items.iter().map(|it| (**it).clone()).collect();
    assert_eq!(actual_after_pages, expected_after_pages);

    // 2. Incremental tail append with tool_finished + new sequenced + unsequenced event
    let incremental_batch = vec![
        json!({"type": "tool_finished", "seq": 104, "ts": 2500, "payload": {"id": "t_open", "toolName": "read", "isError": false, "preview": "ok"}}),
        json!({"type": "agent_message", "seq": 105, "ts": 2600, "payload": {"text": "done reading"}}),
        json!({"type": "agent_message", "seq": 0, "ts": 2700, "payload": {"text": "unseq-2"}}),
    ];
    let mut items_arc = Arc::new(arc_items);
    let prev_ptrs: Vec<*const TimelineItem> = items_arc.iter().map(Arc::as_ptr).collect();

    {
        let vec_mut = Arc::make_mut(&mut items_arc);
        append_timeline_events_arc(
            vec_mut,
            &mut open_tools,
            &mut fallback_seq,
            incremental_batch.iter(),
            None,
        );
    }
    raw_store.insert_batch(incremental_batch.clone());

    // Unchanged items keep exact same Arc pointer (zero String clones)
    assert_eq!(Arc::as_ptr(&items_arc[0]), prev_ptrs[0]); // prompt_submitted
    assert_eq!(Arc::as_ptr(&items_arc[1]), prev_ptrs[1]); // t_cross
    // t_open at index 2 was updated by tool_finished
    assert_eq!(items_arc[2].state, "done");
    assert_eq!(Arc::as_ptr(&items_arc[3]), prev_ptrs[3]); // after-v2
    assert_eq!(Arc::as_ptr(&items_arc[4]), prev_ptrs[4]); // unseq-1
    assert!(open_tools.is_empty());

    // Verify full rebuild from raw_store matches content and ordering of sequenced items
    let rebuilt = build_timeline(&raw_store.iter().cloned().collect::<Vec<_>>());
    assert_eq!(rebuilt.len(), items_arc.len());
    assert_eq!(rebuilt[0], *items_arc[0]);
    assert_eq!(rebuilt[1], *items_arc[1]);
    assert_eq!(rebuilt[2], *items_arc[2]);
    assert_eq!(rebuilt[3], *items_arc[3]);
}

#[test]
fn incremental_arc_append_and_snapshot_read_scale_allocations_with_batch_size() {
    fn make_events(start_seq: i64, count: usize) -> Vec<Value> {
        (0..count)
            .map(|i| {
                let seq = start_seq + i as i64;
                json!({
                    "type": "agent_message",
                    "seq": seq,
                    "ts": 1_000_000 + seq,
                    "payload": {"text": format!("Agent output message #{seq} with enough payload to allocate heap strings")}
                })
            })
            .collect()
    }

    let mut allocs_by_n = Vec::new();
    for n in [1_000usize, 5_000, 10_000] {
        let initial = make_events(1, n);
        let mut raw = TimelineRawStore::new();
        raw.insert_batch(initial);
        let (built, mut open_tools, mut fallback_seq) =
            build_timeline_arc_with_open_tools(raw.iter());
        let mut timeline = Arc::new(built);
        let batch = make_events(n as i64 + 1, 10);

        let (snapshot_len, alloc_calls, _alloc_bytes) = crate::test_alloc::measure_allocs(|| {
            {
                let items = Arc::make_mut(&mut timeline);
                append_timeline_events_arc(
                    items,
                    &mut open_tools,
                    &mut fallback_seq,
                    batch.iter(),
                    None,
                );
            }
            raw.insert_batch(batch);
            // Simulate reactive `each` snapshot read: `timeline.get().as_ref().clone()`
            let snap = Arc::clone(&timeline);
            let cloned_ptrs: Vec<Arc<TimelineItem>> = snap.as_ref().clone();
            cloned_ptrs.len()
        });
        assert_eq!(snapshot_len, n + 10);
        allocs_by_n.push((n, alloc_calls));
    }

    // Allocation count must stay nearly constant regardless of N (O(k) allocations, not O(N))
    let allocs_1k = allocs_by_n[0].1;
    let allocs_10k = allocs_by_n[2].1;
    assert!(
        allocs_10k <= allocs_1k * 2 + 50,
        "expected O(k) allocation calls independent of N, got N=1000: {allocs_1k}, N=10000: {allocs_10k}"
    );
}

#[test]
fn benchmark_timeline_incremental_append_before_and_after() {
    use std::time::Instant;

    fn make_event(seq: i64) -> Value {
        if seq % 5 == 0 {
            json!({
                "type": "tool_started",
                "seq": seq,
                "ts": 1_000_000 + seq,
                "payload": {"id": format!("tool_{seq}"), "toolName": "bash", "args": {"command": format!("cargo test --test suite_{seq}")}}
            })
        } else if seq % 5 == 1 && seq > 1 {
            json!({
                "type": "tool_finished",
                "seq": seq,
                "ts": 1_000_000 + seq,
                "payload": {"id": format!("tool_{}", seq - 1), "toolName": "bash", "isError": false, "preview": "test result: ok"}
            })
        } else {
            json!({
                "type": "agent_message",
                "seq": seq,
                "ts": 1_000_000 + seq,
                "payload": {"text": format!("Streaming step #{seq}: inspecting module and updating implementation details.")}
            })
        }
    }

    fn percentile_us(samples: &mut [u128], pct: usize) -> f64 {
        samples.sort_unstable();
        let idx = ((samples.len() - 1) * pct) / 100;
        samples[idx] as f64 / 1000.0
    }

    const BATCH_SIZE: usize = 10;
    const ITERS: usize = 25;

    for &n in &[1_000usize, 5_000, 10_000] {
        let initial: Vec<Value> = (1..=n as i64).map(make_event).collect();
        let batches: Vec<Vec<Value>> = (0..ITERS)
            .map(|b| {
                let base = n as i64 + (b * BATCH_SIZE) as i64 + 1;
                (0..BATCH_SIZE as i64)
                    .map(|j| make_event(base + j))
                    .collect()
            })
            .collect();

        // BEFORE (legacy): Vec<Value> + merge_timeline_events + Vec<TimelineItem> clone + append_timeline_events + simulated each clone
        let mut legacy_raw = initial.clone();
        let (mut legacy_items, mut legacy_tools) = build_timeline_with_open_tools(&legacy_raw);
        let mut legacy_ns = Vec::with_capacity(ITERS);
        let mut legacy_alloc_calls_total = 0usize;
        let mut legacy_alloc_bytes_total = 0usize;

        for batch in batches.clone() {
            let t0 = Instant::now();
            let (_, calls, bytes) = crate::test_alloc::measure_allocs(|| {
                merge_timeline_events(&mut legacy_raw, batch.clone());
                let mut cloned = legacy_items.clone();
                append_timeline_events(&mut cloned, &mut legacy_tools, &batch, None);
                legacy_items = cloned;
                // Simulated `each` snapshot read: `st.timeline.get()`
                let snapshot = legacy_items.clone();
                std::hint::black_box(snapshot.len());
            });
            legacy_ns.push(t0.elapsed().as_nanos());
            legacy_alloc_calls_total += calls;
            legacy_alloc_bytes_total += bytes;
        }

        // AFTER (indexed + Arc): TimelineRawStore::insert_batch + Arc::make_mut + append_timeline_events_arc + simulated each snapshot read
        let mut indexed_raw = TimelineRawStore::new();
        indexed_raw.insert_batch(initial);
        let (built_arc, mut arc_tools, mut fallback_seq) =
            build_timeline_arc_with_open_tools(indexed_raw.iter());
        let mut arc_timeline = Arc::new(built_arc);
        let mut arc_ns = Vec::with_capacity(ITERS);
        let mut arc_alloc_calls_total = 0usize;
        let mut arc_alloc_bytes_total = 0usize;

        for batch in batches {
            let t0 = Instant::now();
            let (_, calls, bytes) = crate::test_alloc::measure_allocs(|| {
                {
                    let items = Arc::make_mut(&mut arc_timeline);
                    append_timeline_events_arc(
                        items,
                        &mut arc_tools,
                        &mut fallback_seq,
                        batch.iter(),
                        None,
                    );
                }
                indexed_raw.insert_batch(batch);
                // Simulated `each` snapshot read: `st.timeline.get().as_ref().clone()`
                let snap_arc = Arc::clone(&arc_timeline);
                let snapshot: Vec<Arc<TimelineItem>> = snap_arc.as_ref().clone();
                std::hint::black_box(snapshot.len());
            });
            arc_ns.push(t0.elapsed().as_nanos());
            arc_alloc_calls_total += calls;
            arc_alloc_bytes_total += bytes;
        }

        assert_eq!(arc_timeline.len(), legacy_items.len());
        assert_eq!(
            *arc_timeline.last().unwrap().as_ref(),
            *legacy_items.last().unwrap()
        );

        let legacy_p50 = percentile_us(&mut legacy_ns, 50);
        let legacy_p95 = percentile_us(&mut legacy_ns, 95);
        let arc_p50 = percentile_us(&mut arc_ns, 50);
        let arc_p95 = percentile_us(&mut arc_ns, 95);
        let legacy_avg_calls = legacy_alloc_calls_total / ITERS;
        let legacy_avg_bytes = legacy_alloc_bytes_total / ITERS;
        let arc_avg_calls = arc_alloc_calls_total / ITERS;
        let arc_avg_bytes = arc_alloc_bytes_total / ITERS;

        println!(
            "[timeline bench N={n} k={BATCH_SIZE}] BEFORE: p50={legacy_p50:.1}us p95={legacy_p95:.1}us allocs={legacy_avg_calls}/batch bytes={legacy_avg_bytes}/batch | AFTER: p50={arc_p50:.1}us p95={arc_p95:.1}us allocs={arc_avg_calls}/batch bytes={arc_avg_bytes}/batch"
        );

        assert!(
            arc_avg_calls < legacy_avg_calls / 10,
            "expected >=10x fewer allocations at N={n}: before={legacy_avg_calls}, after={arc_avg_calls}"
        );
    }
}
