use super::*;
use workstation_desktop_core::{
    GateEffect, GateEvent, GateIntent, GateResolveError, GateResolveInputMeta, GateState,
    GateStepUpError, reduce_gate,
};

impl Store {
    fn snapshot_gate_state(&self) -> GateState {
        GateState {
            busy_gate: self.gates.busy_gate.get(),
            pending_gate: self.infra.gates.pending.lock().unwrap().clone(),
            step_up_open: self.settings.step_up_open.get(),
            step_up_busy: self.settings.step_up_busy.get(),
            step_up_code: self.settings.step_up_code.get(),
            step_up_error: self.settings.step_up_error.get(),
            gate_input_error_id: self.gates.gate_input_error_id.get(),
            gate_input_error: self.gates.gate_input_error.get(),
        }
    }

    fn sync_gate_state(&self, next: GateState) {
        self.gates.busy_gate.set(next.busy_gate);
        *self.infra.gates.pending.lock().unwrap() = next.pending_gate;
        self.settings.step_up_open.set(next.step_up_open);
        self.settings.step_up_busy.set(next.step_up_busy);
        self.settings.step_up_code.set(next.step_up_code);
        self.settings.step_up_error.set(next.step_up_error);
        self.gates.gate_input_error_id.set(next.gate_input_error_id);
        self.gates.gate_input_error.set(next.gate_input_error);
    }

    fn dispatch_gate_event(&self, event: GateEvent) -> Vec<GateEffect> {
        let mut core = self.snapshot_gate_state();
        let effects = reduce_gate(&mut core, event);
        self.sync_gate_state(core);
        effects
    }

    fn apply_gate_effects(&self, effects: Vec<GateEffect>) {
        for fx in effects {
            match fx {
                GateEffect::CallResolveRpc { .. } | GateEffect::CallStepUpRpc { .. } => {}
                GateEffect::ClearGateNote { gate_id } => {
                    self.gate_note_signal(&gate_id).set(String::new());
                    if self.gates.focused_gate_id.get_untracked() == gate_id {
                        self.gates.focused_gate_id.set(String::new());
                    }
                }
                GateEffect::SetNotice { message, tone } => {
                    self.set_notice(message, tone.as_str());
                }
                GateEffect::RefreshAfterResolve => {
                    self.mark_dirty_scoped(true, true, true, false);
                }
                GateEffect::SetActiveScopes(scopes) => {
                    self.conn.active_scopes.set(scopes);
                }
                GateEffect::RetryPendingGate(pending) => {
                    self.resolve_gate_with_note(
                        &pending.gate_id,
                        &pending.choice,
                        &pending.digest,
                        pending.revision,
                        pending.note.as_deref().unwrap_or(""),
                    );
                }
            }
        }
    }

    pub fn gate_note_signal(&self, gate_id: &str) -> Signal<String> {
        self.gate_note_signal_with_prefill(gate_id, None)
    }

    pub fn gate_note_signal_with_prefill(
        &self,
        gate_id: &str,
        prefill: Option<&str>,
    ) -> Signal<String> {
        let mut map = self.infra.gates.notes.lock().unwrap();
        if let Some(s) = map.get(gate_id) {
            return *s;
        }
        let s = signal(prefill.unwrap_or_default().to_string());
        map.insert(gate_id.to_string(), s);
        s
    }

    pub fn lookup_gate_choice_label(&self, gate_id: &str, choice_id: &str) -> Option<String> {
        let ledger = self.mission.ledger.get();
        let in_ledger = ledger
            .open_gates
            .iter()
            .chain(ledger.child_open_gates.iter())
            .find(|g| g.id == gate_id)
            .and_then(|g| g.choices.iter().find(|c| c.id == choice_id))
            .map(|c| c.label.trim().to_string())
            .filter(|s| !s.is_empty());
        if in_ledger.is_some() {
            return in_ledger;
        }
        let overview = self.nav.overview.get();
        overview
            .open_gates
            .iter()
            .find(|g| g.id == gate_id)
            .and_then(|g| g.choices.iter().find(|c| c.id == choice_id))
            .map(|c| c.label.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                overview
                    .attention
                    .items
                    .iter()
                    .find(|a| a.gate_id.as_deref() == Some(gate_id))
                    .and_then(|a| a.choices.iter().find(|c| c.id == choice_id))
                    .map(|c| c.label.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
    }

    pub fn lookup_gate_input_meta(&self, gate_id: &str) -> Option<GateResolveInputMeta> {
        let ledger = self.mission.ledger.get();
        if let Some(g) = ledger
            .open_gates
            .iter()
            .chain(ledger.child_open_gates.iter())
            .find(|g| g.id == gate_id)
        {
            return Some(GateResolveInputMeta {
                kind: g.kind.clone(),
                is_secret: g.is_secret,
                prefill: g.prefill.clone(),
            });
        }
        let overview = self.nav.overview.get();
        if let Some(g) = overview.open_gates.iter().find(|g| g.id == gate_id) {
            return Some(GateResolveInputMeta {
                kind: g.kind.clone(),
                is_secret: g.is_secret,
                prefill: g.prefill.clone(),
            });
        }
        overview
            .attention
            .items
            .iter()
            .find(|a| a.gate_id.as_deref() == Some(gate_id))
            .map(|a| GateResolveInputMeta {
                kind: a.kind.clone(),
                is_secret: None,
                prefill: None,
            })
    }

    pub fn resolve_gate(&self, gate_id: &str, choice: &str, digest: &str, revision: i64) {
        self.resolve_gate_with_note(gate_id, choice, digest, revision, "");
    }

    pub fn resolve_gate_with_note(
        &self,
        gate_id: &str,
        choice: &str,
        digest: &str,
        revision: i64,
        note: &str,
    ) {
        let transport = self.transport();
        let input_meta = self.lookup_gate_input_meta(gate_id);
        let effects = self.dispatch_gate_event(GateEvent::Intent(GateIntent::Resolve {
            gate_id: gate_id.to_string(),
            choice: choice.to_string(),
            digest: digest.to_string(),
            revision,
            note: note.to_string(),
            has_transport: transport.is_some(),
            input_meta,
        }));
        let mut payload = None;
        let mut immediate_effects = Vec::new();
        for fx in effects {
            match fx {
                GateEffect::CallResolveRpc { payload: p } => payload = Some(p),
                other => immediate_effects.push(other),
            }
        }
        if !immediate_effects.is_empty() {
            self.apply_gate_effects(immediate_effects);
        }
        let Some(tr) = transport else {
            return;
        };
        let Some(payload) = payload else {
            return;
        };

        let rpc_value = payload.to_rpc_value();
        let note_for_retry = payload.note.clone();
        let gate_key = gate_id.to_string();
        let choice_owned = choice.to_string();
        let choice_label = self.lookup_gate_choice_label(gate_id, choice);
        let success_notice =
            crate::ui_copy::format_gate_resolved_toast(&choice_owned, choice_label.as_deref());
        let digest_owned = digest.to_string();
        let st = self.clone();

        rpc_spawn(async move {
            let res =
                blocking(move || tr.call("gate.resolve", rpc_value, Duration::from_secs(20))).await;
            let mapped = match res {
                Ok(Ok(_)) => Ok(()),
                Ok(Err(e)) => Err(GateResolveError::Rpc {
                    code: e.code.clone(),
                    message: e.message.clone(),
                    display: e.to_string(),
                }),
                Err(e) => Err(GateResolveError::Task(e.to_string())),
            };
            let post_effects = st.dispatch_gate_event(GateEvent::ResolveFinished {
                gate_id: gate_key,
                choice: choice_owned,
                digest: digest_owned,
                revision,
                note: note_for_retry,
                success_notice,
                result: mapped,
            });
            st.apply_gate_effects(post_effects);
        });
    }

    pub fn submit_step_up(&self) {
        let transport = self.transport();
        let effects = self.dispatch_gate_event(GateEvent::Intent(GateIntent::SubmitStepUp {
            has_transport: transport.is_some(),
        }));
        let Some(code) = effects.into_iter().find_map(|fx| match fx {
            GateEffect::CallStepUpRpc { code } => Some(code),
            _ => None,
        }) else {
            return;
        };
        let Some(tr) = transport else {
            return;
        };
        let jwk = self.infra.dpop.public_jwk_value();
        let st = self.clone();
        rpc_spawn(async move {
            let res = blocking(move || tr.step_up(&code, jwk)).await;
            let mapped = match res {
                Ok(Ok(scopes)) => Ok(scopes),
                Ok(Err(e)) => Err(GateStepUpError::Rpc(e.to_string())),
                Err(e) => Err(GateStepUpError::Task(e.to_string())),
            };
            let post_effects = st.dispatch_gate_event(GateEvent::StepUpFinished(mapped));
            st.apply_gate_effects(post_effects);
        });
    }
}
