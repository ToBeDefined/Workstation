use super::Store;
use crate::types::*;
use std::path::PathBuf;

fn format_canonical_path(canon: PathBuf) -> String {
    let s = canon.to_string_lossy().into_owned();
    if s.len() > 1 {
        s.trim_end_matches('/').to_string()
    } else {
        s
    }
}

#[cfg(test)]
fn canonical_workspace_root(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let canon = std::fs::canonicalize(trimmed).unwrap_or_else(|_| PathBuf::from(trimmed));
    format_canonical_path(canon)
}

async fn canonical_workspace_root_async(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let canon = tokio::fs::canonicalize(trimmed)
        .await
        .unwrap_or_else(|_| PathBuf::from(trimmed));
    format_canonical_path(canon)
}

impl Store {
    pub(crate) async fn list_policy_rules(
        &self,
        scope: Option<String>,
        workspace_root: Option<String>,
    ) -> RpcResult<Vec<PolicyRuleRecord>> {
        let scope_f = scope
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let ws_f = match workspace_root {
            Some(s) => {
                let norm = canonical_workspace_root_async(&s).await;
                if norm.is_empty() { None } else { Some(norm) }
            }
            None => None,
        };
        self.repos
            .policy_rules
            .list_policy_rules(scope_f, ws_f)
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn list_active_policy_rules_for_workspace(
        &self,
        workspace_root: &str,
    ) -> Vec<PolicyRuleRecord> {
        let ws = canonical_workspace_root_async(workspace_root).await;
        self.repos
            .policy_rules
            .list_active_policy_rules_for_workspace(&ws)
            .await
            .unwrap_or_default()
    }

    pub(crate) async fn add_policy_rule(
        &self,
        scope: &str,
        workspace_root: Option<&str>,
        program: &str,
        prefix_tokens: Vec<String>,
        max_risk_class: &str,
        created_by: &str,
    ) -> RpcResult<PolicyRuleRecord> {
        let scope_norm = scope.trim().to_ascii_lowercase();
        if !matches!(scope_norm.as_str(), "workspace" | "global") {
            return Err(RpcError::invalid("scope must be 'workspace' or 'global'"));
        }
        let ws_norm = if scope_norm == "workspace" {
            let ws = match workspace_root {
                Some(raw) => canonical_workspace_root_async(raw).await,
                None => String::new(),
            };
            if ws.is_empty() {
                return Err(RpcError::invalid(
                    "workspaceRoot is required for workspace-scoped policy rules",
                ));
            }
            ws
        } else {
            String::new()
        };
        let (prog_norm, tokens_clean) =
            workstation_application::policy::validate_policy_rule_spec(program, &prefix_tokens)
                .map_err(RpcError::invalid)?;
        let risk_norm = max_risk_class.trim().to_ascii_lowercase();
        if !matches!(risk_norm.as_str(), "low" | "medium") {
            return Err(RpcError::invalid(
                "maxRiskClass must be 'low' or 'medium' (high/critical cannot be allowlisted)",
            ));
        }
        let creator = if created_by.trim().is_empty() {
            "user".to_string()
        } else {
            truncate_chars(created_by.trim(), 128)
        };

        self.repos
            .policy_rules
            .upsert_policy_rule(
                &scope_norm,
                &ws_norm,
                &prog_norm,
                tokens_clean,
                &risk_norm,
                &creator,
            )
            .await
            .map_err(RpcError::from)
    }

    pub(crate) async fn delete_policy_rule(&self, id: &str) -> RpcResult<bool> {
        let rid = id.trim().to_string();
        if rid.is_empty() {
            return Err(RpcError::invalid("policy rule id required"));
        }
        let changed = self
            .repos
            .policy_rules
            .delete_policy_rule(&rid)
            .await
            .map_err(RpcError::from)?;
        if changed == 0 {
            return Err(RpcError::not_found("policy rule not found"));
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::hub::Hub;
    use crate::store::test_store;
    use std::sync::Arc;

    #[test]
    fn canonical_workspace_root_trims_slashes_and_canonicalizes_existing_dir() {
        assert_eq!(canonical_workspace_root(""), "");
        assert_eq!(canonical_workspace_root("   \t\n  "), "");
        assert_eq!(canonical_workspace_root("/"), "/");
        assert_eq!(
            canonical_workspace_root("  /nonexistent/workstation-dir///  "),
            "/nonexistent/workstation-dir"
        );

        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("repo");
        std::fs::create_dir_all(&nested).unwrap();
        let expected = std::fs::canonicalize(&nested)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let raw_with_slashes = format!("  {}///  ", nested.display());
        assert_eq!(canonical_workspace_root(&raw_with_slashes), expected);
    }

    #[tokio::test]
    async fn add_policy_rule_validates_scope_workspace_program_risk_and_dedup_upgrade() {
        let (dir, store) = test_store().await;
        let ws_path = dir.path().join("ws-a");
        std::fs::create_dir_all(&ws_path).unwrap();
        let ws_raw = format!(" {}/// ", ws_path.display());
        let ws_canon = canonical_workspace_root(&ws_raw);

        // Invalid scope
        let err = store
            .add_policy_rule(
                "project",
                Some(&ws_raw),
                "cargo",
                vec!["test".into()],
                "low",
                "alice",
            )
            .await
            .unwrap_err();
        assert_eq!(err.code, "INVALID_INPUT");

        // Workspace scope requires non-empty workspaceRoot
        let err = store
            .add_policy_rule(
                "workspace",
                None,
                "cargo",
                vec!["test".into()],
                "low",
                "alice",
            )
            .await
            .unwrap_err();
        assert_eq!(err.code, "INVALID_INPUT");

        let err = store
            .add_policy_rule(
                "workspace",
                Some("   "),
                "cargo",
                vec!["test".into()],
                "low",
                "alice",
            )
            .await
            .unwrap_err();
        assert_eq!(err.code, "INVALID_INPUT");

        // Empty or whitespace-containing program rejected
        let err = store
            .add_policy_rule("workspace", Some(&ws_raw), "   ", vec![], "low", "alice")
            .await
            .unwrap_err();
        assert_eq!(err.code, "INVALID_INPUT");

        let err = store
            .add_policy_rule(
                "workspace",
                Some(&ws_raw),
                "cargo test",
                vec![],
                "low",
                "alice",
            )
            .await
            .unwrap_err();
        assert_eq!(err.code, "INVALID_INPUT");

        // High and critical risk classes cannot be allowlisted
        for bad_risk in ["high", "HIGH", "critical", "CRITICAL", "unknown"] {
            let err = store
                .add_policy_rule(
                    "workspace",
                    Some(&ws_raw),
                    "cargo",
                    vec!["test".into()],
                    bad_risk,
                    "alice",
                )
                .await
                .unwrap_err();
            assert_eq!(err.code, "INVALID_INPUT");
        }

        // Program normalization via workstation_cmd_guard::normalize_program_name & default creator
        let rule_low = store
            .add_policy_rule(
                " WORKSPACE ",
                Some(&ws_raw),
                "/usr/local/bin/cargo",
                vec!["  test  ".into(), "".into(), " --lib ".into()],
                "LOW",
                "   ",
            )
            .await
            .unwrap();
        assert_eq!(rule_low.scope, "workspace");
        assert_eq!(rule_low.workspace_root, ws_canon);
        assert_eq!(rule_low.program, "cargo");
        assert_eq!(
            rule_low.prefix_tokens,
            vec!["test".to_string(), "--lib".to_string()]
        );
        assert_eq!(rule_low.max_risk_class, "low");
        assert_eq!(rule_low.created_by, "user");

        // Deduplication one-way upgrade: low -> medium keeps same rule id
        let rule_upgraded = store
            .add_policy_rule(
                "workspace",
                Some(&ws_raw),
                "cargo",
                vec!["test".into(), "--lib".into()],
                "medium",
                "bob",
            )
            .await
            .unwrap();
        assert_eq!(rule_upgraded.id, rule_low.id);
        assert_eq!(rule_upgraded.max_risk_class, "medium");

        // Non-downgrade: medium -> low keeps medium and same rule id
        let rule_kept_medium = store
            .add_policy_rule(
                "workspace",
                Some(&ws_raw),
                "cargo",
                vec!["test".into(), "--lib".into()],
                "low",
                "carol",
            )
            .await
            .unwrap();
        assert_eq!(rule_kept_medium.id, rule_low.id);
        assert_eq!(rule_kept_medium.max_risk_class, "medium");

        // Global scope clears workspace_root
        let global_rule = store
            .add_policy_rule(
                "GLOBAL",
                Some(&ws_raw),
                "git",
                vec!["status".into()],
                "low",
                "  admin  ",
            )
            .await
            .unwrap();
        assert_eq!(global_rule.scope, "global");
        assert_eq!(global_rule.workspace_root, "");
        assert_eq!(global_rule.created_by, "admin");
    }

    #[tokio::test]
    async fn list_active_and_delete_policy_rules_enforce_scope_isolation_and_errors() {
        let (dir, store) = test_store().await;
        let ws_a = dir.path().join("ws-a");
        let ws_b = dir.path().join("ws-b");
        std::fs::create_dir_all(&ws_a).unwrap();
        std::fs::create_dir_all(&ws_b).unwrap();
        let ws_a_str = ws_a.to_string_lossy().into_owned();
        let ws_b_str = ws_b.to_string_lossy().into_owned();

        let r_global = store
            .add_policy_rule("global", None, "git", vec!["status".into()], "low", "ops")
            .await
            .unwrap();
        let r_ws_a = store
            .add_policy_rule(
                "workspace",
                Some(&ws_a_str),
                "cargo",
                vec!["check".into()],
                "low",
                "ops",
            )
            .await
            .unwrap();
        let r_ws_b = store
            .add_policy_rule(
                "workspace",
                Some(&ws_b_str),
                "cargo",
                vec!["fmt".into()],
                "medium",
                "ops",
            )
            .await
            .unwrap();

        // List all rules
        let all = store.list_policy_rules(None, None).await.unwrap();
        assert_eq!(all.len(), 3);

        // Scope filter: global only
        let globals = store
            .list_policy_rules(Some("global".into()), None)
            .await
            .unwrap();
        assert_eq!(globals.len(), 1);
        assert_eq!(globals[0].id, r_global.id);

        // Scope + workspace filter: workspace A only
        let ws_a_only = store
            .list_policy_rules(Some("workspace".into()), Some(ws_a_str.clone()))
            .await
            .unwrap();
        assert_eq!(ws_a_only.len(), 1);
        assert_eq!(ws_a_only[0].id, r_ws_a.id);

        // Active rules for workspace A include global + ws_a, never ws_b
        let active_a = store
            .list_active_policy_rules_for_workspace(&ws_a_str)
            .await;
        let ids_a: Vec<&str> = active_a.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids_a.len(), 2);
        assert!(ids_a.contains(&r_global.id.as_str()));
        assert!(ids_a.contains(&r_ws_a.id.as_str()));
        assert!(!ids_a.contains(&r_ws_b.id.as_str()));

        // Active rules for workspace B include global + ws_b, never ws_a
        let active_b = store
            .list_active_policy_rules_for_workspace(&ws_b_str)
            .await;
        let ids_b: Vec<&str> = active_b.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids_b.len(), 2);
        assert!(ids_b.contains(&r_global.id.as_str()));
        assert!(ids_b.contains(&r_ws_b.id.as_str()));
        assert!(!ids_b.contains(&r_ws_a.id.as_str()));

        // delete_policy_rule: empty ID -> INVALID_INPUT
        let err = store.delete_policy_rule("   ").await.unwrap_err();
        assert_eq!(err.code, "INVALID_INPUT");

        // delete_policy_rule: nonexistent ID -> NOT_FOUND
        let err = store.delete_policy_rule("pr_missing").await.unwrap_err();
        assert_eq!(err.code, "NOT_FOUND");

        // delete_policy_rule: deletes existing row
        assert!(store.delete_policy_rule(&r_ws_a.id).await.unwrap());
        let active_a_after = store
            .list_active_policy_rules_for_workspace(&ws_a_str)
            .await;
        assert_eq!(active_a_after.len(), 1);
        assert_eq!(active_a_after[0].id, r_global.id);

        // Deleting again -> NOT_FOUND
        let err = store.delete_policy_rule(&r_ws_a.id).await.unwrap_err();
        assert_eq!(err.code, "NOT_FOUND");
    }

    async fn file_backed_store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().expect("create tempdir");
        let db = Db::open(&dir.path().join("policy.db"))
            .await
            .expect("open file db");
        (dir, Store::new(db, Arc::new(Hub::new())))
    }

    #[tokio::test]
    async fn async_canonical_workspace_root_matches_sync_semantics() {
        let dir = tempfile::tempdir().unwrap();
        let real_dir = dir.path().join("real_ws");
        std::fs::create_dir_all(&real_dir).unwrap();

        let existing_str = real_dir.to_string_lossy().to_string();
        let with_trailing = format!("{existing_str}///");
        let with_spaces = format!("  {existing_str}/  ");
        let missing = format!("{}/does-not-exist///", dir.path().display());

        for input in [
            "",
            "   ",
            "/",
            &existing_str,
            &with_trailing,
            &with_spaces,
            &missing,
        ] {
            assert_eq!(
                canonical_workspace_root_async(input).await,
                canonical_workspace_root(input),
                "mismatch for input {input:?}"
            );
        }

        #[cfg(unix)]
        {
            let link_path = dir.path().join("ws_link");
            std::os::unix::fs::symlink(&real_dir, &link_path).unwrap();
            let link_str = link_path.to_string_lossy().to_string();
            let async_norm = canonical_workspace_root_async(&link_str).await;
            let sync_norm = canonical_workspace_root(&link_str);
            assert_eq!(async_norm, sync_norm);
            assert_eq!(async_norm, canonical_workspace_root(&existing_str));
        }
    }

    #[tokio::test]
    async fn policy_rule_reads_use_wal_read_pool_without_writer_jobs() {
        let (dir, store) = file_backed_store().await;
        let ws = dir.path().join("repo");
        std::fs::create_dir_all(&ws).unwrap();
        let ws_str = ws.to_string_lossy().to_string();

        store
            .add_policy_rule(
                "workspace",
                Some(&ws_str),
                "cargo",
                vec!["test".into()],
                "low",
                "tester",
            )
            .await
            .unwrap();
        store
            .add_policy_rule(
                "global",
                None,
                "git",
                vec!["status".into()],
                "low",
                "tester",
            )
            .await
            .unwrap();

        store.db.reset_read_count();
        store.db.reset_run_count();

        let listed = store
            .list_policy_rules(Some("workspace".into()), Some(ws_str.clone()))
            .await
            .unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(store.db.read_count(), 1);
        assert_eq!(store.db.run_count(), 0);

        let active = store.list_active_policy_rules_for_workspace(&ws_str).await;
        assert_eq!(active.len(), 2);
        assert_eq!(store.db.read_count(), 2);
        assert_eq!(store.db.run_count(), 0);
    }

    #[tokio::test]
    async fn policy_rule_reads_work_on_in_memory_db() {
        let db = Db::open_in_memory().await.unwrap();
        let store = Store::new(db, Arc::new(Hub::new()));
        store
            .add_policy_rule("global", None, "git", vec!["diff".into()], "low", "tester")
            .await
            .unwrap();
        let rules = store.list_policy_rules(None, None).await.unwrap();
        assert_eq!(rules.len(), 1);
        let active = store.list_active_policy_rules_for_workspace("/tmp").await;
        assert_eq!(active.len(), 1);
    }
}
