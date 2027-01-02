#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageState {
    Pending,
    Active,
    Done,
    Blocked,
    Failed,
}

pub const PIPELINE_STAGE_LABELS: [&str; 4] = ["方案设计", "编码实现", "独立验证", "交付发布"];

fn pipeline_hint_stage(h: &str) -> Option<usize> {
    if [
        "验证",
        "测试",
        "验收",
        "verify",
        "xcodebuild",
        "gradlew",
        "test -",
    ]
    .iter()
    .any(|k| h.contains(k))
    {
        return Some(2);
    }
    if [
        "git push",
        "推送",
        "门禁",
        "merge",
        "合并到",
        "交付",
        "draft mr",
    ]
    .iter()
    .any(|k| h.contains(k))
    {
        return Some(3);
    }
    if [
        "设计", "方案", "规划", "分析", "调研", "拆解", "plan", "design",
    ]
    .iter()
    .any(|k| h.contains(k))
    {
        return Some(0);
    }
    if [
        "实现",
        "编码",
        "重构",
        "自修复",
        "implement",
        "self-heal",
        "repair",
    ]
    .iter()
    .any(|k| h.contains(k))
    {
        return Some(1);
    }
    None
}

pub fn mission_pipeline(status: &str, hint: &str) -> [StageState; 4] {
    mission_pipeline_with_plan(status, hint, None)
}

pub fn mission_pipeline_with_plan(
    status: &str,
    hint: &str,
    plan_phase: Option<&str>,
) -> [StageState; 4] {
    use StageState::*;
    if plan_phase == Some("awaiting_plan_approval") {
        return [Blocked, Pending, Pending, Pending];
    }
    if plan_phase == Some("planning") && matches!(status, "ready" | "running" | "repairing") {
        return [Active, Pending, Pending, Pending];
    }
    let h = hint.to_lowercase();
    let idx = pipeline_hint_stage(&h);
    match status {
        "done" | "succeeded" | "completed" => [Done, Done, Done, Done],
        "verifying" => [Done, Done, Active, Pending],
        "repairing" => [Done, Active, Pending, Pending],
        "ready" => [Active, Pending, Pending, Pending],
        "queued" | "queued_lease" | "pending" | "" => [Pending, Pending, Pending, Pending],
        "failed" | "error" => {
            let i = idx.unwrap_or(1);
            std::array::from_fn(|s| {
                if s < i {
                    Done
                } else if s == i {
                    Failed
                } else {
                    Pending
                }
            })
        }
        "waiting_gate" | "paused" | "stagnated" => {
            let i = idx.unwrap_or(1);
            std::array::from_fn(|s| {
                if s < i {
                    Done
                } else if s == i {
                    Blocked
                } else {
                    Pending
                }
            })
        }
        _ => {
            let i = idx.unwrap_or(1);
            std::array::from_fn(|s| {
                if s < i {
                    Done
                } else if s == i {
                    Active
                } else {
                    Pending
                }
            })
        }
    }
}
