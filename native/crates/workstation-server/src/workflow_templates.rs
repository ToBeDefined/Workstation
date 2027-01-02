//! Reusable workflow template blueprints (draft + immutable published versions), builtin seeds,
//! and per-instance graph version snapshots history.

use crate::store::Store;
use crate::types::{RpcError, RpcResult, truncate_chars};
use crate::workflow::WorkflowSpec;
use serde_json::{Value, json};
use workstation_protocol::{
    GraphVersionEntry, TemplateSeedOwned, WorkflowArchiveTemplateResponse, WorkflowHistoryResponse,
    WorkflowTemplateDetailResponse, WorkflowTemplateListResponse,
    WorkflowTemplateVersionListResponse, WorkflowTemplateVersionResponse,
};

#[derive(Debug, Clone)]
pub struct TemplateSeed {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub category: &'static str,
    pub tags: Vec<&'static str>,
    pub spec: WorkflowSpec,
    pub note: &'static str,
}

fn build_spec(name: &str, max_parallel: usize, nodes: Vec<Value>) -> WorkflowSpec {
    WorkflowSpec {
        name: Some(name.to_string()),
        max_parallel: Some(max_parallel),
        graph_version: 1,
        nodes: nodes
            .into_iter()
            .map(crate::workflow::node_from_json)
            .collect(),
    }
}

pub(crate) fn builtin_template_seeds() -> Vec<TemplateSeed> {
    vec![
        TemplateSeed {
            id: "wft-builtin-delivery",
            name: "标准双阶段交付",
            description: "智能体实现需求 + 独立命令复验锚点（复验命令留空则自动继承父任务验收命令或目录探测命令），失败节点支持配置自动重试。",
            category: "delivery",
            tags: vec!["通用", "独立验收", "开箱即用"],
            spec: build_spec(
                "标准双阶段交付",
                3,
                vec![
                    json!({
                        "id": "impl", "title": "理解与代码实现", "kind": "agent",
                        "goal": "理解仓库结构、现有测试与编码约定，完成以下任务目标的代码实现并自测：\n{{goal}}",
                        "timeoutSec": 2700, "autoRetry": 0, "origin": "builtin"
                    }),
                    json!({
                        "id": "verify", "title": "独立命令复验", "kind": "command",
                        "command": null, "verifyCommands": [], "dependsOn": ["impl"],
                        "timeoutSec": 900, "autoRetry": 1, "locked": true, "origin": "builtin"
                    }),
                ],
            ),
            note: "内置标准交付基准 v1",
        },
        TemplateSeed {
            id: "wft-builtin-ios-feature",
            name: "iOS 特性全链路交付",
            description: "Agent 实现 → 并行单元测试与只读代码审查 → iOS 构建安装与 UI 自动化验收。单元测试未填固定命令时继承父级验收命令；移动端可在 Inspector 补充 scheme/bundleId 与断言步骤。",
            category: "ios",
            tags: vec!["iOS", "模拟器", "UI验收"],
            spec: build_spec(
                "iOS 特性全链路交付",
                3,
                vec![
                    json!({
                        "id": "impl", "title": "iOS 特性代码实现", "kind": "agent",
                        "goal": "遵循该 iOS 工程既有架构（UIKit/SwiftUI/模块化）实现以下特性，补充必要单元测试并保证编译通过：\n{{goal}}",
                        "timeoutSec": 2700, "origin": "builtin"
                    }),
                    json!({
                        "id": "unit_test", "title": "单元测试独立复验", "kind": "command",
                        "command": null, "verifyCommands": [], "dependsOn": ["impl"],
                        "timeoutSec": 1800, "autoRetry": 1, "origin": "builtin"
                    }),
                    json!({
                        "id": "code_review", "title": "独立代码审查", "kind": "agent",
                        "goal": "只读审查针对以下需求的代码改动，重点检查内存/引用循环、线程安全、主线程 UI 调用、兼容性与边界条件。输出具体问题清单与修复建议（若无问题明确给出通过结论）。\n需求背景：{{goal}}",
                        "dependsOn": ["impl"], "optional": true, "timeoutSec": 1200, "autoRetry": 0, "origin": "builtin"
                    }),
                    json!({
                        "id": "ios_ui_verify", "title": "iOS 构建安装与 UI 自动化验收", "kind": "mobile",
                        "mobile": { "platform": "ios", "steps": [] },
                        "dependsOn": ["unit_test", "code_review"], "timeoutSec": 2400, "autoRetry": 1, "locked": true, "origin": "builtin"
                    }),
                ],
            ),
            note: "内置 iOS 全链路模板 v1",
        },
        TemplateSeed {
            id: "wft-builtin-android-feature",
            name: "Android 特性全链路交付",
            description: "Agent 实现 → Gradle/单元测试独立复验 → Android 构建安装与 UI 自动化验收（默认继承父级验收命令，移动端参数可在 Inspector 调整）。",
            category: "android",
            tags: vec!["Android", "Gradle", "模拟器"],
            spec: build_spec(
                "Android 特性全链路交付",
                3,
                vec![
                    json!({
                        "id": "impl", "title": "Android 特性代码实现", "kind": "agent",
                        "goal": "遵循该 Android 工程既有架构与 Kotlin 编码规范实现以下特性，补充必要单元测试并保证编译通过：\n{{goal}}",
                        "timeoutSec": 2700, "origin": "builtin"
                    }),
                    json!({
                        "id": "unit_test", "title": "Gradle 单元测试复验", "kind": "command",
                        "command": null, "verifyCommands": [], "dependsOn": ["impl"],
                        "timeoutSec": 1800, "autoRetry": 1, "origin": "builtin"
                    }),
                    json!({
                        "id": "android_ui_verify", "title": "Android 模拟器安装与 UI 验收", "kind": "mobile",
                        "mobile": { "platform": "android", "steps": [] },
                        "dependsOn": ["unit_test"], "timeoutSec": 2400, "autoRetry": 1, "locked": true, "origin": "builtin"
                    }),
                ],
            ),
            note: "内置 Android 全链路模板 v1",
        },
        TemplateSeed {
            id: "wft-builtin-multi-repo",
            name: "多仓并行改造与集成验收",
            description: "两条独立模块改造与验证分支并行推进，最后汇入跨仓集成契约验收。使用前建议在 Inspector 为并行节点设置各自子仓相对目录（cwd），避免目录互斥串行。",
            category: "fullstack",
            tags: vec!["多仓", "并行分支", "契约验收"],
            spec: build_spec(
                "多仓并行改造与集成验收",
                4,
                vec![
                    json!({
                        "id": "impl_a", "title": "模块 A 并行改造", "kind": "agent",
                        "goal": "负责模块 A 范围内的改造与自测（背景：{{goal}}）。只修改本模块职责相关代码。",
                        "timeoutSec": 2700, "origin": "builtin"
                    }),
                    json!({
                        "id": "impl_b", "title": "模块 B 并行改造", "kind": "agent",
                        "goal": "负责模块 B 范围内的改造与自测（背景：{{goal}}）。只修改本模块职责相关代码。",
                        "timeoutSec": 2700, "origin": "builtin"
                    }),
                    json!({
                        "id": "check_a", "title": "模块 A 独立验证", "kind": "command",
                        "command": null, "dependsOn": ["impl_a"], "timeoutSec": 1200, "autoRetry": 1, "origin": "builtin"
                    }),
                    json!({
                        "id": "check_b", "title": "模块 B 独立验证", "kind": "command",
                        "command": null, "dependsOn": ["impl_b"], "timeoutSec": 1200, "autoRetry": 1, "origin": "builtin"
                    }),
                    json!({
                        "id": "integration_verify", "title": "跨仓集成契约验收", "kind": "command",
                        "command": null, "dependsOn": ["check_a", "check_b"], "timeoutSec": 1800, "autoRetry": 1, "locked": true, "origin": "builtin"
                    }),
                ],
            ),
            note: "内置多仓并行模板 v1",
        },
        TemplateSeed {
            id: "wft-builtin-diagnose-fix",
            name: "故障诊断与自愈回归闭环",
            description: "先复现与根因诊断 → 最小修复 → 并行回归命令复验与边界补测 → 交付前人工确认门禁（不需要人工卡点时可删除 gate 节点）。",
            category: "delivery",
            tags: vec!["排障", "根因分析", "人工审批"],
            spec: build_spec(
                "故障诊断与自愈回归闭环",
                3,
                vec![
                    json!({
                        "id": "diagnose", "title": "复现与根因诊断", "kind": "agent",
                        "goal": "针对以下问题现象编写最小复现或收集日志证据，定位真实根因（区分假设与已证实结论），暂不做大范围重构：\n{{goal}}",
                        "timeoutSec": 1800, "origin": "builtin"
                    }),
                    json!({
                        "id": "fix", "title": "根因修复实现", "kind": "agent",
                        "goal": "基于上游根因诊断结论实施最小侵入修复，并补充防回归测试：\n背景问题：{{goal}}",
                        "dependsOn": ["diagnose"], "timeoutSec": 2700, "origin": "builtin"
                    }),
                    json!({
                        "id": "regression_test", "title": "独立回归命令复验", "kind": "command",
                        "command": null, "dependsOn": ["fix"], "timeoutSec": 1200, "autoRetry": 1, "locked": true, "origin": "builtin"
                    }),
                    json!({
                        "id": "edge_probe", "title": "边界条件与回归补测", "kind": "agent",
                        "goal": "围绕本次修复点设计并执行边界条件/异常路径测试，发现新问题直接修复并自测（背景：{{goal}}）。",
                        "dependsOn": ["fix"], "optional": true, "timeoutSec": 1500, "origin": "builtin"
                    }),
                    json!({
                        "id": "release_gate", "title": "交付前人工确认", "kind": "gate",
                        "goal": "请确认根因修复、回归测试与边界补测结果满足预期，是否批准放行本次交付？",
                        "dependsOn": ["regression_test", "edge_probe"], "timeoutSec": 3600, "origin": "builtin"
                    }),
                ],
            ),
            note: "内置故障自愈闭环模板 v1",
        },
        TemplateSeed {
            id: "wft-builtin-security-review",
            name: "安全审计与加固复验",
            description: "威胁建模 → 并行依赖/命令安全检查与深度代码安全审查 → 漏洞修复加固 → 锁定安全回归验收锚点。",
            category: "review",
            tags: vec!["安全", "审计", "加固"],
            spec: build_spec(
                "安全审计与加固复验",
                3,
                vec![
                    json!({
                        "id": "threat_model", "title": "攻击面梳理与威胁建模", "kind": "agent",
                        "goal": "围绕以下范围梳理攻击面与信任边界（鉴权、输入校验、密钥/令牌存储、依赖漏洞、网络安全、反序列化）：\n{{goal}}",
                        "timeoutSec": 1800, "origin": "builtin"
                    }),
                    json!({
                        "id": "sec_scan", "title": "命令级安全检查", "kind": "command",
                        "command": null, "dependsOn": ["threat_model"], "timeoutSec": 1200, "autoRetry": 1, "origin": "builtin"
                    }),
                    json!({
                        "id": "sec_audit", "title": "深度代码安全审查", "kind": "agent",
                        "goal": "只读深入审查代码中的可利用安全缺陷，给出文件位置、触发路径与修复方案，不要修改代码（范围：{{goal}}）。",
                        "dependsOn": ["threat_model"], "optional": true, "timeoutSec": 1500, "origin": "builtin"
                    }),
                    json!({
                        "id": "remediate", "title": "漏洞修复与加固", "kind": "agent",
                        "goal": "根据上游安全扫描与审查结论实施加固修复，补充安全回归测试（背景：{{goal}}）。",
                        "dependsOn": ["sec_scan", "sec_audit"], "timeoutSec": 2700, "origin": "builtin"
                    }),
                    json!({
                        "id": "sec_recheck", "title": "安全加固独立复验", "kind": "command",
                        "command": null, "dependsOn": ["remediate"], "timeoutSec": 1200, "autoRetry": 1, "locked": true, "origin": "builtin"
                    }),
                ],
            ),
            note: "内置安全审计模板 v1",
        },
    ]
}

pub use workstation_application::workflow_policy::complete_layout;
pub use workstation_protocol::dto::TemplateInput;

impl Store {
    pub(crate) async fn seed_builtin_templates(&self) -> RpcResult<usize> {
        let seeds: Vec<TemplateSeedOwned> = builtin_template_seeds()
            .into_iter()
            .map(|s| TemplateSeedOwned {
                id: s.id.to_string(),
                name: s.name.to_string(),
                description: s.description.to_string(),
                category: s.category.to_string(),
                tags: s.tags.into_iter().map(str::to_string).collect(),
                spec: s.spec,
                note: s.note.to_string(),
            })
            .collect();
        self.repos
            .templates
            .seed_builtin_templates(seeds)
            .await
            .map_err(Into::into)
    }

    pub(crate) async fn list_templates(
        &self,
        category: Option<String>,
        query: Option<String>,
        include_archived: bool,
        limit: i64,
        offset: i64,
    ) -> RpcResult<WorkflowTemplateListResponse> {
        self.repos
            .templates
            .list_templates(category, query, include_archived, limit, offset)
            .await
            .map_err(Into::into)
    }

    pub(crate) async fn get_template(
        &self,
        id: &str,
    ) -> RpcResult<Option<WorkflowTemplateDetailResponse>> {
        self.repos
            .templates
            .get_template(id)
            .await
            .map_err(Into::into)
    }

    pub(crate) async fn create_template(
        &self,
        input: TemplateInput,
    ) -> RpcResult<WorkflowTemplateDetailResponse> {
        self.repos
            .templates
            .create_template(input)
            .await
            .map_err(Into::into)
    }

    pub(crate) async fn list_template_versions(
        &self,
        template_id: &str,
        limit: i64,
        offset: i64,
    ) -> RpcResult<WorkflowTemplateVersionListResponse> {
        self.repos
            .templates
            .list_template_versions(template_id, limit, offset)
            .await
            .map_err(Into::into)
    }

    pub(crate) async fn get_template_version(
        &self,
        template_id: &str,
        version: i64,
    ) -> RpcResult<Option<WorkflowTemplateVersionResponse>> {
        self.repos
            .templates
            .get_template_version(template_id, version)
            .await
            .map_err(Into::into)
    }

    pub(crate) async fn archive_template(
        &self,
        id: &str,
        archived: bool,
    ) -> RpcResult<WorkflowArchiveTemplateResponse> {
        self.repos
            .templates
            .archive_template(id, archived)
            .await
            .map_err(Into::into)
    }

    pub(crate) async fn duplicate_template(
        &self,
        id: &str,
        name: Option<String>,
        version: Option<i64>,
    ) -> RpcResult<WorkflowTemplateDetailResponse> {
        let id_c = id.to_string();
        let src = self
            .get_template(&id_c)
            .await?
            .ok_or_else(|| RpcError::not_found(format!("源模板不存在: {}", id_c)))?;
        let t = src.template;
        let mut spec_val = t.published_spec.clone();
        let mut layout_val = t.layout.clone();

        if let Some(v) = version {
            let vv = self
                .get_template_version(&id_c, v)
                .await?
                .ok_or_else(|| RpcError::not_found(format!("模板版本 v{} 不存在", v)))?;
            spec_val = vv.spec;
            layout_val = vv.layout;
        } else if spec_val.is_null() && !t.draft.is_null() {
            spec_val = t.draft.get("spec").cloned().unwrap_or(Value::Null);
            layout_val = t.draft.get("layout").cloned().unwrap_or(Value::Null);
        }
        let spec: WorkflowSpec = serde_json::from_value(spec_val)
            .map_err(|e| RpcError::internal(format!("源模板 spec 解析失败: {}", e)))?;
        let new_name = name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("{} 副本", t.name));
        self.create_template(TemplateInput {
            name: Some(new_name),
            description: Some(truncate_chars(
                &format!("{}（另存自 {}）", t.description, id_c),
                1900,
            )),
            category: Some(t.category),
            tags: Some(t.tags),
            spec: Some(spec),
            layout: Some(layout_val),
            publish: Some(true),
            note: Some(format!("另存自模板 {}", id_c)),
            ..Default::default()
        })
        .await
    }

    pub(crate) async fn resolve_workflow_template_spec(
        &self,
        template_id: &str,
        version: Option<i64>,
    ) -> RpcResult<(WorkflowSpec, i64)> {
        self.repos
            .templates
            .resolve_workflow_template_spec(template_id, version)
            .await
            .map_err(Into::into)
    }

    pub async fn record_initial_workflow_graph_version(
        &self,
        task_id: &str,
        spec: &WorkflowSpec,
        actor: &str,
        reason: &str,
    ) -> RpcResult<()> {
        self.repos
            .templates
            .record_initial_workflow_graph_version(task_id, spec.clone(), actor, reason)
            .await
            .map_err(Into::into)
    }

    pub async fn list_workflow_graph_history(
        &self,
        task_id: &str,
        limit: i64,
    ) -> RpcResult<WorkflowHistoryResponse> {
        self.repos
            .templates
            .list_workflow_graph_history(task_id, limit)
            .await
            .map_err(Into::into)
    }

    pub async fn get_workflow_graph_version_entry(
        &self,
        task_id: &str,
        graph_version: i64,
    ) -> RpcResult<Option<GraphVersionEntry>> {
        self.repos
            .templates
            .get_workflow_graph_version_entry(task_id, graph_version)
            .await
            .map_err(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::validate_dag;
    use workstation_application::workflow_policy::preflight_template_errors;

    #[test]
    fn builtin_seeds_are_valid_and_error_free() {
        let seeds = builtin_template_seeds();
        assert_eq!(seeds.len(), 6);
        let mut ids = std::collections::HashSet::new();
        for s in &seeds {
            assert!(ids.insert(s.id), "unique seed id {}", s.id);
            assert!(validate_dag(&s.spec).is_ok(), "seed {} dag invalid", s.id);
            let pre = preflight_template_errors(&s.spec);
            assert!(
                pre.is_ok(),
                "seed {} preflight failed: {:?}",
                s.id,
                pre.err()
            );
        }
    }

    #[test]
    fn complete_layout_preserves_user_pos_fills_missing_and_drops_stale() {
        let spec = build_spec(
            "T",
            2,
            vec![
                json!({ "id": "a", "title": "A", "kind": "command", "command": "true" }),
                json!({ "id": "b", "title": "B", "kind": "command", "command": "true", "dependsOn": ["a"] }),
                json!({ "id": "c", "title": "C", "kind": "command", "command": "true", "dependsOn": ["b"] }),
            ],
        );
        let input = json!({ "nodes": { "a": { "x": 500.0, "y": 600.0 }, "stale": { "x": 1, "y": 2 } }, "zoom": 99.0 });
        let out = complete_layout(Some(&input), &spec);
        assert_eq!(out["nodes"]["a"]["x"], 500.0);
        assert_eq!(out["nodes"]["a"]["y"], 600.0);
        assert!(
            out["nodes"].get("stale").is_none(),
            "stale node layout key must be dropped"
        );
        assert!(out["nodes"].get("b").is_some() && out["nodes"].get("c").is_some());
        assert_eq!(out["zoom"], 2.0, "zoom clamped to upper bound 2.0");
    }
}
