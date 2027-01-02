use super::*;

impl SqliteGateRepo {
    pub(super) fn create(&self, input: CreateGateInput) -> BoxFuture<'_, (GateRecord, bool, bool)> {
        let db = self.db.clone();
        let bus = self.bus.clone();
        Box::pin(async move {
            let tt = truncate_chars(&input.title, 512);
            let sm = truncate_chars(&input.summary, 4096);
            let cj = serde_json::to_string(&input.choices).unwrap_or_else(|_| "[]".into());
            let cx = serde_json::to_string(&input.context).unwrap_or_else(|_| "{}".into());
            let ad = action_digest(&input.action);
            let act = input.action;
            let (g, deduped, updated_waiting_gate, ev) = db
                .run(
                    move |conn| -> anyhow::Result<(
                        GateRecord,
                        bool,
                        bool,
                        Option<EventEnvelope>,
                    )> {
                        let tx = conn.transaction()?;
                        if let Some(k) = &input.idempotency_key {
                            let ex: Option<GateRecord> = tx
                                .query_row(
                                    &format!(
                                        "SELECT {} FROM gates WHERE idempotency_key = ?",
                                        GATE_COLS
                                    ),
                                    params![k],
                                    gate_from_row,
                                )
                                .optional()?;
                            if let Some(g) = ex {
                                tx.commit()?;
                                return Ok((g, true, false, None));
                            }
                        }
                        let id = new_id("gate");
                        let now = now_ms();
                        tx.execute(
                            "INSERT INTO gates(id,task_id,kind,status,title,summary,risk_class,action_digest,choices_json,recommended,context_json,created_at,idempotency_key) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)",
                            params![
                                id,
                                input.task_id,
                                input.kind,
                                "open",
                                tt,
                                sm,
                                input.risk_class,
                                ad,
                                cj,
                                input.recommended,
                                cx,
                                now,
                                input.idempotency_key
                            ],
                        )?;
                        let mut updated_waiting_gate = false;
                        if let Some(tid_str) = &input.task_id
                            && let Some(cur_st) = tx
                                .query_row(
                                    "SELECT status FROM tasks WHERE id = ?",
                                    params![tid_str],
                                    |r| r.get::<_, String>(0),
                                )
                                .optional()?
                            && let Ok(cur) = workstation_domain::TaskStatus::parse(&cur_st)
                            && matches!(
                                cur,
                                workstation_domain::TaskStatus::Running
                                    | workstation_domain::TaskStatus::Verifying
                                    | workstation_domain::TaskStatus::Repairing
                            )
                            && workstation_domain::validate_task_status_transition(
                                cur,
                                workstation_domain::TaskStatus::WaitingGate,
                            )
                            .is_ok()
                        {
                            let n = tx.execute(
                                "UPDATE tasks SET status=?1, updated_at=?2 WHERE id=?3",
                                params![
                                    workstation_domain::TaskStatus::WaitingGate.as_str(),
                                    now,
                                    tid_str
                                ],
                            )?;
                            updated_waiting_gate = n > 0;
                        }
                        let g: GateRecord = tx.query_row(
                            &format!("SELECT {} FROM gates WHERE id = ?", GATE_COLS),
                            params![id],
                            gate_from_row,
                        )?;
                        let ev_tx = emit_event_tx(
                            &tx,
                            g.task_id.as_deref(),
                            None,
                            "gate_opened",
                            json!({ "gate": g, "action": act }),
                        )?;
                        tx.commit()?;
                        Ok((g, false, updated_waiting_gate, Some(ev_tx)))
                    },
                )
                .await
                .map_err(map_repo_anyhow)?;
            if let Some(ev) = ev {
                bus.broadcast(&ev);
            }
            Ok((g, deduped, updated_waiting_gate))
        })
    }

    pub(super) fn resolve(&self, req: GateResolveRequest) -> BoxFuture<'_, (GateRecord, bool)> {
        let db = self.db.clone();
        let bus = self.bus.clone();
        Box::pin(async move {
            let (updated, transitioned, ev) = db
                .run(
                    move |conn| -> anyhow::Result<(GateRecord, bool, Option<EventEnvelope>)> {
                        let tx = conn.transaction()?;
                        let g: Option<GateRecord> = tx
                            .query_row(
                                &format!("SELECT {} FROM gates WHERE id = ?", GATE_COLS),
                                params![req.gate_id],
                                gate_from_row,
                            )
                            .optional()?;
                        let Some(g) = g else {
                            return Err(anyhow::anyhow!("GATE_NOT_FOUND:gate not found"));
                        };
                        if g.status != "open" {
                            if g.choice.as_deref() == Some(req.choice.as_str()) {
                                tx.commit()?;
                                return Ok((g, false, None));
                            }
                            return Err(anyhow::anyhow!(
                                "GATE_ALREADY_RESOLVED:gate {} already {}",
                                g.id,
                                g.status
                            ));
                        }
                        if let Some(exp) = req.expected_revision
                            && exp != g.revision
                        {
                            return Err(anyhow::anyhow!(
                                "VERSION_CONFLICT:gate revision mismatch"
                            ));
                        }
                        if let Some(d) = &req.action_digest
                            && d != &g.action_digest
                        {
                            return Err(anyhow::anyhow!(
                                "VERSION_CONFLICT:gate actionDigest mismatch"
                            ));
                        }
                        if !g.choices.is_empty() && !g.choices.iter().any(|c| c.id == req.choice) {
                            let allowed: Vec<&str> =
                                g.choices.iter().map(|c| c.id.as_str()).collect();
                            return Err(anyhow::anyhow!(
                                "INVALID_INPUT:choice '{}' 不在该门禁允许的选项内（可选: {}）",
                                req.choice,
                                allowed.join(", ")
                            ));
                        }
                        let now = now_ms();
                        let changed = tx.execute(
                            "UPDATE gates SET status='resolved', choice=?, revision=revision+1, resolved_at=? WHERE id=? AND status='open'",
                            params![req.choice, now, req.gate_id],
                        )?;
                        if changed == 0 {
                            return Err(anyhow::anyhow!(
                                "GATE_ALREADY_RESOLVED:gate {} already resolved",
                                g.id
                            ));
                        }
                        let is_secret_input =
                            g.kind == "input_request" && g.is_secret == Some(true);
                        if !is_secret_input
                            && let Some(note) = &req.note
                        {
                            tx.execute(
                                "INSERT INTO gate_notes(gate_id,note) VALUES (?,?) ON CONFLICT(gate_id) DO UPDATE SET note=excluded.note",
                                params![req.gate_id, note],
                            )?;
                        }
                        let updated: GateRecord = tx.query_row(
                            &format!("SELECT {} FROM gates WHERE id = ?", GATE_COLS),
                            params![req.gate_id],
                            gate_from_row,
                        )?;
                        let choice_label = g
                            .choices
                            .iter()
                            .find(|c| c.id == req.choice)
                            .map(|c| c.label.trim())
                            .filter(|lbl| !lbl.is_empty());
                        let mut ev_payload = json!({
                            "gateId": updated.id,
                            "choice": updated.choice,
                            "revision": updated.revision
                        });
                        if let Some(lbl) = choice_label {
                            ev_payload["choiceLabel"] = json!(lbl);
                        }
                        let ev_tx = emit_event_tx(
                            &tx,
                            updated.task_id.as_deref(),
                            None,
                            "gate_resolved",
                            ev_payload,
                        )?;
                        tx.commit()?;
                        Ok((updated, true, Some(ev_tx)))
                    },
                )
                .await
                .map_err(map_repo_anyhow)?;
            if let Some(ev) = ev {
                bus.broadcast(&ev);
            }
            Ok((updated, transitioned))
        })
    }

    pub(super) fn cancel_from_driver(&self, gate_id: &str) -> BoxFuture<'_, Option<GateRecord>> {
        let db = self.db.clone();
        let bus = self.bus.clone();
        let gid = gate_id.to_string();
        Box::pin(async move {
            let (out, ev) = db
                .run(
                    move |conn| -> anyhow::Result<(Option<GateRecord>, Option<EventEnvelope>)> {
                        let tx = conn.transaction()?;
                        let changed = tx.execute(
                            "UPDATE gates SET status='cancelled', revision=revision+1, resolved_at=? WHERE id=? AND status='open'",
                            params![now_ms(), gid],
                        )?;
                        if changed == 0 {
                            tx.commit()?;
                            return Ok((None, None));
                        }
                        let g: GateRecord = tx.query_row(
                            &format!("SELECT {} FROM gates WHERE id = ?", GATE_COLS),
                            params![gid],
                            gate_from_row,
                        )?;
                        let ev = emit_event_tx(
                            &tx,
                            g.task_id.as_deref(),
                            None,
                            "gate_cancelled",
                            json!({ "gateId": g.id, "revision": g.revision }),
                        )?;
                        tx.commit()?;
                        Ok((Some(g), Some(ev)))
                    },
                )
                .await
                .map_err(map_repo_anyhow)?;
            if let Some(ev) = ev {
                bus.broadcast(&ev);
            }
            Ok(out)
        })
    }
}
