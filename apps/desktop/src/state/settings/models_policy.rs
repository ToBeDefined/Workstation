use super::*;

impl Store {
    pub fn set_theme_preset(&self, id: &str) {
        if crate::theme::set_active_by_id(id) {
            self.conn.theme_id.set(id.to_string());
            self.conn.theme_epoch.update(|n| *n += 1);
            self.conn.theme_modal_open.set(false);
            self.set_notice(
                format!("主题色已切换为「{}」", crate::theme::current().name),
                "ok",
            );
        }
    }

    pub fn open_theme_modal(&self) {
        self.conn.theme_modal_open.set(true);
    }

    pub fn select_settings_model_driver(&self, driver: String) {
        let key = if driver.trim().is_empty() {
            "omp-rpc".to_string()
        } else {
            driver.trim().to_string()
        };
        let model = self
            .settings
            .default_models
            .get()
            .get(&key)
            .cloned()
            .unwrap_or_default();
        let reasoning = self
            .settings
            .default_reasoning_efforts
            .get()
            .get(&key)
            .cloned()
            .unwrap_or_default();
        self.settings.settings_model_driver.set(key);
        self.settings.settings_default_model.set(model);
        self.settings.settings_default_reasoning.set(reasoning);
        self.settings.settings_model_status.set(String::new());
    }

    pub fn set_settings_default_model(&self, model: String) {
        self.settings.settings_default_model.set(model);
    }

    pub fn set_settings_default_reasoning(&self, effort: String) {
        self.settings.settings_default_reasoning.set(effort);
    }

    pub fn save_model_defaults(&self) {
        let driver = self.settings.settings_model_driver.get();
        let driver = if driver.trim().is_empty() {
            "omp-rpc".to_string()
        } else {
            driver.trim().to_string()
        };
        let model = self.settings.settings_default_model.get();
        let reasoning = self.settings.settings_default_reasoning.get();

        let mut cfg = DesktopConfig::load_from_dir(&self.infra.config_dir);
        cfg.default_models = self.settings.default_models.get();
        cfg.default_reasoning_efforts = self.settings.default_reasoning_efforts.get();
        cfg.set_driver_defaults(&driver, &model, &reasoning);
        self.settings.default_models.set(cfg.default_models.clone());
        self.settings
            .default_reasoning_efforts
            .set(cfg.default_reasoning_efforts.clone());
        if self.launch.launch_driver.get() == driver {
            self.apply_driver_defaults_to_composer(&driver);
        }
        match cfg.save_to_dir(&self.infra.config_dir) {
            Ok(()) => {
                let model_disp = if model.trim().is_empty() {
                    "默认"
                } else {
                    model.trim()
                };
                let effort_disp = if reasoning.trim().is_empty() {
                    "默认"
                } else {
                    reasoning.trim()
                };
                let msg =
                    format!("已保存 {driver} 默认配置（模型：{model_disp} · 推理：{effort_disp}）");
                self.settings.settings_model_status.set(msg.clone());
                self.set_notice(msg, "ok");
            }
            Err(e) => {
                let msg = format!("保存默认模型配置失败: {e}");
                self.settings.settings_model_status.set(msg.clone());
                self.set_notice(msg, "bad");
            }
        }
    }

    pub fn load_policy_rules(&self) {
        if self.settings.policy_rule_workspace.get().trim().is_empty() {
            let default_ws = self.mission.ledger.get().task.cwd.clone();
            let fallback_ws = if default_ws.trim().is_empty() {
                self.launch.launch_cwd.get()
            } else {
                default_ws
            };
            if !fallback_ws.trim().is_empty() {
                self.settings.policy_rule_workspace.set(fallback_ws);
            }
        }
        self.rpc_silent::<PolicyRulesResp, _>(
            "policy.listRules",
            json!({}),
            15,
            |st, res| match res {
                Ok(resp) => {
                    st.settings.policy_rules.set(resp.rules);
                }
                Err(e) => {
                    st.settings.policy_rule_status_tone.set("bad".to_string());
                    st.settings
                        .policy_rule_status
                        .set(format!("加载白名单规则失败: {e}"));
                }
            },
        );
    }

    pub fn add_policy_rule(&self) {
        if self.settings.policy_rule_busy.get() {
            return;
        }
        let scope = self.settings.policy_rule_scope.get().trim().to_string();
        let scope = if scope.is_empty() {
            "workspace".to_string()
        } else {
            scope
        };
        let workspace_root = self.settings.policy_rule_workspace.get().trim().to_string();
        let command_prefix = self.settings.policy_rule_command.get().trim().to_string();
        if command_prefix.is_empty() {
            self.settings.policy_rule_status_tone.set("bad".to_string());
            self.settings
                .policy_rule_status
                .set("请输入命令前缀，例如 cargo test 或 pnpm lint".to_string());
            return;
        }
        if scope == "workspace" && workspace_root.is_empty() {
            self.settings.policy_rule_status_tone.set("bad".to_string());
            self.settings
                .policy_rule_status
                .set("工作区规则需要填写工作区目录路径".to_string());
            return;
        }
        self.settings.policy_rule_busy.set(true);
        self.settings
            .policy_rule_status_tone
            .set("muted".to_string());
        self.settings
            .policy_rule_status
            .set("正在保存规则…".to_string());
        let mut payload = json!({
            "scope": scope,
            "commandPrefix": command_prefix,
            "maxRiskClass": "medium",
        });
        if scope == "workspace" {
            payload["workspaceRoot"] = json!(workspace_root);
        }
        self.rpc_silent::<Value, _>("policy.addRule", payload, 15, |st, res| {
            st.settings.policy_rule_busy.set(false);
            match res {
                Ok(_) => {
                    st.settings.policy_rule_command.set(String::new());
                    st.settings.policy_rule_status_tone.set("ok".to_string());
                    st.settings
                        .policy_rule_status
                        .set("已添加命令白名单规则".to_string());
                    st.set_notice("已添加命令白名单规则", "ok");
                    st.load_policy_rules();
                }
                Err(e) => {
                    let msg =
                        crate::ui_copy::policy_add_rule_error_message(&e.reason_code, &e.message);
                    st.settings.policy_rule_status_tone.set("bad".to_string());
                    st.settings.policy_rule_status.set(msg.clone());
                    st.set_notice(msg, "bad");
                }
            }
        });
    }

    pub fn delete_policy_rule(&self, id: &str) {
        let rid = id.trim().to_string();
        if rid.is_empty() || self.settings.policy_rule_busy.get() {
            return;
        }
        self.settings.policy_rule_busy.set(true);
        self.settings
            .policy_rule_status_tone
            .set("muted".to_string());
        self.rpc_silent::<Value, _>("policy.deleteRule", json!({ "id": rid }), 15, |st, res| {
            st.settings.policy_rule_busy.set(false);
            match res {
                Ok(_) => {
                    st.settings.policy_rule_status_tone.set("ok".to_string());
                    st.settings
                        .policy_rule_status
                        .set("已删除白名单规则".to_string());
                    st.set_notice("已删除白名单规则", "ok");
                    st.load_policy_rules();
                }
                Err(e) => {
                    st.settings.policy_rule_status_tone.set("bad".to_string());
                    st.settings
                        .policy_rule_status
                        .set(format!("删除规则失败: {e}"));
                    st.set_notice(format!("删除规则失败: {e}"), "bad");
                }
            }
        });
    }

    pub fn load_mcp_servers(&self) {
        self.rpc_silent::<McpServerListResp, _>("mcp.list", json!({}), 15, |st, res| match res {
            Ok(resp) => {
                st.settings.mcp_servers.set(resp.servers);
            }
            Err(e) => {
                st.settings
                    .mcp_status
                    .set(format!("加载 MCP 服务器失败: {e}"));
            }
        });
    }

    pub fn edit_mcp_server(&self, entry: &McpServerEntry) {
        self.settings.mcp_edit_id.set(entry.id.clone());
        self.settings.mcp_name.set(entry.name.clone());
        self.settings.mcp_transport.set(entry.transport.clone());
        self.settings.mcp_enabled.set(entry.enabled);
        self.settings
            .mcp_workspace
            .set(entry.workspace_root.clone().unwrap_or_default());
        self.settings
            .mcp_command
            .set(entry.command.clone().unwrap_or_default());
        self.settings.mcp_args.set(entry.args.join(" "));
        self.settings
            .mcp_env
            .set(workstation_desktop_core::format_kv_lines(&entry.env, "="));
        self.settings
            .mcp_url
            .set(entry.url.clone().unwrap_or_default());
        self.settings
            .mcp_headers
            .set(workstation_desktop_core::format_kv_lines(
                &entry.headers,
                ": ",
            ));
        self.settings
            .mcp_status
            .set(format!("正在编辑 MCP 服务器「{}」", entry.name));
    }

    pub fn cancel_edit_mcp_server(&self) {
        self.settings.mcp_edit_id.set(String::new());
        self.settings.mcp_name.set(String::new());
        self.settings.mcp_transport.set("stdio".to_string());
        self.settings.mcp_enabled.set(true);
        self.settings.mcp_workspace.set(String::new());
        self.settings.mcp_command.set(String::new());
        self.settings.mcp_args.set(String::new());
        self.settings.mcp_env.set(String::new());
        self.settings.mcp_url.set(String::new());
        self.settings.mcp_headers.set(String::new());
        self.settings.mcp_status.set(String::new());
    }

    pub fn save_mcp_server(&self) {
        if self.settings.mcp_busy.get() {
            return;
        }
        let draft = workstation_desktop_core::McpServerDraft {
            id: self.settings.mcp_edit_id.get(),
            name: self.settings.mcp_name.get(),
            transport: self.settings.mcp_transport.get(),
            enabled: self.settings.mcp_enabled.get(),
            workspace_root: self.settings.mcp_workspace.get(),
            command: self.settings.mcp_command.get(),
            args_line: self.settings.mcp_args.get(),
            env_lines: self.settings.mcp_env.get(),
            url: self.settings.mcp_url.get(),
            headers_lines: self.settings.mcp_headers.get(),
        };
        let validated = match workstation_desktop_core::validate_mcp_server_draft(&draft) {
            Ok(v) => v,
            Err(msg) => {
                self.settings.mcp_status.set(msg);
                return;
            }
        };
        self.settings.mcp_busy.set(true);
        self.settings
            .mcp_status
            .set("正在保存 MCP 服务器…".to_string());
        let payload = json!({
            "id": validated.id,
            "name": validated.name,
            "transport": validated.transport,
            "enabled": validated.enabled,
            "workspaceRoot": validated.workspace_root,
            "command": validated.command,
            "args": validated.args,
            "env": validated.env,
            "url": validated.url,
            "headers": validated.headers,
        });
        self.rpc_silent::<McpServerListResp, _>("mcp.upsert", payload, 15, |st, res| {
            st.settings.mcp_busy.set(false);
            match res {
                Ok(resp) => {
                    st.settings.mcp_servers.set(resp.servers);
                    st.cancel_edit_mcp_server();
                    st.settings
                        .mcp_status
                        .set("已保存 MCP 服务器配置".to_string());
                    st.set_notice("已保存 MCP 服务器配置", "ok");
                }
                Err(e) => {
                    st.settings
                        .mcp_status
                        .set(format!("保存 MCP 服务器失败: {e}"));
                    st.set_notice(format!("保存 MCP 服务器失败: {e}"), "bad");
                }
            }
        });
    }

    pub fn toggle_mcp_server(&self, entry: &McpServerEntry) {
        if self.settings.mcp_busy.get() {
            return;
        }
        self.settings.mcp_busy.set(true);
        let next_enabled = !entry.enabled;
        let payload = json!({
            "id": entry.id,
            "name": entry.name,
            "transport": entry.transport,
            "enabled": next_enabled,
            "workspaceRoot": entry.workspace_root,
            "command": entry.command,
            "args": entry.args,
            "env": entry.env,
            "url": entry.url,
            "headers": entry.headers,
        });
        self.rpc_silent::<McpServerListResp, _>("mcp.upsert", payload, 15, move |st, res| {
            st.settings.mcp_busy.set(false);
            match res {
                Ok(resp) => {
                    st.settings.mcp_servers.set(resp.servers);
                    st.settings.mcp_status.set(if next_enabled {
                        "已启用 MCP 服务器".to_string()
                    } else {
                        "已停用 MCP 服务器".to_string()
                    });
                }
                Err(e) => {
                    st.settings
                        .mcp_status
                        .set(format!("切换 MCP 状态失败: {e}"));
                    st.set_notice(format!("切换 MCP 状态失败: {e}"), "bad");
                }
            }
        });
    }

    pub fn set_mcp_transport(&self, transport: String) {
        self.settings.mcp_transport.set(transport);
    }

    pub fn delete_mcp_server(&self, id: &str) {
        let sid = id.trim().to_string();
        if sid.is_empty() || self.settings.mcp_busy.get() {
            return;
        }
        self.settings.mcp_busy.set(true);
        self.rpc_silent::<Value, _>("mcp.delete", json!({ "id": sid }), 15, |st, res| {
            st.settings.mcp_busy.set(false);
            match res {
                Ok(_) => {
                    st.settings.mcp_status.set("已删除 MCP 服务器".to_string());
                    st.set_notice("已删除 MCP 服务器", "ok");
                    st.load_mcp_servers();
                }
                Err(e) => {
                    st.settings
                        .mcp_status
                        .set(format!("删除 MCP 服务器失败: {e}"));
                    st.set_notice(format!("删除 MCP 服务器失败: {e}"), "bad");
                }
            }
        });
    }
}
