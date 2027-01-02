use crate::types::GateChoice;
use crate::ui_kit::BtnKind;

pub fn is_high_or_critical_risk(risk_class: &str) -> bool {
    matches!(
        risk_class.trim().to_ascii_lowercase().as_str(),
        "high" | "critical"
    )
}

pub fn risk_class_label(risk_class: &str) -> &'static str {
    match risk_class.trim().to_ascii_lowercase().as_str() {
        "critical" => "严重风险操作",
        "high" => "高风险操作",
        "medium" => "中风险操作",
        "low" => "低风险操作",
        _ => "需要人工审批",
    }
}

pub fn risk_class_tone(risk_class: &str) -> &'static str {
    match risk_class.trim().to_ascii_lowercase().as_str() {
        "high" | "critical" => "bad",
        "medium" => "warn",
        _ => "accent",
    }
}

fn known_gate_choice_label(choice_id: &str) -> Option<&'static str> {
    match choice_id.trim().to_ascii_lowercase().as_str() {
        "allow_once" | "allow" | "approve" | "approve_once" | "yes" => Some("批准一次"),
        "allow_for_task" | "allow_task" | "approve_for_task" | "allow_similar_for_task" => {
            Some("本任务内同类自动允许")
        }
        "allow_session" | "allow_for_session" => Some("当前会话内自动允许"),
        "allow_workspace" | "allow_project" => Some("当前工程内自动允许"),
        "allow_always" | "always_allow" | "always" => Some("始终自动允许同类操作"),
        "deny" | "reject" | "reject_once" | "deny_once" | "no" => Some("拒绝"),
        "deny_always" | "reject_always" => Some("始终拒绝"),
        "cancel" | "abort" => Some("取消"),
        "submit_input" | "submit" => Some("提交输入"),
        "provide_and_retry" => Some("补充命令后重验"),
        "approve_implement" => Some("批准并开始实现"),
        "revise_plan" => Some("修改计划"),
        "skip_verify" => Some("跳过验证"),
        "continue_more" | "continue" => Some("继续执行"),
        "stop" => Some("停止"),
        _ => None,
    }
}

fn looks_like_raw_enum(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty()
        && t.is_ascii()
        && t.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
        && (t.contains('_') || known_gate_choice_label(t).is_some())
}

pub fn gate_choice_label(choice_id: &str, server_label: Option<&str>) -> String {
    if let Some(lbl) = server_label.map(str::trim).filter(|s| !s.is_empty()) {
        if !looks_like_raw_enum(lbl) {
            return lbl.to_string();
        }
        if let Some(mapped) = known_gate_choice_label(lbl) {
            return mapped.to_string();
        }
    }
    if let Some(mapped) = known_gate_choice_label(choice_id) {
        return mapped.to_string();
    }
    let trimmed = choice_id.trim();
    if trimmed.is_empty() {
        "已处理".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn gate_choice_scope_hint(choice_id: &str) -> &'static str {
    match choice_id.trim().to_ascii_lowercase().as_str() {
        "allow_for_task" | "allow_task" | "approve_for_task" | "allow_similar_for_task" => {
            "在当前任务结束前，同类操作将不再逐次弹窗确认"
        }
        "allow_session" | "allow_for_session" => "在当前会话期间自动放行同类操作",
        "allow_workspace" | "allow_project" => "在当前工程目录下自动放行同类操作",
        "allow_always" | "always_allow" | "always" => {
            "后续所有任务中的同类操作均自动放行，请谨慎授权"
        }
        _ => "扩大当前门禁的自动授权范围，请确认后选择",
    }
}

pub fn format_gate_resolved_toast(choice_id: &str, choice_label: Option<&str>) -> String {
    let label = gate_choice_label(choice_id, choice_label);
    format!("门禁已裁决（{label}）")
}

pub fn format_gate_resolved_timeline(choice_id: &str, choice_label: Option<&str>) -> String {
    let label = gate_choice_label(choice_id, choice_label);
    format!("选择：{label}")
}

pub fn format_gate_summary(summary: &str, risk_class: &str) -> String {
    let raw = summary.trim();
    if raw.is_empty() {
        return String::new();
    }

    let kept: Vec<&str> = raw
        .split('·')
        .map(str::trim)
        .filter(|seg| !seg.is_empty())
        .filter(|seg| !seg.starts_with("风险等级"))
        .filter(|seg| !seg.starts_with("动作指纹"))
        .collect();

    if !kept.is_empty() {
        return kept.join(" · ");
    }

    match risk_class.trim().to_ascii_lowercase().as_str() {
        "critical" => "该操作属于严重风险动作，需要人工确认。".to_string(),
        "high" => "该操作属于高风险动作，需要人工确认。".to_string(),
        "medium" => "该操作存在一定风险，请确认后继续。".to_string(),
        _ => "该操作需要人工确认后继续。".to_string(),
    }
}

pub fn is_deny_choice(choice_id: &str, label: &str) -> bool {
    let id_low = choice_id.trim().to_ascii_lowercase();
    let lbl_low = label.trim().to_ascii_lowercase();
    id_low.contains("deny")
        || id_low.contains("reject")
        || id_low == "cancel"
        || id_low == "abort"
        || id_low == "no"
        || label.contains('拒')
        || lbl_low.contains("deny")
        || lbl_low.contains("reject")
}

pub fn is_single_use_allow(choice_id: &str, label: &str) -> bool {
    let id_low = choice_id.trim().to_ascii_lowercase();
    matches!(
        id_low.as_str(),
        "allow_once" | "allow" | "approve" | "approve_once" | "yes"
    ) || label.contains("一次")
}

pub fn is_broad_auto_allow(choice_id: &str, label: &str) -> bool {
    if is_deny_choice(choice_id, label) || is_single_use_allow(choice_id, label) {
        return false;
    }
    let id_low = choice_id.trim().to_ascii_lowercase();
    id_low.contains("always")
        || id_low.contains("for_task")
        || id_low.contains("_task")
        || id_low.contains("session")
        || id_low.contains("workspace")
        || id_low.contains("project")
        || id_low.contains("similar")
        || id_low.contains("auto")
        || label.contains("本任务")
        || label.contains("同类")
        || label.contains("始终")
        || label.contains("总是")
        || label.contains("自动")
        || label.contains("会话")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateChoiceAction {
    pub id: String,
    pub label: String,
    pub kind: BtnKind,
    pub scope_hint: Option<&'static str>,
    pub rule_prefixes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateChoiceGroups {
    pub immediate: Vec<GateChoiceAction>,
    pub disclosure: Vec<GateChoiceAction>,
}

pub fn partition_gate_choices(
    risk_class: &str,
    raw_choices: &[GateChoice],
    recommended: Option<&str>,
) -> GateChoiceGroups {
    let mut choices = raw_choices.to_vec();
    if choices.is_empty() {
        choices = vec![
            GateChoice {
                id: "allow_once".into(),
                label: "批准一次".into(),
                rule_prefixes: Vec::new(),
            },
            GateChoice {
                id: "deny".into(),
                label: "拒绝".into(),
                rule_prefixes: Vec::new(),
            },
        ];
    }

    let high_risk = is_high_or_critical_risk(risk_class);

    // Promote recommended choice to front only if it is NOT a broad auto-allow on a high/critical gate.
    if let Some(rec) = recommended
        && let Some(pos) = choices.iter().position(|c| c.id == rec || c.label == rec)
    {
        let candidate = &choices[pos];
        let candidate_label = gate_choice_label(&candidate.id, Some(&candidate.label));
        if !(high_risk && is_broad_auto_allow(&candidate.id, &candidate_label))
            && !is_deny_choice(&candidate.id, &candidate_label)
        {
            let rc = choices.remove(pos);
            choices.insert(0, rc);
        }
    }

    let mut immediate = Vec::new();
    let mut disclosure = Vec::new();

    if high_risk {
        let mut single_allow: Option<GateChoiceAction> = None;
        let mut denies: Vec<GateChoiceAction> = Vec::new();
        let mut others: Vec<GateChoiceAction> = Vec::new();

        for ch in choices {
            let label = gate_choice_label(&ch.id, Some(&ch.label));
            if is_deny_choice(&ch.id, &label) {
                denies.push(GateChoiceAction {
                    id: ch.id,
                    label,
                    kind: BtnKind::Danger,
                    scope_hint: None,
                    rule_prefixes: ch.rule_prefixes,
                });
            } else if is_broad_auto_allow(&ch.id, &label) {
                let hint = gate_choice_scope_hint(&ch.id);
                disclosure.push(GateChoiceAction {
                    id: ch.id,
                    label,
                    kind: BtnKind::Secondary,
                    scope_hint: Some(hint),
                    rule_prefixes: ch.rule_prefixes,
                });
            } else if is_single_use_allow(&ch.id, &label) && single_allow.is_none() {
                single_allow = Some(GateChoiceAction {
                    id: ch.id,
                    label,
                    kind: BtnKind::Primary,
                    scope_hint: None,
                    rule_prefixes: ch.rule_prefixes,
                });
            } else {
                others.push(GateChoiceAction {
                    id: ch.id,
                    label,
                    kind: BtnKind::Secondary,
                    scope_hint: None,
                    rule_prefixes: ch.rule_prefixes,
                });
            }
        }

        if let Some(sa) = single_allow {
            immediate.push(sa);
            // Any extra non-deny choices beyond single-use allow move to disclosure on high/critical gates.
            for mut extra in others {
                extra.kind = BtnKind::Secondary;
                extra.scope_hint = Some(gate_choice_scope_hint(&extra.id));
                disclosure.push(extra);
            }
        } else if !others.is_empty() {
            // Custom gate (e.g. input_request / verify_required) without an explicit allow_once:
            // promote only the first non-broad choice to Primary.
            let mut first = others.remove(0);
            first.kind = BtnKind::Primary;
            immediate.push(first);
            for mut extra in others {
                extra.kind = BtnKind::Secondary;
                extra.scope_hint = Some(gate_choice_scope_hint(&extra.id));
                disclosure.push(extra);
            }
        }

        immediate.extend(denies);
    } else {
        let mut has_primary = false;
        // Prefer single-use allow as Primary if present.
        if let Some(pos) = choices.iter().position(|c| {
            let lbl = gate_choice_label(&c.id, Some(&c.label));
            is_single_use_allow(&c.id, &lbl)
        }) && pos > 0
        {
            let first_lbl = gate_choice_label(&choices[0].id, Some(&choices[0].label));
            if is_broad_auto_allow(&choices[0].id, &first_lbl) {
                let sa = choices.remove(pos);
                choices.insert(0, sa);
            }
        }

        for ch in choices {
            let label = gate_choice_label(&ch.id, Some(&ch.label));
            let id_low = ch.id.trim().to_ascii_lowercase();
            let is_workspace_rule_choice =
                matches!(id_low.as_str(), "allow_workspace" | "allow_project")
                    || !ch.rule_prefixes.is_empty();
            if is_workspace_rule_choice && !is_deny_choice(&ch.id, &label) {
                let hint = gate_choice_scope_hint(&ch.id);
                disclosure.push(GateChoiceAction {
                    id: ch.id,
                    label,
                    kind: BtnKind::Secondary,
                    scope_hint: Some(hint),
                    rule_prefixes: ch.rule_prefixes,
                });
                continue;
            }
            let kind = if is_deny_choice(&ch.id, &label) {
                BtnKind::Danger
            } else if is_broad_auto_allow(&ch.id, &label) {
                BtnKind::Secondary
            } else if !has_primary {
                has_primary = true;
                BtnKind::Primary
            } else {
                BtnKind::Secondary
            };
            immediate.push(GateChoiceAction {
                id: ch.id,
                label,
                kind,
                scope_hint: None,
                rule_prefixes: ch.rule_prefixes,
            });
        }
    }

    GateChoiceGroups {
        immediate,
        disclosure,
    }
}
