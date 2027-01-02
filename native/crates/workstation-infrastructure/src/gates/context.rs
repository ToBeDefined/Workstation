use serde_json::Value;
use workstation_application::ports::{GateContext, GateOption};

/// Parse legacy rows field by field. An invalid flag never grants approval
/// or discards unrelated fields (such as a driver's cancellation id).
pub(super) fn decode(raw: &str) -> GateContext {
    let Ok(value) = serde_json::from_str::<Value>(raw) else {
        return GateContext::default();
    };
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(str::to_owned);
    let choices = value["choiceMap"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, opt)| {
            (
                key.clone(),
                GateOption {
                    is_allow: opt["isAllow"].as_bool().unwrap_or(false),
                    kind: text(opt, "kind").unwrap_or_default(),
                    option_id: text(opt, "optionId"),
                },
            )
        })
        .collect();
    GateContext {
        node_id: text(&value, "nodeId"),
        reason: text(&value, "reason"),
        is_secret: value["isSecret"].as_bool().unwrap_or(false),
        has_prefill: value.get("prefill").is_some(),
        workflow_budget: value["workflowBudget"].as_bool().unwrap_or(false),
        ui_request_id: text(&value, "uiRequestId"),
        choices,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_flags_are_not_approvals() {
        let ctx = decode(
            r#"{"uiRequestId":"abc","workflowBudget":1,"choiceMap":{"x":{"isAllow":"true","optionId":"7"}}}"#,
        );
        assert!(!ctx.workflow_budget);
        assert_eq!(ctx.ui_request_id.as_deref(), Some("abc"));
        assert!(!ctx.choices["x"].is_allow);
        assert_eq!(ctx.choices["x"].option_id.as_deref(), Some("7"));
        assert_eq!(decode("invalid"), GateContext::default());
    }
}
