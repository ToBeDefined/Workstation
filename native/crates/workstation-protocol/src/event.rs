pub const TASK_DONE_KIND: &str = "task_done";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct OutboxPayload(pub Value);

impl OutboxPayload {
    pub fn as_value(&self) -> &Value {
        &self.0
    }

    pub fn to_value(&self) -> Value {
        self.0.clone()
    }

    pub fn into_value(self) -> Value {
        self.0
    }
}

impl From<Value> for OutboxPayload {
    fn from(value: Value) -> Self {
        Self(value)
    }
}

impl From<OutboxPayload> for Value {
    fn from(payload: OutboxPayload) -> Self {
        payload.0
    }
}

impl PartialEq<Value> for OutboxPayload {
    fn eq(&self, other: &Value) -> bool {
        &self.0 == other
    }
}

impl PartialEq<OutboxPayload> for Value {
    fn eq(&self, other: &OutboxPayload) -> bool {
        self == &other.0
    }
}

pub fn default_event_schema_version() -> i64 {
    1
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EventEnvelope {
    pub seq: i64,
    pub task_seq: i64,
    pub task_id: Option<String>,
    pub run_id: Option<String>,
    pub kind: String,
    pub ts: i64,
    #[serde(default = "default_event_schema_version")]
    pub schema_version: i64,
    pub payload: Value,
}
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TaskDonePayload {
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph_version: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempt: Option<i64>,
}

impl TaskDonePayload {
    pub fn new(summary: impl Into<String>) -> Self {
        Self {
            summary: summary.into(),
            graph_version: None,
            verification_kind: None,
            tree_hash: None,
            attempt: None,
        }
    }

    pub fn with_graph_version(mut self, gv: i64) -> Self {
        self.graph_version = Some(gv);
        self
    }

    pub fn with_verification_kind(mut self, kind: impl Into<String>) -> Self {
        self.verification_kind = Some(kind.into());
        self
    }

    pub fn with_tree_hash(mut self, h: impl Into<String>) -> Self {
        self.tree_hash = Some(h.into());
        self
    }

    pub fn with_attempt(mut self, attempt: i64) -> Self {
        self.attempt = Some(attempt);
        self
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(self)
            .unwrap_or_else(|_| serde_json::json!({ "summary": self.summary }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn outbox_payload_roundtrips_arbitrary_json_losslessly() {
        let samples = [
            json!({"a": 1, "nested": {"b": [true, null, "x"]}, "c": 1.5}),
            json!([]),
            json!("plain"),
            json!(42),
            Value::Null,
        ];
        for sample in samples {
            let payload = OutboxPayload::from(sample.clone());
            assert_eq!(serde_json::to_value(&payload).unwrap(), sample);
            let encoded = serde_json::to_string(&payload).unwrap();
            assert_eq!(serde_json::from_str::<Value>(&encoded).unwrap(), sample);
            assert_eq!(payload.as_value(), &sample);
            assert_eq!(payload.to_value(), sample);
            assert_eq!(Value::from(payload), sample);
        }
    }

    #[test]
    fn event_envelope_defaults_schema_version_to_one_when_omitted() {
        let raw = json!({
            "seq": 12,
            "taskSeq": 3,
            "taskId": "task-1",
            "runId": null,
            "kind": TASK_DONE_KIND,
            "ts": 1_700_000_000_000i64,
            "payload": { "summary": "ok" }
        });
        let env: EventEnvelope = serde_json::from_value(raw).unwrap();
        assert_eq!(env.seq, 12);
        assert_eq!(env.task_seq, 3);
        assert_eq!(env.task_id.as_deref(), Some("task-1"));
        assert_eq!(env.run_id, None);
        assert_eq!(env.kind, "task_done");
        assert_eq!(env.ts, 1_700_000_000_000);
        assert_eq!(env.schema_version, 1);

        let serialized = serde_json::to_value(&env).unwrap();
        assert_eq!(serialized["schemaVersion"], json!(1));
        assert_eq!(serialized["taskSeq"], json!(3));
        assert_eq!(serialized["taskId"], json!("task-1"));
    }

    #[test]
    fn event_envelope_preserves_explicit_schema_version() {
        let raw = json!({
            "seq": 1,
            "taskSeq": 1,
            "taskId": null,
            "runId": "run-9",
            "kind": "custom_event",
            "ts": 42,
            "schemaVersion": 2,
            "payload": {}
        });
        let env: EventEnvelope = serde_json::from_value(raw).unwrap();
        assert_eq!(env.schema_version, 2);
        assert_eq!(env.run_id.as_deref(), Some("run-9"));
    }

    #[test]
    fn task_done_payload_builders_and_to_value_omit_none_fields() {
        let minimal = TaskDonePayload::new("finished");
        let min_val = minimal.to_value();
        assert_eq!(min_val, json!({ "summary": "finished" }));
        assert!(min_val.get("graphVersion").is_none());
        assert!(min_val.get("verificationKind").is_none());
        assert!(min_val.get("treeHash").is_none());
        assert!(min_val.get("attempt").is_none());

        let full = TaskDonePayload::new("verified")
            .with_graph_version(5)
            .with_verification_kind("mobile")
            .with_tree_hash("deadbeef")
            .with_attempt(2);
        let full_val = full.to_value();
        assert_eq!(
            full_val,
            json!({
                "summary": "verified",
                "graphVersion": 5,
                "verificationKind": "mobile",
                "treeHash": "deadbeef",
                "attempt": 2,
            })
        );
        let round_tripped: TaskDonePayload = serde_json::from_value(full_val).unwrap();
        assert_eq!(round_tripped, full);
    }
}
