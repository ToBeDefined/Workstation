use super::*;
use workstation_desktop_core::{build_mint_remote_token_payload, reduce_mint_remote_token_result};
mod models_policy;

impl Store {
    pub fn select_settings_section(&self, section: &str) {
        self.settings.settings_section.set(section.to_string());
        if section == "allowlist" {
            self.load_policy_rules();
        } else if section == "gitlab" {
            self.load_gitlab_settings();
        } else if section == "mcp" {
            self.load_mcp_servers();
        }
    }

    pub fn open_settings_section(&self, section: &str) {
        self.settings.settings_section.set(section.to_string());
        self.set_tab("settings");
    }

    pub fn toggle_settings_advanced_protocol(&self) {
        let cur = self.settings.settings_advanced_protocol_open.get();
        self.settings.settings_advanced_protocol_open.set(!cur);
    }

    pub fn open_omni(&self) {
        self.omni.omni_open.set(true);
        self.close_composer();
    }

    pub fn open_pool_import(&self) {
        self.pool.pool_subtab.set("pool".to_string());
        self.set_tab("pool");
    }

    pub fn run_doctor(&self) {
        if self.settings.doctor_busy.get() {
            return;
        }
        self.settings.doctor_busy.set(true);
        self.settings.doctor_error.set(String::new());
        self.refresh_capabilities();
        self.rpc_silent::<DoctorReport, _>("doctor", json!({}), 12, |st, res| {
            st.settings.doctor_busy.set(false);
            match res {
                Ok(report) => {
                    st.settings.doctor_report.set(Some(report));
                }
                Err(e) => {
                    st.settings.doctor_report.set(None);
                    st.settings
                        .doctor_error
                        .set(format!("doctor 诊断失败: {e}"));
                }
            }
        });
        self.rpc_silent::<SystemHealth, _>("system.health", json!({}), 12, |st, res| match res {
            Ok(health) => {
                st.settings.doctor_health.set(Some(health));
            }
            Err(e) => {
                st.settings.doctor_health.set(None);
                if st.settings.doctor_error.get().is_empty() {
                    st.settings
                        .doctor_error
                        .set(format!("system.health 检查失败: {e}"));
                }
            }
        });
    }

    pub fn load_gitlab_settings(&self) {
        self.rpc_silent::<GitLabConfig, _>("gitlab.getConfig", json!({}), 15, |st, res| {
            if let Ok(cfg) = res {
                let token_state = if cfg.has_token {
                    "已配置"
                } else {
                    "未配置"
                };
                let source_label = crate::ui_copy::gitlab_token_source_label(&cfg.token_source);
                let base_display = if cfg.base_url.trim().is_empty() {
                    "未设置"
                } else {
                    cfg.base_url.trim()
                };
                let status = format!(
                    "当前地址：{base_display} · 访问令牌：{token_state}（来源：{source_label}）"
                );
                st.settings.gl_base_url.set(cfg.base_url.clone());
                st.settings.gl_status.set(status);
                st.mr.gitlab_config.set(cfg);
            }
        });
    }

    pub fn save_gitlab_settings(&self) {
        if self.settings.gl_busy.get() {
            return;
        }
        let base = self.settings.gl_base_url.get().trim().to_string();
        let tok = self.settings.gl_token.get();
        self.settings.gl_busy.set(true);
        let mut p = json!({});
        if !base.is_empty() {
            p["baseUrl"] = json!(base);
        }
        if !tok.is_empty() {
            p["token"] = json!(tok);
        }
        self.rpc_silent::<GitLabConfig, _>("gitlab.setConfig", p, 15, |st, res| {
            st.settings.gl_busy.set(false);
            match res {
                Ok(cfg) => {
                    st.settings.gl_token.set(String::new());
                    st.settings.gl_status.set(format!(
                        "{}（Token 状态：{}）",
                        crate::ui_copy::GITLAB_SAVED_NOTICE,
                        if cfg.has_token {
                            "已配置"
                        } else {
                            "未配置"
                        }
                    ));
                    st.mr.gitlab_config.set(cfg);
                }
                Err(e) => st
                    .settings
                    .gl_status
                    .set(format!("保存失败（仅允许在本机 UDS 配置凭证）: {e}")),
            }
        });
    }

    pub fn test_gitlab_connection(&self) {
        if self.settings.gl_busy.get() {
            return;
        }
        self.settings.gl_busy.set(true);
        self.settings
            .gl_status
            .set("正在测试 GitLab 连接…".to_string());
        self.rpc_silent::<Value, _>("gitlab.testConnection", json!({}), 25, |st, res| {
            st.settings.gl_busy.set(false);
            match res {
                Ok(_) => st
                    .settings
                    .gl_status
                    .set("GitLab 连接测试成功（认证与地址均可用）".to_string()),
                Err(e) => st.settings.gl_status.set(format!("连接失败: {e}")),
            }
        });
    }

    pub fn mint_remote_token(&self) {
        let transport = if self.conn.conn_mode.get() != "wss" {
            self.transport().filter(|t| t.is_connected())
        } else {
            None
        };
        self.mint_remote_token_with_transport(transport);
    }

    pub fn mint_remote_token_with_transport(&self, transport: Option<Arc<dyn RpcTransport>>) {
        if self.settings.mint_busy.get() {
            return;
        }
        let preset = self.settings.mint_preset.get();
        let jwk = self.infra.dpop.public_jwk_value();
        let jkt = self.infra.dpop.thumbprint();
        let payload = build_mint_remote_token_payload(&preset, &jkt, jwk);
        let sock = self.local_socket_path();
        self.settings.mint_busy.set(true);
        self.settings
            .mint_status
            .set("正在通过本机 UDS 签发绑定设备公钥的远程 Token…".to_string());
        let st = self.clone();
        rpc_spawn(async move {
            let res = blocking(move || -> Result<Value, RpcError> {
                if let Some(tr) = transport {
                    return tr.call("auth.createToken", payload, Duration::from_secs(8));
                }
                let one =
                    UdsClient::new_with_lifecycle(sock, Arc::new(|_| {}), Arc::new(|_, _| {}));
                let deadline = std::time::Instant::now() + Duration::from_secs(3);
                while !one.is_connected() && std::time::Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(50));
                }
                let r = one.call("auth.createToken", payload, Duration::from_secs(8));
                one.close();
                r
            })
            .await;
            let mapped = match res {
                Ok(Ok(v)) => Ok(Ok(v)),
                Ok(Err(e)) => Ok(Err(e.to_string())),
                Err(e) => Err(e.to_string()),
            };
            let outcome = reduce_mint_remote_token_result(mapped);
            st.settings.mint_busy.set(false);
            if let Some(token) = outcome.token {
                st.settings.minted_token.set(token.clone());
                st.settings.remote_token.set(token);
            }
            st.settings.mint_status.set(outcome.status);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::Points;
    use nsh_core::element::Size;
    use nsh_engine::{Clock, EngineConfig, Root};
    use nsh_testing::Headless;
    use std::sync::{Mutex, OnceLock};
    use std::time::SystemTime;
    use workstation_desktop_core::REMOTE_TOKEN_TTL_MS;

    struct MockMintTransport {
        calls: Mutex<Vec<(String, Value)>>,
        response: Mutex<Result<Value, RpcError>>,
    }

    impl MockMintTransport {
        fn new(response: Result<Value, RpcError>) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                response: Mutex::new(response),
            }
        }
    }

    impl RpcTransport for MockMintTransport {
        fn call(&self, method: &str, params: Value, _timeout: Duration) -> Result<Value, RpcError> {
            self.calls
                .lock()
                .unwrap()
                .push((method.to_string(), params));
            self.response.lock().unwrap().clone()
        }

        fn is_connected(&self) -> bool {
            true
        }

        fn kind_label(&self) -> String {
            "mock".to_string()
        }

        fn endpoint_label(&self) -> String {
            "mock://local".to_string()
        }

        fn close(&self) {}
    }

    struct MintScenarioConfig {
        preset: String,
        transport: Arc<MockMintTransport>,
    }

    #[derive(Default, Clone)]
    struct MintSnapshot {
        busy: bool,
        minted_token: String,
        remote_token: String,
        status: String,
        jkt: String,
        jwk: Value,
    }

    fn scenario_cfg() -> &'static Mutex<Option<MintScenarioConfig>> {
        static CFG: OnceLock<Mutex<Option<MintScenarioConfig>>> = OnceLock::new();
        CFG.get_or_init(|| Mutex::new(None))
    }

    fn scenario_snap() -> &'static Mutex<MintSnapshot> {
        static SNAP: OnceLock<Mutex<MintSnapshot>> = OnceLock::new();
        SNAP.get_or_init(|| Mutex::new(MintSnapshot::default()))
    }

    #[component]
    fn MockMintRoot() -> impl IntoElement {
        let cfg = scenario_cfg()
            .lock()
            .unwrap()
            .take()
            .expect("scenario config must be set");
        let store = Store::with_transport(cfg.transport);
        store.settings.mint_preset.set(cfg.preset);
        let jkt = store.infra.dpop.thumbprint();
        let jwk = store.infra.dpop.public_jwk_value();
        store.mint_remote_token();

        let st_eff = store.clone();
        effect(move || {
            let mut snap = scenario_snap().lock().unwrap();
            snap.busy = st_eff.settings.mint_busy.get();
            snap.minted_token = st_eff.settings.minted_token.get();
            snap.remote_token = st_eff.settings.remote_token.get();
            snap.status = st_eff.settings.mint_status.get();
            snap.jkt = jkt.clone();
            snap.jwk = jwk.clone();
        });

        view()
    }

    fn run_mint_scenario(
        preset: &str,
        response: Result<Value, RpcError>,
    ) -> (MintSnapshot, Vec<(String, Value)>) {
        let transport = Arc::new(MockMintTransport::new(response));
        *scenario_snap().lock().unwrap() = MintSnapshot {
            busy: true,
            ..Default::default()
        };
        *scenario_cfg().lock().unwrap() = Some(MintScenarioConfig {
            preset: preset.to_string(),
            transport: transport.clone(),
        });

        let mut config = EngineConfig::new(Root::of::<MockMintRoot>());
        config.viewport = Size::new(Points(640.0), Points(480.0));
        config.clock = Clock::manual(SystemTime::UNIX_EPOCH);
        let mut app = Headless::start(config).expect("headless engine should start");
        app.first_render().expect("first render");

        for _ in 0..80 {
            app.run_for(Duration::from_millis(20)).ok();
            app.settle();
            if !scenario_snap().lock().unwrap().busy {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let snap = scenario_snap().lock().unwrap().clone();
        assert!(
            !snap.busy,
            "mint_remote_token did not complete within timeout"
        );
        let calls = transport.calls.lock().unwrap().clone();
        (snap, calls)
    }

    #[test]
    fn mint_remote_token_uses_mock_transport_for_readonly_success_and_operator_error() {
        // 1. Readonly preset success path
        let (ok_snap, ok_calls) =
            run_mint_scenario("readonly", Ok(json!({ "token": "tok_readonly_abc" })));
        assert_eq!(ok_snap.minted_token, "tok_readonly_abc");
        assert_eq!(ok_snap.remote_token, "tok_readonly_abc");
        assert_eq!(
            ok_snap.status,
            "已生成 7 天有效、绑定本机公钥的 Token（已自动填入远程 Token 输入框）"
        );
        assert_eq!(ok_calls.len(), 1);
        assert_eq!(ok_calls[0].0, "auth.createToken");
        let params = &ok_calls[0].1;
        assert_eq!(
            params["principalId"],
            format!("desktop-{}", &ok_snap.jkt[..8.min(ok_snap.jkt.len())])
        );
        assert_eq!(
            params["scopes"],
            json!(["task:read", "gate:read", "evidence:read"])
        );
        assert_eq!(params["ttlMs"], REMOTE_TOKEN_TTL_MS);
        assert_eq!(params["jwk"], ok_snap.jwk);

        // 2. Operator preset RPC error path
        let (err_snap, err_calls) = run_mint_scenario(
            "operator",
            Err(RpcError::new("SERVER_UNAVAILABLE", "local daemon offline")),
        );
        assert!(err_snap.minted_token.is_empty());
        assert!(err_snap.remote_token.is_empty());
        assert_eq!(
            err_snap.status,
            "签发失败（需在本机且 workstation-server 运行中）: local daemon offline"
        );
        assert_eq!(err_calls.len(), 1);
        assert_eq!(err_calls[0].0, "auth.createToken");
        assert_eq!(
            err_calls[0].1["scopes"],
            json!([
                "task:read",
                "gate:read",
                "evidence:read",
                "repo:read",
                "gitlab:read",
                "task:submit",
                "gate:resolve"
            ])
        );
    }
}
