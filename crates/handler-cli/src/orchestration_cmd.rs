use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::{Args, Subcommand};
use handler_core::{handler_home_dir, GateKind, GateResolver};
use handler_store::{GraphStore, ResolveGateInput};
use serde_json::json;

pub fn default_orchestration_db_path(explicit: Option<PathBuf>) -> PathBuf {
    explicit.unwrap_or_else(|| handler_home_dir().join("orchestration.db"))
}

#[derive(Debug, Args)]
pub struct StatusArgs {
    /// Path to orchestration SQLite DB (defaults to ~/.handler/orchestration.db).
    #[arg(long)]
    pub db: Option<PathBuf>,
    /// Output machine-readable JSON.
    #[arg(long)]
    pub json: bool,
    /// Include full tasks, dispatches, gates, and messages payload.
    #[arg(long)]
    pub full: bool,
}

#[derive(Debug, Subcommand)]
pub enum OrchestrationCommand {
    /// Create a new orchestration run (`solo | delegate | cluster`).
    RunCreate {
        #[arg(long, default_value = "cli-session")]
        session_id: String,
        #[arg(long)]
        name: String,
        #[arg(long, default_value = "cluster")]
        mode: String,
        #[arg(long)]
        db: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Add a task node to an orchestration run with optional DAG dependencies.
    TaskAdd {
        #[arg(long)]
        run_id: String,
        #[arg(long)]
        title: String,
        #[arg(long)]
        spec: String,
        #[arg(long = "depends-on")]
        depends_on: Vec<String>,
        #[arg(long)]
        db: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Dispatch a ready task to a worker on a specified execution host/model/effort.
    Dispatch {
        #[arg(long)]
        task_id: String,
        #[arg(long, default_value = "worker")]
        worker_kind: String,
        #[arg(long, default_value = "host_local")]
        host_id: String,
        #[arg(long)]
        model_id: Option<String>,
        #[arg(long)]
        effort: Option<String>,
        #[arg(long)]
        db: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Send a structured orchestration message (coordinator/worker mailbox).
    Send {
        #[arg(long)]
        run_id: String,
        #[arg(long, default_value = "coordinator")]
        from_actor: String,
        #[arg(long)]
        to_actor: String,
        #[arg(long, default_value = "instruction")]
        kind: String,
        #[arg(long)]
        subject: String,
        #[arg(long)]
        body: String,
        #[arg(long)]
        db: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Create a Decision Gate blocking a run or task.
    GateCreate {
        #[arg(long)]
        run_id: String,
        #[arg(long)]
        task_id: Option<String>,
        #[arg(long, default_value = "destructive_exploit_gate")]
        kind: String,
        #[arg(long)]
        reason: String,
        #[arg(long)]
        db: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Resolve a pending Decision Gate (strictly enforces resolver authorization).
    GateResolve {
        #[arg(long)]
        gate_id: String,
        #[arg(long)]
        decision: String,
        #[arg(long, default_value = "human")]
        resolver_kind: String,
        #[arg(long, default_value = "operator")]
        resolver_actor: String,
        #[arg(long)]
        note: Option<String>,
        #[arg(long)]
        evidence_path: Option<String>,
        #[arg(long)]
        run_verified: bool,
        #[arg(long)]
        db: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Report worker dispatch completion / handback status.
    WorkerDone {
        #[arg(long)]
        dispatch_id: String,
        #[arg(long, default_value = "completed")]
        status: String,
        #[arg(long)]
        summary: String,
        #[arg(long)]
        evidence_path: Option<String>,
        #[arg(long, default_value_t = 0)]
        duration_ms: i64,
        #[arg(long)]
        db: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
}

fn open_db(path: &Path) -> Result<GraphStore> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    GraphStore::open(path).with_context(|| format!("failed to open orchestration db {}", path.display()))
}

pub fn cmd_status(args: StatusArgs) -> Result<()> {
    let db_path = default_orchestration_db_path(args.db);
    let store = open_db(&db_path)?;
    let runs = store.list_orchestration_runs(50)?;
    let pending_gates = store.list_pending_gates(None)?;
    let dispatches = store.list_dispatches(None)?;

    if args.full {
        let mut run_details = Vec::new();
        for r in &runs {
            let tasks = store.list_orchestration_tasks(&r.id)?;
            let msgs = store.list_orchestration_messages(&r.id)?;
            run_details.push(json!({
                "run": r,
                "tasks": tasks,
                "messages": msgs,
            }));
        }
        let full_payload = json!({
            "db_path": db_path.display().to_string(),
            "run_count": runs.len(),
            "dispatch_count": dispatches.len(),
            "pending_gate_count": pending_gates.len(),
            "pending_gates": pending_gates,
            "dispatches": dispatches,
            "runs": run_details,
        });
        if args.json {
            println!("{}", serde_json::to_string_pretty(&full_payload)?);
        } else {
            println!(
                "Handler Orchestration DB={} runs={} dispatches={} pending_gates={}",
                db_path.display(),
                runs.len(),
                dispatches.len(),
                pending_gates.len()
            );
            for item in &run_details {
                println!(
                    "  Run {} ({}) mode={} tasks={}",
                    item["run"]["id"],
                    item["run"]["name"],
                    item["run"]["mode"],
                    item["tasks"].as_array().map(|a| a.len()).unwrap_or(0)
                );
            }
        }
        return Ok(());
    }

    if args.json {
        println!(
            "{}",
            serde_json::to_string(&json!({
                "status": "ok",
                "db_path": db_path.display().to_string(),
                "runs": runs.len(),
                "dispatches": dispatches.len(),
                "pending_gates": pending_gates.len(),
                "latest_run_id": runs.first().map(|r| r.id.clone()),
            }))?
        );
    } else {
        println!(
            "runs={} dispatches={} pending_gates={} latest={}",
            runs.len(),
            dispatches.len(),
            pending_gates.len(),
            runs.first().map(|r| r.id.as_str()).unwrap_or("none")
        );
    }
    Ok(())
}

pub fn cmd_orchestration(cmd: OrchestrationCommand) -> Result<()> {
    match cmd {
        OrchestrationCommand::RunCreate {
            session_id,
            name,
            mode,
            db,
            json,
        } => {
            let store = open_db(&default_orchestration_db_path(db))?;
            let run = store.create_orchestration_run(&session_id, &name, &mode)?;
            if json {
                println!("{}", serde_json::to_string(&run)?);
            } else {
                println!("Created run {} ({}) mode={}", run.id, run.name, run.mode);
            }
        }
        OrchestrationCommand::TaskAdd {
            run_id,
            title,
            spec,
            depends_on,
            db,
            json,
        } => {
            let store = open_db(&default_orchestration_db_path(db))?;
            let task = store.add_orchestration_task(&run_id, &title, &spec, &depends_on)?;
            if json {
                println!("{}", serde_json::to_string(&task)?);
            } else {
                println!("Added task {} status={} title={}", task.id, task.status, task.title);
            }
        }
        OrchestrationCommand::Dispatch {
            task_id,
            worker_kind,
            host_id,
            model_id,
            effort,
            db,
            json,
        } => {
            let store = open_db(&default_orchestration_db_path(db))?;
            let disp = store.create_dispatch(
                &task_id,
                &worker_kind,
                &host_id,
                model_id.as_deref(),
                effort.as_deref(),
            )?;
            if json {
                println!("{}", serde_json::to_string(&disp)?);
            } else {
                println!("Dispatched {} task={} host={}", disp.id, disp.task_id, disp.host_id);
            }
        }
        OrchestrationCommand::Send {
            run_id,
            from_actor,
            to_actor,
            kind,
            subject,
            body,
            db,
            json,
        } => {
            let store = open_db(&default_orchestration_db_path(db))?;
            let msg = store.append_orchestration_message(
                &run_id,
                &from_actor,
                &to_actor,
                &kind,
                &subject,
                &body,
            )?;
            if json {
                println!("{}", serde_json::to_string(&msg)?);
            } else {
                println!("Sent message {} {} -> {} [{}]", msg.id, msg.from_actor, msg.to_actor, msg.subject);
            }
        }
        OrchestrationCommand::GateCreate {
            run_id,
            task_id,
            kind,
            reason,
            db,
            json,
        } => {
            let parsed_kind = GateKind::parse(&kind)
                .ok_or_else(|| anyhow::anyhow!("unknown gate kind `{kind}`"))?;
            let store = open_db(&default_orchestration_db_path(db))?;
            let gate = store.create_gate(&run_id, task_id.as_deref(), parsed_kind, &reason)?;
            if json {
                println!("{}", serde_json::to_string(&gate)?);
            } else {
                println!("Created gate {} kind={} status={}", gate.id, gate.kind, gate.status);
            }
        }
        OrchestrationCommand::GateResolve {
            gate_id,
            decision,
            resolver_kind,
            resolver_actor,
            note,
            evidence_path,
            run_verified,
            db,
            json,
        } => {
            let rk = GateResolver::parse(&resolver_kind)
                .ok_or_else(|| anyhow::anyhow!("unknown resolver_kind `{resolver_kind}`"))?;
            let store = open_db(&default_orchestration_db_path(db))?;
            let gate = store.resolve_gate(ResolveGateInput {
                gate_id: &gate_id,
                decision: &decision,
                resolver_kind: rk,
                resolver_actor: &resolver_actor,
                note: note.as_deref(),
                evidence_path: evidence_path.as_deref(),
                run_verified,
            })?;
            if json {
                println!("{}", serde_json::to_string(&gate)?);
            } else {
                println!("Resolved gate {} -> {} by {} ({})", gate.id, gate.status, resolver_kind, resolver_actor);
            }
        }
        OrchestrationCommand::WorkerDone {
            dispatch_id,
            status,
            summary,
            evidence_path,
            duration_ms,
            db,
            json,
        } => {
            let store = open_db(&default_orchestration_db_path(db))?;
            let next_status = store.complete_dispatch(
                &dispatch_id,
                &status,
                &summary,
                evidence_path.as_deref(),
                duration_ms,
            )?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string(&json!({
                        "dispatch_id": dispatch_id,
                        "status": status,
                        "task_status": next_status,
                    }))?
                );
            } else {
                println!("Dispatch {dispatch_id} finished ({status}), task -> {next_status}");
            }
        }
    }
    Ok(())
}
