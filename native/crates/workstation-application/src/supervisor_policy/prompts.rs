use workstation_domain::model::truncate_chars;

pub fn partition_steers(steers: Vec<(String, String)>) -> (Vec<String>, Vec<String>) {
    let (non_interrupt, interrupt_items): (Vec<_>, Vec<_>) = steers
        .into_iter()
        .partition(|(_, txt)| !txt.starts_with("__INTERRUPT__"));
    let interrupt_texts: Vec<String> = interrupt_items
        .into_iter()
        .map(|(_, txt)| txt.trim_start_matches("__INTERRUPT__").to_string())
        .collect();
    let normal_texts: Vec<String> = non_interrupt.into_iter().map(|(_, t)| t).collect();
    (interrupt_texts, normal_texts)
}

pub fn build_repair_prompt(goal: &str, evidence: &str) -> String {
    let evidence_short = truncate_chars(evidence, 4200);
    format!(
        "Core 独立验收未通过（你的自报不能替代独立验证结果）。请根据以下证据修复根因并重新验证。\n原始目标：{}\n\n独立验收证据：\n{}\n\n注意：遵守所有保护路径约束，禁止通过篡改/删除测试断言或降低验收脚本来通过测试。完成后简要说明根因与修复点。",
        truncate_chars(goal, 1500),
        evidence_short
    )
}

pub fn build_turn_prompt(
    objective: &str,
    next_prompt: &str,
    interrupt_texts: &[String],
    normal_texts: &[String],
    repair_evidence: Option<&str>,
) -> String {
    if !interrupt_texts.is_empty() {
        format!(
            "用户要求打断重来。请立即按以下最新指令调整实现（不要继续旧方向）：\n{}",
            interrupt_texts.join("\n")
        )
    } else if !normal_texts.is_empty() {
        if let Some(ev) = repair_evidence {
            format!(
                "用户插话指令（优先遵守）：\n{}\n\n当前仍有待通过的独立验收信息供参考：\n{}",
                normal_texts.join("\n\n"),
                truncate_chars(ev, 2000)
            )
        } else {
            normal_texts.join("\n\n")
        }
    } else if let Some(ev) = repair_evidence {
        build_repair_prompt(objective, ev)
    } else {
        next_prompt.to_string()
    }
}

pub fn is_plan_write_blocked(plan_mode: bool, plan_phase: Option<&str>) -> bool {
    plan_mode && matches!(plan_phase, Some("planning" | "awaiting_plan_approval"))
}

pub fn is_in_planning_phase(plan_mode: bool, plan_phase: Option<&str>) -> bool {
    plan_mode && plan_phase == Some("planning")
}

pub fn build_plan_mode_prompt(base_prompt: &str, revision_feedback: Option<&str>) -> String {
    let header = "[只读规划模式 / READ-ONLY PLAN MODE]\n\
当前任务处于只读方案规划阶段。在用户明确批准计划之前，Supervisor 会拒绝所有文件写入与变更类 Shell 命令。\n\
请只使用只读工具/命令调研代码库，产出清晰的分步实施计划（涉及模块、改动点、风险与验证方案），不要尝试修改工作区文件。";
    if let Some(fb) = revision_feedback.map(str::trim).filter(|s| !s.is_empty()) {
        format!(
            "{header}\n\n用户对上一版计划提出了以下修改意见，请据此重新审视并更新分步计划（仍保持只读，不修改文件）：\n{fb}\n\n原始任务目标：\n{}",
            truncate_chars(base_prompt, 4000)
        )
    } else {
        format!("{header}\n\n任务目标：\n{base_prompt}")
    }
}

pub fn build_plan_approved_prompt(objective: &str) -> String {
    format!(
        "用户已批准上述执行计划，只读写入限制现已解除。请按照已确认的计划开始实施代码改动并完成验证。\n\n原始任务目标：\n{}",
        truncate_chars(objective, 3000)
    )
}

pub fn parse_verify_commands_from_note(note: &str) -> Vec<String> {
    note.lines()
        .flat_map(|l| l.split(';'))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}
