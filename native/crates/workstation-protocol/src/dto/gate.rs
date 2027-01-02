use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GateChoice {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rule_prefixes: Vec<String>,
}

impl GateChoice {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            rule_prefixes: Vec::new(),
        }
    }

    pub fn with_rule_prefixes(mut self, rule_prefixes: Vec<String>) -> Self {
        self.rule_prefixes = rule_prefixes;
        self
    }
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GateRecord {
    pub id: String,
    pub task_id: Option<String>,
    pub kind: String,
    pub status: String,
    pub title: String,
    pub summary: String,
    pub risk_class: String,
    pub action_digest: String,
    pub choices: Vec<GateChoice>,
    pub recommended: Option<String>,
    pub revision: i64,
    pub choice: Option<String>,
    pub created_at: i64,
    pub resolved_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_secret: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefill: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiline: Option<bool>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GateResolveRequest {
    pub gate_id: String,
    pub choice: String,
    #[serde(default, alias = "inputText", alias = "value", alias = "text")]
    pub note: Option<String>,
    #[serde(default)]
    pub expected_revision: Option<i64>,
    #[serde(default)]
    pub action_digest: Option<String>,
    #[serde(default)]
    pub idempotency_key: Option<String>,
}
#[derive(Debug, Clone)]
pub struct CreateGateInput {
    pub task_id: Option<String>,
    pub kind: String,
    pub title: String,
    pub summary: String,
    pub risk_class: String,
    pub action: Value,
    pub choices: Vec<GateChoice>,
    pub recommended: Option<String>,
    pub context: Value,
    pub idempotency_key: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PolicyRuleRecord {
    pub id: String,
    pub scope: String,
    pub workspace_root: String,
    pub program: String,
    pub prefix_tokens: Vec<String>,
    pub max_risk_class: String,
    pub created_at: i64,
    pub created_by: String,
}

impl PolicyRuleRecord {
    pub fn command_prefix_display(&self) -> String {
        if self.prefix_tokens.is_empty() {
            self.program.clone()
        } else {
            format!("{} {}", self.program, self.prefix_tokens.join(" "))
        }
    }
}
