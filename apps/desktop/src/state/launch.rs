use super::*;

mod composer;
impl Store {
    pub fn set_steer_mode(&self, mode: String) {
        self.mission.steer_mode.set(mode);
    }

    pub fn submit_steer(&self) {
        let tid = self.nav.selected_id.get();
        let text = self.mission.steer_text.get().trim().to_string();
        let atts = self.mission.steer_attachments.get();
        if tid.is_empty() || (text.is_empty() && atts.is_empty()) {
            self.set_notice("插话前请先选择任务并填写内容或添加附件", "warn");
            return;
        }
        let mode = self.mission.steer_mode.get();
        let mode = if mode.is_empty() {
            "auto".to_string()
        } else {
            mode
        };
        let mut params = json!({"taskId": tid, "text": text, "mode": mode});
        if !atts.is_empty() {
            params["attachments"] = json!(workstation_desktop_core::attachments_to_rpc_json(&atts));
        }
        self.rpc_do::<Value, _>("prompt.submit", params, 20, |st, res| {
            let status = res
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("ok")
                .to_string();
            st.mission.steer_text.set(String::new());
            st.clear_attachments(workstation_desktop_core::ComposerTarget::Steer);
            st.set_notice(format!("插话已送达 Core 仲裁（{status}）"), "ok");
            st.refresh_ledger();
            st.load_timeline();
        });
    }

    pub fn select_slash_command(
        &self,
        cmd: &workstation_desktop_core::SlashCommandMeta,
        submit_now: bool,
    ) {
        let resolved = workstation_desktop_core::resolve_slash_command_text(cmd);
        self.mission.steer_text.set(resolved);
        if submit_now {
            self.submit_steer();
        }
    }

    pub fn switch_harness(&self, target: &str) {
        let tid = self.nav.selected_id.get();
        if tid.is_empty() {
            return;
        }
        let target_s = target.to_string();
        self.rpc_do::<Value, _>(
            "thread.switchDriver",
            json!({"taskId": tid, "targetDriverKind": target}),
            30,
            move |st, _| {
                st.set_notice(format!("已切换到 {target_s} 并交接上下文胶囊"), "ok");
                st.refresh_ledger();
                st.load_timeline();
            },
        );
    }

    pub fn open_composer(&self) {
        self.launch.launch_busy.set(false);
        self.launch.composer_advanced_open.set(false);
        self.launch.composer_open.set(true);
        self.refresh_studio_templates();
        let driver = self.launch.launch_driver.get();
        self.apply_driver_defaults_to_composer(&driver);
        if self.launch.launch_cwd.get().is_empty() {
            let cwd = self.mission.ledger.get().task.effective_cwd.clone();
            if !cwd.is_empty() {
                self.launch.launch_cwd.set(cwd);
            }
        }
    }

    pub fn apply_driver_defaults_to_composer(&self, driver: &str) {
        let key = if driver.trim().is_empty() {
            "omp-rpc"
        } else {
            driver.trim()
        };
        let def_model = self
            .settings
            .default_models
            .get()
            .get(key)
            .cloned()
            .unwrap_or_default();
        let def_effort = self
            .settings
            .default_reasoning_efforts
            .get()
            .get(key)
            .cloned()
            .unwrap_or_default();
        self.launch.launch_model.set(def_model);
        self.launch.launch_reasoning_effort.set(def_effort);
    }

    pub fn select_composer_driver(&self, driver: String) {
        self.launch.launch_driver.set(driver.clone());
        self.apply_driver_defaults_to_composer(&driver);
    }

    pub fn set_launch_model(&self, model: String) {
        self.launch.launch_model.set(model);
    }

    pub fn set_launch_reasoning_effort(&self, effort: String) {
        self.launch.launch_reasoning_effort.set(effort);
    }

    pub fn toggle_launch_plan_mode(&self) {
        let cur = self.launch.launch_plan_mode.get();
        self.launch.launch_plan_mode.set(!cur);
    }

    pub fn close_composer(&self) {
        self.launch.composer_open.set(false);
        self.launch.composer_advanced_open.set(false);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposerLaunchDraft {
    pub goal: String,
    pub mode: String,
    pub plan_mode: bool,
    pub cwd: String,
    pub verify: String,
    pub protected: String,
    pub tpl_choice: String,
    pub iso: String,
    pub auto: String,
    pub driver: String,
    pub acp_cmd: String,
    pub model: String,
    pub reasoning_effort: String,
    pub max_attempts: String,
    pub budget: String,
    pub mobile_on: bool,
    pub mobile_plat: String,
    pub mobile_assert: String,
    pub attachments: Vec<workstation_desktop_core::ComposerAttachment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OmniLaunchDraft {
    pub goal: String,
    pub mode: String,
    pub cwd: String,
    pub attachments: Vec<workstation_desktop_core::ComposerAttachment>,
}

fn normalize_launch_mode(mode: &str) -> String {
    let m = if mode.is_empty() || mode == "auto" {
        "autonomy"
    } else {
        mode
    };
    match m {
        "autonomy" | "workflow" | "session" => m.to_string(),
        _ => "autonomy".to_string(),
    }
}

pub fn build_composer_launch_params(draft: &ComposerLaunchDraft, idempotency_key: String) -> Value {
    let m = normalize_launch_mode(&draft.mode);
    let acp = draft.acp_cmd.trim();
    let driver = draft.driver.trim();
    let driver = if driver.is_empty() { "omp-rpc" } else { driver };
    let driver_kind = if !acp.is_empty() {
        format!("acp:{acp}")
    } else {
        driver.to_string()
    };
    let mut p = json!({
        "goal": draft.goal,
        "mode": m,
        "driverKind": driver_kind,
        "isolationMode": draft.iso,
        "autonomyProfile": draft.auto,
        "idempotencyKey": idempotency_key,
    });
    if draft.plan_mode {
        p["planMode"] = json!(true);
    }
    let model = draft.model.trim();
    if !model.is_empty() && !model.eq_ignore_ascii_case("default") {
        p["model"] = json!(model);
    }
    let reasoning_effort = draft.reasoning_effort.trim();
    if !reasoning_effort.is_empty() && !reasoning_effort.eq_ignore_ascii_case("default") {
        p["reasoningEffort"] = json!(reasoning_effort);
    }
    let cwd = draft.cwd.trim();
    if !cwd.is_empty() {
        p["cwd"] = json!(cwd);
    }
    let vc = split_verify_commands(&draft.verify);
    if !vc.is_empty() {
        p["verifyCommands"] = json!(vc);
    }
    let pp = split_protected_paths(&draft.protected);
    if !pp.is_empty() {
        p["protectedPaths"] = json!(pp);
    }
    if let Ok(ma) = draft.max_attempts.trim().parse::<i64>()
        && ma > 0
    {
        p["maxAttempts"] = json!(ma.clamp(1, 20));
    }
    if let Ok(budget) = draft.budget.trim().parse::<f64>()
        && budget > 0.0
    {
        p["budgetUsd"] = json!(budget);
    }
    if m == "workflow" {
        let tpl = draft.tpl_choice.trim();
        if !tpl.is_empty() {
            p["templateId"] = json!(tpl);
        }
    }
    if draft.mobile_on {
        let plat = if draft.mobile_plat.is_empty() {
            "ios"
        } else {
            draft.mobile_plat.as_str()
        };
        p["mobile"] = json!({
            "platform": plat,
            "steps": build_mobile_steps_from_text(&draft.mobile_assert, ""),
        });
    }
    if !draft.attachments.is_empty() {
        p["attachments"] = json!(workstation_desktop_core::attachments_to_rpc_json(
            &draft.attachments
        ));
    }
    p
}

pub fn build_omni_launch_params(draft: &OmniLaunchDraft, idempotency_key: String) -> Value {
    let m = normalize_launch_mode(&draft.mode);
    let mut p = json!({
        "goal": draft.goal,
        "mode": m,
        "idempotencyKey": idempotency_key,
    });
    let cwd = draft.cwd.trim();
    if !cwd.is_empty() {
        p["cwd"] = json!(cwd);
    }
    if !draft.attachments.is_empty() {
        p["attachments"] = json!(workstation_desktop_core::attachments_to_rpc_json(
            &draft.attachments
        ));
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composer_draft_splits_protected_paths_on_commas_and_preserves_verify_commas() {
        let draft = ComposerLaunchDraft {
            goal: "Fix payment retry".to_string(),
            mode: "autonomy".to_string(),
            plan_mode: true,
            cwd: "/tmp/repo".to_string(),
            verify: "cargo test --features a,b\n./verify.sh".to_string(),
            protected: "verify.sh, guard.spec".to_string(),
            tpl_choice: String::new(),
            iso: "worktree".to_string(),
            auto: "A3".to_string(),
            driver: "omp-rpc".to_string(),
            acp_cmd: "codex-acp".to_string(),
            model: "gpt-5.3-codex".to_string(),
            reasoning_effort: "high".to_string(),
            max_attempts: "8".to_string(),
            budget: "12.5".to_string(),
            mobile_on: true,
            mobile_plat: "android".to_string(),
            mobile_assert: "Checkout OK".to_string(),
            attachments: Vec::new(),
        };
        let p = build_composer_launch_params(&draft, "nsh-test-1".to_string());
        assert_eq!(p["goal"], "Fix payment retry");
        assert_eq!(p["mode"], "autonomy");
        assert_eq!(p["planMode"], true);
        assert_eq!(p["cwd"], "/tmp/repo");
        assert_eq!(p["driverKind"], "acp:codex-acp");
        assert_eq!(p["model"], "gpt-5.3-codex");
        assert_eq!(p["reasoningEffort"], "high");
        assert_eq!(p["isolationMode"], "worktree");
        assert_eq!(p["autonomyProfile"], "A3");
        assert_eq!(
            p["verifyCommands"],
            json!(["cargo test --features a,b", "./verify.sh"])
        );
        assert_eq!(p["protectedPaths"], json!(["verify.sh", "guard.spec"]));
        assert_eq!(p["maxAttempts"], 8);
        assert_eq!(p["budgetUsd"], 12.5);
        assert_eq!(p["mobile"]["platform"], "android");
    }

    #[test]
    fn omni_draft_includes_only_visible_quick_dispatch_fields() {
        let draft = OmniLaunchDraft {
            goal: "Quick fix".to_string(),
            mode: "session".to_string(),
            cwd: "  /tmp/work  ".to_string(),
            attachments: Vec::new(),
        };
        let p = build_omni_launch_params(&draft, "nsh-test-2".to_string());
        let obj = p.as_object().expect("omni params should be JSON object");
        assert_eq!(p["goal"], "Quick fix");
        assert_eq!(p["mode"], "session");
        assert_eq!(p["cwd"], "/tmp/work");
        assert_eq!(p["idempotencyKey"], "nsh-test-2");
        for forbidden in [
            "verifyCommands",
            "protectedPaths",
            "driverKind",
            "isolationMode",
            "autonomyProfile",
            "maxAttempts",
            "budgetUsd",
            "templateId",
            "mobile",
        ] {
            assert!(
                !obj.contains_key(forbidden),
                "omni launch must not emit hidden composer field {forbidden}"
            );
        }
    }

    #[test]
    fn omni_draft_omits_cwd_when_blank() {
        let draft = OmniLaunchDraft {
            goal: "Quick fix".to_string(),
            mode: "".to_string(),
            cwd: "   ".to_string(),
            attachments: Vec::new(),
        };
        let p = build_omni_launch_params(&draft, "nsh-test-3".to_string());
        assert_eq!(p["mode"], "autonomy");
        assert!(p.get("cwd").is_none());
    }

    #[test]
    fn composer_draft_omits_model_and_reasoning_when_default_or_blank() {
        let draft = ComposerLaunchDraft {
            goal: "Routine refactor".to_string(),
            mode: "autonomy".to_string(),
            plan_mode: false,
            cwd: String::new(),
            verify: String::new(),
            protected: String::new(),
            tpl_choice: String::new(),
            iso: "auto".to_string(),
            auto: "A2".to_string(),
            driver: "omp-rpc".to_string(),
            acp_cmd: String::new(),
            model: "default".to_string(),
            reasoning_effort: "  ".to_string(),
            max_attempts: "4".to_string(),
            budget: String::new(),
            mobile_on: false,
            mobile_plat: "ios".to_string(),
            mobile_assert: String::new(),
            attachments: Vec::new(),
        };
        let p = build_composer_launch_params(&draft, "nsh-test-4".to_string());
        assert!(p.get("model").is_none());
        assert!(p.get("reasoningEffort").is_none());
    }
}
