use std::collections::{HashMap, HashSet};

use chrono::Utc;
use handler_core::{
    GateKind, GateResolver, OrchestrationDispatch, OrchestrationGate, OrchestrationMessage,
    OrchestrationRun, OrchestrationTask, MAX_BOUNCE_COUNT,
};
use rusqlite::{params, OptionalExtension};
use uuid::Uuid;

use crate::error::{StoreError, StoreResult};
use crate::store::GraphStore;

/// Strict gate resolution input enforcing authorization and evidence rules.
#[derive(Debug, Clone)]
pub struct ResolveGateInput<'a> {
    pub gate_id: &'a str,
    pub decision: &'a str,
    pub resolver_kind: GateResolver,
    pub resolver_actor: &'a str,
    pub note: Option<&'a str>,
    pub evidence_path: Option<&'a str>,
    pub run_verified: bool,
}

impl GraphStore {
    pub fn create_orchestration_run(
        &self,
        session_id: &str,
        name: &str,
        mode: &str,
    ) -> StoreResult<OrchestrationRun> {
        let now = Utc::now().timestamp();
        let id = format!("orch_{}", &Uuid::new_v4().simple().to_string()[..12]);
        self.conn().execute(
            "INSERT INTO orchestration_runs (id, session_id, name, mode, status, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 'running', ?5, ?6)",
            params![id, session_id, name, mode, now, now],
        )?;
        Ok(OrchestrationRun {
            id,
            session_id: session_id.to_string(),
            name: name.to_string(),
            mode: mode.to_string(),
            status: "running".to_string(),
            created_at: now,
            updated_at: now,
        })
    }

    pub fn list_orchestration_runs(&self, limit: usize) -> StoreResult<Vec<OrchestrationRun>> {
        let mut stmt = self.conn().prepare(
            "SELECT id, session_id, name, mode, status, created_at, updated_at
             FROM orchestration_runs ORDER BY updated_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit.max(1) as i64], |r| {
            Ok(OrchestrationRun {
                id: r.get(0)?,
                session_id: r.get(1)?,
                name: r.get(2)?,
                mode: r.get(3)?,
                status: r.get(4)?,
                created_at: r.get(5)?,
                updated_at: r.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn add_orchestration_task(
        &self,
        run_id: &str,
        title: &str,
        spec: &str,
        depends_on: &[String],
    ) -> StoreResult<OrchestrationTask> {
        let now = Utc::now().timestamp();
        let id = format!("task_{}", &Uuid::new_v4().simple().to_string()[..10]);
        let existing = self.list_orchestration_tasks(run_id)?;
        let existing_ids: HashSet<&str> = existing.iter().map(|t| t.id.as_str()).collect();
        for dep in depends_on {
            if dep == &id {
                return Err(StoreError::InvariantViolation("task cannot depend on itself".into()));
            }
            if !existing_ids.contains(dep.as_str()) {
                return Err(StoreError::NodeNotFound(format!(
                    "dependency task `{dep}` not found in run `{run_id}`"
                )));
            }
        }
        let all_deps_done = !depends_on.is_empty()
            && depends_on.iter().all(|dep| {
                existing
                    .iter()
                    .find(|t| &t.id == dep)
                    .is_some_and(|t| t.status == "completed")
            });
        let initial_status = if depends_on.is_empty() || all_deps_done {
            "ready"
        } else {
            "pending"
        };
        let deps_json = serde_json::to_string(depends_on)?;
        self.conn().execute(
            "INSERT INTO orchestration_tasks (id, run_id, title, spec, depends_on_json, status, bounce_count, evidence_path, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, NULL, ?7, ?8)",
            params![id, run_id, title, spec, deps_json, initial_status, now, now],
        )?;
        Ok(OrchestrationTask {
            id,
            run_id: run_id.to_string(),
            title: title.to_string(),
            spec: spec.to_string(),
            depends_on: depends_on.to_vec(),
            status: initial_status.to_string(),
            bounce_count: 0,
            evidence_path: None,
            created_at: now,
            updated_at: now,
        })
    }

    /// Recomputes `pending` -> `ready` for tasks whose dependencies are all `completed` and validates acyclicity.
    pub fn compute_ready_tasks(&self, run_id: &str) -> StoreResult<Vec<OrchestrationTask>> {
        let mut tasks = self.list_orchestration_tasks(run_id)?;
        // Kahn cycle check
        let mut indeg: HashMap<String, usize> = HashMap::new();
        let mut adj: HashMap<String, Vec<String>> = HashMap::new();
        for t in &tasks {
            indeg.entry(t.id.clone()).or_insert(0);
            for dep in &t.depends_on {
                *indeg.entry(t.id.clone()).or_insert(0) += 1;
                adj.entry(dep.clone()).or_default().push(t.id.clone());
            }
        }
        let mut q: Vec<String> = indeg
            .iter()
            .filter_map(|(k, v)| if *v == 0 { Some(k.clone()) } else { None })
            .collect();
        let mut visited = 0usize;
        while let Some(cur) = q.pop() {
            visited += 1;
            if let Some(children) = adj.get(&cur) {
                for ch in children {
                    if let Some(d) = indeg.get_mut(ch) {
                        *d -= 1;
                        if *d == 0 {
                            q.push(ch.clone());
                        }
                    }
                }
            }
        }
        if visited != tasks.len() {
            return Err(StoreError::InvariantViolation(
                "orchestration DAG contains a dependency cycle".into(),
            ));
        }

        let completed: HashSet<String> = tasks
            .iter()
            .filter(|t| t.status == "completed")
            .map(|t| t.id.clone())
            .collect();
        let now = Utc::now().timestamp();
        for t in &mut tasks {
            if t.status == "pending" && t.depends_on.iter().all(|d| completed.contains(d)) {
                t.status = "ready".to_string();
                t.updated_at = now;
                self.conn().execute(
                    "UPDATE orchestration_tasks SET status = 'ready', updated_at = ?1 WHERE id = ?2",
                    params![now, t.id],
                )?;
            }
        }
        Ok(tasks.into_iter().filter(|t| t.status == "ready").collect())
    }

    pub fn list_orchestration_tasks(&self, run_id: &str) -> StoreResult<Vec<OrchestrationTask>> {
        let mut stmt = self.conn().prepare(
            "SELECT id, run_id, title, spec, depends_on_json, status, bounce_count, evidence_path, created_at, updated_at
             FROM orchestration_tasks WHERE run_id = ?1 ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map(params![run_id], |r| {
            let deps_raw: String = r.get(4)?;
            let depends_on: Vec<String> = serde_json::from_str(&deps_raw).unwrap_or_default();
            Ok(OrchestrationTask {
                id: r.get(0)?,
                run_id: r.get(1)?,
                title: r.get(2)?,
                spec: r.get(3)?,
                depends_on,
                status: r.get(5)?,
                bounce_count: r.get::<_, i64>(6)? as u8,
                evidence_path: r.get(7)?,
                created_at: r.get(8)?,
                updated_at: r.get(9)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn create_dispatch(
        &self,
        task_id: &str,
        worker_kind: &str,
        host_id: &str,
        model_id: Option<&str>,
        effort: Option<&str>,
    ) -> StoreResult<OrchestrationDispatch> {
        let now = Utc::now().timestamp();
        let id = format!("disp_{}", &Uuid::new_v4().simple().to_string()[..10]);
        let tx = self.conn().unchecked_transaction()?;
        tx.execute(
            "INSERT INTO orchestration_dispatches (id, task_id, worker_kind, host_id, model_id, effort, status, summary, duration_ms, started_at, finished_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'running', NULL, 0, ?7, NULL)",
            params![id, task_id, worker_kind, host_id, model_id, effort, now],
        )?;
        tx.execute(
            "UPDATE orchestration_tasks SET status = 'dispatched', updated_at = ?1 WHERE id = ?2",
            params![now, task_id],
        )?;
        tx.commit()?;
        Ok(OrchestrationDispatch {
            id,
            task_id: task_id.to_string(),
            worker_kind: worker_kind.to_string(),
            host_id: host_id.to_string(),
            model_id: model_id.map(ToString::to_string),
            effort: effort.map(ToString::to_string),
            status: "running".to_string(),
            summary: None,
            duration_ms: 0,
            started_at: now,
            finished_at: None,
        })
    }

    pub fn complete_dispatch(
        &self,
        dispatch_id: &str,
        status: &str,
        summary: &str,
        evidence_path: Option<&str>,
        duration_ms: i64,
    ) -> StoreResult<String> {
        let now = Utc::now().timestamp();
        let (task_id, run_id): (String, String) = self
            .conn()
            .query_row(
                "SELECT d.task_id, t.run_id
                 FROM orchestration_dispatches d
                 JOIN orchestration_tasks t ON t.id = d.task_id
                 WHERE d.id = ?1",
                params![dispatch_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| StoreError::NodeNotFound(format!("dispatch `{dispatch_id}` not found")))?;

        let bounce_inc = if status == "partial" || status == "retry" {
            1
        } else {
            0
        };
        let next_task_status = match status {
            "completed" | "done" => "completed",
            "blocked" => "blocked",
            "failed" => "failed",
            "partial" | "retry" => "ready",
            other => other,
        };
        let cur_bounce: i64 = self.conn().query_row(
            "SELECT bounce_count FROM orchestration_tasks WHERE id = ?1",
            params![task_id],
            |r| r.get(0),
        )?;
        let new_bounce = cur_bounce + bounce_inc;
        let effective_status = if new_bounce > MAX_BOUNCE_COUNT as i64 && next_task_status == "ready" {
            "blocked"
        } else {
            next_task_status
        };

        self.conn().execute(
            "UPDATE orchestration_dispatches SET status = ?1, summary = ?2, duration_ms = ?3, finished_at = ?4 WHERE id = ?5",
            params![status, summary, duration_ms, now, dispatch_id],
        )?;
        self.conn().execute(
            "UPDATE orchestration_tasks SET status = ?1, bounce_count = ?2, evidence_path = COALESCE(?3, evidence_path), updated_at = ?4 WHERE id = ?5",
            params![effective_status, new_bounce, evidence_path, now, task_id],
        )?;
        if effective_status == "completed" {
            let _ = self.compute_ready_tasks(&run_id)?;
        }
        Ok(effective_status.to_string())
    }

    pub fn list_dispatches(&self, run_id: Option<&str>) -> StoreResult<Vec<OrchestrationDispatch>> {
        let mut out = Vec::new();
        if let Some(rid) = run_id.map(str::trim).filter(|s| !s.is_empty()) {
            let mut stmt = self.conn().prepare(
                "SELECT d.id, d.task_id, d.worker_kind, d.host_id, d.model_id, d.effort, d.status, d.summary, d.duration_ms, d.started_at, d.finished_at
                 FROM orchestration_dispatches d
                 JOIN orchestration_tasks t ON t.id = d.task_id
                 LEFT JOIN orchestration_runs r ON r.id = t.run_id
                 WHERE t.run_id = ?1 OR r.session_id = ?1
                 ORDER BY d.started_at DESC
                 LIMIT 120",
            )?;
            let rows = stmt.query_map(params![rid], row_to_dispatch)?;
            for row in rows {
                out.push(row?);
            }
        } else {
            let mut stmt = self.conn().prepare(
                "SELECT id, task_id, worker_kind, host_id, model_id, effort, status, summary, duration_ms, started_at, finished_at
                 FROM orchestration_dispatches ORDER BY started_at DESC LIMIT 120",
            )?;
            let rows = stmt.query_map([], row_to_dispatch)?;
            for row in rows {
                out.push(row?);
            }
        }
        Ok(out)
    }

    /// Returns `(dispatch, task_objective, worker_id, session_id)` for richer Subagent UI lists.
    pub fn list_dispatches_enriched(
        &self,
        run_id: Option<&str>,
    ) -> StoreResult<Vec<(OrchestrationDispatch, String, String, String)>> {
        let mut out = Vec::new();
        let sql = if run_id.map(str::trim).is_some_and(|s| !s.is_empty()) {
            "SELECT d.id, d.task_id, d.worker_kind, d.host_id, d.model_id, d.effort, d.status, d.summary, d.duration_ms, d.started_at, d.finished_at,
                    COALESCE(t.objective, ''), COALESCE(t.worker_id, ''), COALESCE(r.session_id, t.run_id)
             FROM orchestration_dispatches d
             LEFT JOIN orchestration_tasks t ON t.id = d.task_id
             LEFT JOIN orchestration_runs r ON r.id = t.run_id
             WHERE t.run_id = ?1 OR r.session_id = ?1
             ORDER BY d.started_at DESC
             LIMIT 120"
        } else {
            "SELECT d.id, d.task_id, d.worker_kind, d.host_id, d.model_id, d.effort, d.status, d.summary, d.duration_ms, d.started_at, d.finished_at,
                    COALESCE(t.objective, ''), COALESCE(t.worker_id, ''), COALESCE(r.session_id, COALESCE(t.run_id, ''))
             FROM orchestration_dispatches d
             LEFT JOIN orchestration_tasks t ON t.id = d.task_id
             LEFT JOIN orchestration_runs r ON r.id = t.run_id
             ORDER BY d.started_at DESC
             LIMIT 120"
        };
        let mut stmt = self.conn().prepare(sql)?;
        let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<(OrchestrationDispatch, String, String, String)> {
            let disp = row_to_dispatch(row)?;
            let objective: String = row.get(11)?;
            let worker_id: String = row.get(12)?;
            let session_id: String = row.get(13)?;
            Ok((disp, objective, worker_id, session_id))
        };
        if let Some(rid) = run_id.map(str::trim).filter(|s| !s.is_empty()) {
            for r in stmt.query_map(params![rid], map_row)? {
                out.push(r?);
            }
        } else {
            for r in stmt.query_map([], map_row)? {
                out.push(r?);
            }
        }
        Ok(out)
    }

    pub fn append_orchestration_message(
        &self,
        run_id: &str,
        from_actor: &str,
        to_actor: &str,
        kind: &str,
        subject: &str,
        body: &str,
    ) -> StoreResult<OrchestrationMessage> {
        let now = Utc::now().timestamp();
        let id = format!("msg_{}", &Uuid::new_v4().simple().to_string()[..10]);
        self.conn().execute(
            "INSERT INTO orchestration_messages (id, run_id, from_actor, to_actor, kind, subject, body, read_flag, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8)",
            params![id, run_id, from_actor, to_actor, kind, subject, body, now],
        )?;
        Ok(OrchestrationMessage {
            id,
            run_id: run_id.to_string(),
            from_actor: from_actor.to_string(),
            to_actor: to_actor.to_string(),
            kind: kind.to_string(),
            subject: subject.to_string(),
            body: body.to_string(),
            read_flag: false,
            created_at: now,
        })
    }

    pub fn list_orchestration_messages(
        &self,
        run_id: &str,
    ) -> StoreResult<Vec<OrchestrationMessage>> {
        let mut stmt = self.conn().prepare(
            "SELECT id, run_id, from_actor, to_actor, kind, subject, body, read_flag, created_at
             FROM orchestration_messages WHERE run_id = ?1 ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map(params![run_id], |r| {
            Ok(OrchestrationMessage {
                id: r.get(0)?,
                run_id: r.get(1)?,
                from_actor: r.get(2)?,
                to_actor: r.get(3)?,
                kind: r.get(4)?,
                subject: r.get(5)?,
                body: r.get(6)?,
                read_flag: r.get::<_, i64>(7)? != 0,
                created_at: r.get(8)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn create_gate(
        &self,
        run_id: &str,
        task_id: Option<&str>,
        kind: GateKind,
        reason: &str,
    ) -> StoreResult<OrchestrationGate> {
        let now = Utc::now().timestamp();
        let id = format!("gate_{}", &Uuid::new_v4().simple().to_string()[..10]);
        self.conn().execute(
            "INSERT INTO orchestration_gates (id, run_id, task_id, kind, reason, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'pending', ?6)",
            params![id, run_id, task_id, kind.as_str(), reason, now],
        )?;
        if let Some(tid) = task_id {
            let _ = self.conn().execute(
                "UPDATE orchestration_tasks SET status = 'blocked', updated_at = ?1 WHERE id = ?2",
                params![now, tid],
            );
        }
        Ok(OrchestrationGate {
            id,
            run_id: run_id.to_string(),
            task_id: task_id.map(ToString::to_string),
            kind: kind.as_str().to_string(),
            reason: reason.to_string(),
            status: "pending".to_string(),
            resolved_by_kind: None,
            resolved_by_actor: None,
            resolution_note: None,
            created_at: now,
            resolved_at: None,
        })
    }

    pub fn list_pending_gates(
        &self,
        run_id: Option<&str>,
    ) -> StoreResult<Vec<OrchestrationGate>> {
        let mut out = Vec::new();
        if let Some(rid) = run_id {
            let mut stmt = self.conn().prepare(
                "SELECT id, run_id, task_id, kind, reason, status, resolved_by_kind, resolved_by_actor, resolution_note, created_at, resolved_at
                 FROM orchestration_gates WHERE run_id = ?1 AND status = 'pending' ORDER BY created_at ASC",
            )?;
            let rows = stmt.query_map(params![rid], row_to_gate)?;
            for row in rows {
                out.push(row?);
            }
        } else {
            let mut stmt = self.conn().prepare(
                "SELECT id, run_id, task_id, kind, reason, status, resolved_by_kind, resolved_by_actor, resolution_note, created_at, resolved_at
                 FROM orchestration_gates WHERE status = 'pending' ORDER BY created_at DESC LIMIT 100",
            )?;
            let rows = stmt.query_map([], row_to_gate)?;
            for row in rows {
                out.push(row?);
            }
        }
        Ok(out)
    }

    /// Strict authorization-checked Decision Gate resolution (`design-v0-6.md` §2 & §10.4).
    pub fn resolve_gate(&self, input: ResolveGateInput<'_>) -> StoreResult<OrchestrationGate> {
        let decision = input.decision.trim().to_ascii_lowercase();
        if !matches!(decision.as_str(), "approved" | "rejected" | "approve" | "reject") {
            return Err(StoreError::InvariantViolation(format!(
                "invalid gate decision `{}`; expected approved|rejected",
                input.decision
            )));
        }
        let normalized_status = if decision.starts_with("approv") {
            "approved"
        } else {
            "rejected"
        };

        let existing = self
            .conn()
            .query_row(
                "SELECT id, run_id, task_id, kind, reason, status, resolved_by_kind, resolved_by_actor, resolution_note, created_at, resolved_at
                 FROM orchestration_gates WHERE id = ?1",
                params![input.gate_id],
                row_to_gate,
            )
            .optional()?
            .ok_or_else(|| StoreError::NodeNotFound(format!("gate `{}` not found", input.gate_id)))?;

        if existing.status != "pending" {
            return Err(StoreError::InvariantViolation(format!(
                "CONFLICT: gate `{}` already resolved as `{}`",
                existing.id, existing.status
            )));
        }

        if normalized_status == "approved" {
            if !input.resolver_kind.is_authorized_approver() {
                return Err(StoreError::InvariantViolation(
                    "FORBIDDEN: plain Worker cannot self-approve a Decision Gate; requires Human, Coordinator, Supervisor, or JevVerifier"
                        .to_string(),
                ));
            }
            if existing.kind == GateKind::RunRequiredGate.as_str() && !input.run_verified {
                return Err(StoreError::InvariantViolation(
                    "FORBIDDEN: RunRequiredGate cannot be approved while run_required is still false"
                        .to_string(),
                ));
            }
            if existing.kind == GateKind::JevEvidenceGate.as_str()
                && input
                    .evidence_path
                    .map(str::trim)
                    .is_none_or(str::is_empty)
            {
                return Err(StoreError::InvariantViolation(
                    "FORBIDDEN: JevEvidenceGate requires a non-empty evidence_path for approval"
                        .to_string(),
                ));
            }
        }

        let now = Utc::now().timestamp();
        self.conn().execute(
            "UPDATE orchestration_gates
             SET status = ?1, resolved_by_kind = ?2, resolved_by_actor = ?3, resolution_note = ?4, resolved_at = ?5
             WHERE id = ?6",
            params![
                normalized_status,
                input.resolver_kind.as_str(),
                input.resolver_actor,
                input.note,
                now,
                existing.id
            ],
        )?;

        if let Some(ref tid) = existing.task_id {
            let next_task = if normalized_status == "approved" {
                "ready"
            } else {
                "failed"
            };
            let _ = self.conn().execute(
                "UPDATE orchestration_tasks SET status = ?1, evidence_path = COALESCE(?2, evidence_path), updated_at = ?3 WHERE id = ?4",
                params![next_task, input.evidence_path, now, tid],
            );
        }

        Ok(OrchestrationGate {
            status: normalized_status.to_string(),
            resolved_by_kind: Some(input.resolver_kind.as_str().to_string()),
            resolved_by_actor: Some(input.resolver_actor.to_string()),
            resolution_note: input.note.map(ToString::to_string),
            resolved_at: Some(now),
            ..existing
        })
    }
}

fn row_to_dispatch(r: &rusqlite::Row<'_>) -> rusqlite::Result<OrchestrationDispatch> {
    Ok(OrchestrationDispatch {
        id: r.get(0)?,
        task_id: r.get(1)?,
        worker_kind: r.get(2)?,
        host_id: r.get(3)?,
        model_id: r.get(4)?,
        effort: r.get(5)?,
        status: r.get(6)?,
        summary: r.get(7)?,
        duration_ms: r.get(8)?,
        started_at: r.get(9)?,
        finished_at: r.get(10)?,
    })
}

fn row_to_gate(r: &rusqlite::Row<'_>) -> rusqlite::Result<OrchestrationGate> {
    Ok(OrchestrationGate {
        id: r.get(0)?,
        run_id: r.get(1)?,
        task_id: r.get(2)?,
        kind: r.get(3)?,
        reason: r.get(4)?,
        status: r.get(5)?,
        resolved_by_kind: r.get(6)?,
        resolved_by_actor: r.get(7)?,
        resolution_note: r.get(8)?,
        created_at: r.get(9)?,
        resolved_at: r.get(10)?,
    })
}
