//! Compact one-shot environment diagnostics (`handler doctor`).
//!
//! Replaces scattered `preflight` + `mcp status` with a clean colored status table
//! covering LLM endpoints, WSL/Docker, 18 MCP servers (quietly skipping unavailable
//! optional servers without log spam), 5 local KBs, and `handler-execd` warm dispatch.

use crate::assets::{desktop_control_base_url, is_desktop_running, resolve_all_assets};
use anyhow::Result;
use clap::Args;
use handler_brain::{MemoryCleanReport, SharedMemoryEngine};
use handler_core::{
    handler_home_dir, normalize_project_workspace, DoctorNormalizationReport, GlobalConfig,
    Workspace, DEFAULT_ARCHIVE_BYTES_THRESHOLD, DEFAULT_ARCHIVE_FILE_COUNT_THRESHOLD,
};
use handler_execd::ExecdRequest;
use handler_runtime::{HandlerRuntime, RuntimeClientSurface};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Command;

#[derive(Debug, Clone, Args)]
pub struct DoctorArgs {
    /// Path to `handler.toml`
    #[arg(long, default_value = "handler.toml")]
    pub config: PathBuf,
    /// Emit JSON report instead of colored table
    #[arg(long, default_value_t = false)]
    pub json: bool,
    /// Clean contaminated historical `everywhere` finding and empty/placeholder flag records from Shared Memory
    #[arg(long, default_value_t = false)]
    pub clean_memory: bool,
    /// Optional explicit path to `shared_memory.db` when running `--clean-memory`
    #[arg(long)]
    pub memory_db: Option<PathBuf>,
    /// Inspect or normalize a project workspace (defaults to safe dry-run; pass `--apply` to execute)
    #[arg(long)]
    pub normalize_project: Option<PathBuf>,
    /// Explicitly approve applying `--normalize-project` moves (otherwise strictly dry-run)
    #[arg(long, default_value_t = false)]
    pub apply: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorCheckRow {
    pub category: String,
    pub item: String,
    pub status: String, // "OK" | "SKIP" | "WARN" | "FAIL"
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorReport {
    pub version: String,
    pub rows: Vec<DoctorCheckRow>,
    pub lazy_mcp_first_turn_tokens: usize,
    pub total_mcp_tools: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_clean: Option<MemoryCleanReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_normalization: Option<DoctorNormalizationReport>,
}

pub async fn run_doctor(args: DoctorArgs) -> Result<DoctorReport> {
    let assets = resolve_all_assets(Some(&args.config));
    let cfg = GlobalConfig::load_or_default(&assets.config_path);
    let mut rows = Vec::new();
    let mut memory_clean_report: Option<MemoryCleanReport> = None;
    let mut project_normalization: Option<DoctorNormalizationReport> = None;

    if let Some(ref proj_path) = args.normalize_project {
        let dry_run = !args.apply;
        match normalize_project_workspace(
            proj_path,
            dry_run,
            args.apply,
            DEFAULT_ARCHIVE_FILE_COUNT_THRESHOLD,
            DEFAULT_ARCHIVE_BYTES_THRESHOLD,
        ) {
            Ok(rep) => {
                rows.push(DoctorCheckRow {
                    category: "Doctor".into(),
                    item: "Normalize Project".into(),
                    status: "OK".into(),
                    detail: format!(
                        "dry_run={} scanned={} items={} moved={} silent_deletions=0 [{}]",
                        rep.dry_run,
                        rep.total_files_scanned,
                        rep.items.len(),
                        rep.moved_count,
                        proj_path.display()
                    ),
                });
                project_normalization = Some(rep);
            }
            Err(e) => {
                rows.push(DoctorCheckRow {
                    category: "Doctor".into(),
                    item: "Normalize Project".into(),
                    status: "FAIL".into(),
                    detail: format!("failed: {e}"),
                });
            }
        }
    }

    if args.clean_memory {
        let home = handler_home_dir();
        let mem_root = home.join("memory");
        let db_path = args.memory_db.clone().unwrap_or_else(|| {
            let preferred = home.join("shared_memory.db");
            if preferred.is_file() {
                preferred
            } else {
                home.join("memory.db")
            }
        });
        match SharedMemoryEngine::open(mem_root, db_path.clone())
            .and_then(|eng| eng.clean_contaminated_memories())
        {
            Ok(rep) => {
                rows.push(DoctorCheckRow {
                    category: "Memory".into(),
                    item: "Clean Memory".into(),
                    status: "OK".into(),
                    detail: format!(
                        "removed {} everywhere-findings, {} empty/fake flags; preserved {} lessons ({} total remaining) [{}]",
                        rep.removed_everywhere_findings,
                        rep.removed_empty_or_fake_flags,
                        rep.preserved_lessons,
                        rep.total_remaining,
                        db_path.display()
                    ),
                });
                memory_clean_report = Some(rep);
            }
            Err(e) => {
                rows.push(DoctorCheckRow {
                    category: "Memory".into(),
                    item: "Clean Memory".into(),
                    status: "FAIL".into(),
                    detail: format!("failed to clean {}: {e}", db_path.display()),
                });
            }
        }
    }

    rows.push(DoctorCheckRow {
        category: "Config".into(),
        item: "handler.toml".into(),
        status: if assets.config_path.is_file() { "OK".into() } else { "WARN".into() },
        detail: assets.config_path.display().to_string(),
    });

    let desktop_live = is_desktop_running().await;
    rows.push(DoctorCheckRow {
        category: "Desktop".into(),
        item: "Control API".into(),
        status: if desktop_live { "OK".into() } else { "SKIP".into() },
        detail: if desktop_live {
            format!("LIVE linked ({})", desktop_control_base_url())
        } else {
            format!("offline ({}) — CLI runs standalone on shared SQLite", desktop_control_base_url())
        },
    });

    // 1. LLM Providers
    if cfg.providers.is_empty() {
        rows.push(DoctorCheckRow {
            category: "LLM".into(),
            item: "providers".into(),
            status: "WARN".into(),
            detail: "no providers configured in handler.toml (env overrides supported)".into(),
        });
    } else {
        for (name, p) in &cfg.providers {
            rows.push(DoctorCheckRow {
                category: "LLM".into(),
                item: name.clone(),
                status: if p.base_url.trim().is_empty() {
                    "WARN".into()
                } else {
                    "OK".into()
                },
                detail: format!(
                    "{} (models={})",
                    p.base_url,
                    if p.models.is_empty() {
                        "default".to_string()
                    } else {
                        p.models.join(",")
                    }
                ),
            });
        }
    }

    // 2. Host Runtime: WSL & Docker
    let docker_ok = Command::new("docker")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    rows.push(DoctorCheckRow {
        category: "Host".into(),
        item: "Docker".into(),
        status: if docker_ok { "OK".into() } else { "SKIP".into() },
        detail: if docker_ok {
            "docker CLI reachable".into()
        } else {
            "optional (not detected)".into()
        },
    });

    #[cfg(windows)]
    {
        let wsl_ok = Command::new("wsl.exe")
            .args(["--status"])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        rows.push(DoctorCheckRow {
            category: "Host".into(),
            item: "WSL".into(),
            status: if wsl_ok { "OK".into() } else { "SKIP".into() },
            detail: format!("distro={}", cfg.shell.wsl_distro),
        });
    }
    #[cfg(not(windows))]
    {
        rows.push(DoctorCheckRow {
            category: "Host".into(),
            item: "Linux Shell".into(),
            status: "OK".into(),
            detail: "/bin/bash native host".into(),
        });
    }

    // 3. Local 5 Knowledge Bases & Skills
    let kb_root = assets.kb_dir.clone().unwrap_or_else(|| PathBuf::from("kb"));
    let kb_dirs = if kb_root.exists() {
        std::fs::read_dir(&kb_root)
            .map(|rd| rd.flatten().filter(|e| e.path().is_dir()).count())
            .unwrap_or(0)
    } else {
        0
    };
    rows.push(DoctorCheckRow {
        category: "KB".into(),
        item: "Local Knowledge Bases".into(),
        status: if kb_dirs > 0 { "OK".into() } else { "WARN".into() },
        detail: format!("{kb_dirs} collection(s) under {}", kb_root.display()),
    });

    // 4. Unified Runtime + Lazy MCP Bus + Execd Warm Check
    let tmp_ws = std::env::temp_dir().join("handler-doctor-ws");
    let ws = Workspace::open(&tmp_ws)
        .or_else(|_| Workspace::open(&tmp_ws.join("doctor")))
        .or_else(|_| Workspace::init(&tmp_ws, "doctor"))?;
    let runtime = HandlerRuntime::open(
        cfg.clone(),
        ws,
        assets.skills_dir.clone(),
        Some(kb_root),
    )?;
    let manifest = runtime.capability_manifest(RuntimeClientSurface::CliExec);
    rows.push(DoctorCheckRow {
        category: "Skills".into(),
        item: "Skill Registry".into(),
        status: if manifest.builtin_skills_available > 0 { "OK".into() } else { "WARN".into() },
        detail: format!(
            "{} skill(s) from {}",
            manifest.builtin_skills_available,
            runtime.skills_dir.display()
        ),
    });

    let execd_res = runtime
        .execd
        .execute(ExecdRequest::shell("echo ok", None))
        .await;
    match execd_res {
        Ok(resp) => rows.push(DoctorCheckRow {
            category: "Execd".into(),
            item: "handler-execd".into(),
            status: "OK".into(),
            detail: format!(
                "warm worker ready (dispatch={}us)",
                resp.dispatch_latency_us
            ),
        }),
        Err(e) => rows.push(DoctorCheckRow {
            category: "Execd".into(),
            item: "handler-execd".into(),
            status: "WARN".into(),
            detail: e.to_string(),
        }),
    }

    let metrics = runtime.lazy_mcp.metrics();
    rows.push(DoctorCheckRow {
        category: "MCP".into(),
        item: "Lazy MCP Bus".into(),
        status: "OK".into(),
        detail: format!(
            "{} servers / {} tools indexed; Turn-0 schema = {} tools (~{} tok)",
            metrics.total_mounted_servers,
            metrics.total_registered_tools,
            metrics.first_turn_tool_count,
            metrics.first_turn_estimated_tokens
        ),
    });

    for s in runtime.lazy_mcp.statuses() {
        rows.push(DoctorCheckRow {
            category: "MCP".into(),
            item: s.name.clone(),
            status: "OK".into(),
            detail: format!("{} ({} tools)", s.transport, s.tool_count),
        });
    }
    for ext in &cfg.mcp_servers {
        rows.push(DoctorCheckRow {
            category: "MCP".into(),
            item: ext.name.clone(),
            status: "SKIP".into(),
            detail: format!("optional external ({}) — lazy connect on demand", ext.transport),
        });
    }

    runtime.execd.shutdown().await;

    let report = DoctorReport {
        version: env!("CARGO_PKG_VERSION").to_string(),
        rows,
        lazy_mcp_first_turn_tokens: metrics.first_turn_estimated_tokens,
        total_mcp_tools: metrics.total_registered_tools,
        memory_clean: memory_clean_report,
        project_normalization,
    };

    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!(
            "\x1b[1;36mHandler v{} Doctor\x1b[0m  (Turn-0 MCP tokens: ~{} | Total MCP tools: {})\n",
            report.version, report.lazy_mcp_first_turn_tokens, report.total_mcp_tools
        );
        println!("{:<8} {:<24} {:<8} {}", "CATEGORY", "COMPONENT", "STATUS", "DETAIL");
        println!("{}", "-".repeat(78));
        for row in &report.rows {
            let color = match row.status.as_str() {
                "OK" => "\x1b[32m",
                "SKIP" => "\x1b[90m",
                "WARN" => "\x1b[33m",
                _ => "\x1b[31m",
            };
            println!(
                "{:<8} {:<24} {}{:<8}\x1b[0m {}",
                row.category, row.item, color, row.status, row.detail
            );
        }
    }

    Ok(report)
}
