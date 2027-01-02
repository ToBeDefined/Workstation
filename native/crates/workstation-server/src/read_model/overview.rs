use super::{phase_text_cn, phase_text_for_task};
use crate::AppState;
use crate::store::OverviewSnapshot;
use crate::types::*;
use serde_json::{Value, json};

pub async fn build_overview(state: &AppState, limit: i64, include_gates: bool) -> Value {
    build_overview_with_filter(
        state,
        limit,
        crate::store::ArchiveFilter::ActiveOnly,
        include_gates,
    )
    .await
}

pub(crate) async fn build_overview_with_filter(
    state: &AppState,
    limit: i64,
    archive_filter: crate::store::ArchiveFilter,
    include_gates: bool,
) -> Value {
    let snap = state
        .store
        .get_overview_snapshot_with_filter(limit, archive_filter)
        .await
        .unwrap_or_else(|_| OverviewSnapshot {
            tasks: Vec::new(),
            open_gates: Vec::new(),
            cost_known_tasks: std::collections::HashSet::new(),
        });
    build_overview_from_snapshot(&snap, include_gates, now_ms())
}

pub(crate) fn build_overview_from_snapshot(
    snap: &OverviewSnapshot,
    include_gates: bool,
    ts: i64,
) -> Value {
    let tasks = &snap.tasks;
    let open_gates: &[GateRecord] = if include_gates { &snap.open_gates } else { &[] };

    let mut attention = Vec::new();
    for g in open_gates {
        let sev = match g.risk_class.as_str() {
            "critical" => "critical",
            "high" => "high",
            _ => "medium",
        };
        let kind = if g.kind == "permission" {
            "gate"
        } else {
            g.kind.as_str()
        };
        attention.push(json!({
            "id": format!("att_{}", g.id), "kind": kind, "severity": sev,
            "title": g.title, "summary": g.summary, "gateId": g.id,
            "taskId": g.task_id, "actionDigest": g.action_digest, "revision": g.revision,
            "choices": g.choices, "riskClass": g.risk_class, "createdAt": g.created_at
        }));
    }

    let open_gate_task_ids: Vec<&str> = open_gates
        .iter()
        .filter_map(|g| g.task_id.as_deref())
        .collect();
    for t in tasks {
        if t.archived_at.is_none()
            && matches!(t.status.as_str(), "stagnated" | "budget_exhausted")
            && !open_gate_task_ids.contains(&t.id.as_str())
        {
            attention.push(json!({
                "id": format!("att_task_{}", t.id), "kind": if t.status == "stagnated" { "stagnation" } else { "budget" },
                "severity": "high", "title": if t.status == "stagnated" { format!("任务陷入停滞：{}", t.title) } else { format!("任务预算耗尽：{}", t.title) },
                "summary": format!("当前状态 {}，自动尝试 {} 轮。可打开驾驶舱查看假设账本并下发新指令。", phase_text_cn(&t.status), t.attempt),
                "taskId": t.id
            }));
        }
    }

    let mut running = 0i64;
    let mut done = 0i64;
    let mut failed = 0i64;
    let missions: Vec<Value> = tasks.iter().map(|t| {
        if t.archived_at.is_none() {
            match t.status.as_str() {
                "running" | "repairing" | "verifying" | "queued_lease" => running += 1,
                "done" => done += 1,
                "failed" | "cancelled" => failed += 1,
                _ => {}
            }
        }
        json!({
            "id": t.id, "taskId": t.id, "title": t.title, "objective": truncate_chars(&t.objective, 400),
            "status": t.status, "mode": t.mode, "driverKind": t.driver_kind,
            "model": t.model, "reasoningEffort": t.reasoning_effort,
            "autonomyProfile": t.autonomy_profile, "spentUsd": t.spent_usd,
            "costKnown": t.spent_usd > 0.0 || snap.cost_known_tasks.contains(&t.id),
            "attempt": t.attempt,
            "maxAttempts": t.max_attempts, "updatedAt": t.updated_at, "createdAt": t.created_at,
            "archivedAt": t.archived_at,
            "prProvider": t.pr_provider,
            "prUrl": t.pr_url,
            "prNumber": t.pr_number,
            "prHeadSha": t.pr_head_sha,
            "ciStatus": t.ci_status,
            "cwd": t.cwd, "effectiveCwd": t.effective_cwd, "poolSlotId": t.pool_slot_id,
            "threadId": t.thread_id, "planMode": t.plan_mode, "planPhase": t.plan_phase,
            "phaseText": phase_text_for_task(&t.status, t.plan_phase.as_deref())
        })
    }).collect();

    json!({
        "attention": { "total": attention.len(), "items": attention },
        "missions": missions,
        "openGates": open_gates,
        "stats": {
            "activeTasks": running,
            "openGates": open_gates.len(),
            "doneTasks": done,
            "failedTasks": failed,
            "attentionCount": open_gates.len(),
        },
        "ts": ts,
    })
}
