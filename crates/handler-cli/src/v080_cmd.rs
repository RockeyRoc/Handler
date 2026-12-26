//! M8: CLI 1:1 parity subcommands backed by the exact same `V080ControlPlane`
//! and single `<HANDLER_HOME>/config.toml` + `handler.db` used by Desktop.

use anyhow::{anyhow, Result};
use clap::Subcommand;
use handler_server::V080ControlPlane;
use serde_json::{json, Value};

#[derive(Debug, Subcommand)]
pub enum ConfigSubcommand {
    Get,
    Set {
        key: String,
        value: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum ProxySubcommand {
    Status,
    CompatPath {
        #[arg(value_parser = ["on", "off"])]
        mode: String,
        #[arg(long)]
        task_id: Option<String>,
        #[arg(long, default_value = "cli toggle")]
        reason: String,
    },
    Replay {
        exchange_id: String,
        #[arg(long)]
        body: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum KbSubcommand {
    Stats,
    Search {
        query: String,
        #[arg(long)]
        tier: Option<String>,
        #[arg(long)]
        category: Option<String>,
    },
    Get {
        code: String,
        #[arg(long, default_value_t = false)]
        agent: bool,
    },
    Add {
        #[arg(long)]
        title: String,
        #[arg(long, default_value = "web-injection")]
        category: String,
        #[arg(long, default_value = "playbook")]
        tier: String,
        #[arg(long, default_value = "")]
        body: String,
    },
    Rm {
        code: String,
    },
    Export,
    Ext {
        #[command(subcommand)]
        command: KbExtSubcommand,
    },
}

#[derive(Debug, Subcommand)]
pub enum KbExtSubcommand {
    List,
    Add {
        name: String,
        location: String,
        #[arg(long, default_value = "local_dir")]
        kind: String,
        #[arg(long, default_value_t = 1.0)]
        weight: f64,
    },
    Rm {
        source_id: String,
    },
    Toggle {
        source_id: String,
        #[arg(value_parser = ["on", "off"])]
        mode: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum AgentSubcommand {
    List,
    Show { slug: String },
    Reset { slug: String },
    Clone {
        source_slug: String,
        new_slug: String,
        #[arg(long)]
        name: Option<String>,
    },
    Create {
        #[arg(long)]
        slug: String,
        #[arg(long)]
        name: String,
        #[arg(long, default_value = "Custom specialist agent")]
        summary: String,
        #[arg(long, default_value = "Follow evidence-first security verification.")]
        prompt: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum ProjectSubcommand {
    Dashboard { #[arg(long, default_value = "default")] project_id: String },
    Tasks { #[arg(long, default_value = "default")] project_id: String },
    Findings { #[arg(long, default_value = "default")] project_id: String },
    Assets { #[arg(long, default_value = "default")] project_id: String },
    Graph { #[arg(long, default_value = "default")] project_id: String },
}

#[derive(Debug, Subcommand)]
pub enum CompanySubcommand {
    Add {
        name: String,
        scope: String,
        #[arg(long, default_value = "default")]
        project_id: String,
    },
    List {
        #[arg(long, default_value = "default")]
        project_id: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum FindingSubcommand {
    Retest { finding_id: String },
    Deepen { finding_id: String },
}

#[derive(Debug, Subcommand)]
pub enum GuardSubcommand {
    Eval { command: String },
    Turbo { #[arg(value_parser = ["on", "off"])] mode: String },
}

#[derive(Debug, Subcommand)]
pub enum ConcurrencySubcommand {
    Get,
    Set { worker_count: usize },
}

pub async fn run_v080_rpc_and_print(method: &str, params: Value) -> Result<()> {
    let plane = V080ControlPlane::open_default();
    let res = plane
        .dispatch_v080(method, &params)
        .await
        .ok_or_else(|| anyhow!("unknown v080 rpc method: {method}"))?
        .map_err(|e| anyhow!(e))?;
    println!("{}", serde_json::to_string_pretty(&res)?);
    Ok(())
}

pub async fn handle_config(sub: ConfigSubcommand) -> Result<()> {
    match sub {
        ConfigSubcommand::Get => run_v080_rpc_and_print("config/get", json!({})).await,
        ConfigSubcommand::Set { key, value } => {
            let parsed: Value = match key.as_str() {
                "worker_count" => json!({ "worker_count": value.parse::<u64>()? }),
                "proxy_compat_path" | "proxy_enabled" | "turbo_mode" | "sensitive_redline_enabled" => {
                    json!({ key: matches!(value.to_ascii_lowercase().as_str(), "true" | "1" | "on") })
                }
                _ => json!({ key: value }),
            };
            run_v080_rpc_and_print("config/set", parsed).await
        }
    }
}

pub async fn handle_proxy(sub: ProxySubcommand) -> Result<()> {
    match sub {
        ProxySubcommand::Status => run_v080_rpc_and_print("proxy/status", json!({})).await,
        ProxySubcommand::CompatPath { mode, task_id, reason } => {
            run_v080_rpc_and_print("proxy/compat_path", json!({ "enabled": mode == "on", "task_id": task_id, "reason": reason })).await
        }
        ProxySubcommand::Replay { exchange_id, body } => {
            run_v080_rpc_and_print("proxy/replay", json!({ "exchange_id": exchange_id, "patch": { "body": body } })).await
        }
    }
}

pub async fn handle_kb(sub: KbSubcommand) -> Result<()> {
    match sub {
        KbSubcommand::Stats => run_v080_rpc_and_print("kb/stats", json!({})).await,
        KbSubcommand::Search { query, tier, category } => {
            run_v080_rpc_and_print("kb/search", json!({ "query": query, "tier": tier, "category": category })).await
        }
        KbSubcommand::Get { code, agent } => {
            run_v080_rpc_and_print("kb/get", json!({ "code": code, "record_agent_reuse": agent })).await
        }
        KbSubcommand::Add { title, category, tier, body } => {
            run_v080_rpc_and_print("kb/upsert", json!({ "title": title, "category": category, "tier": tier, "body": body, "product": "", "cwe_cve": "", "tags": [], "summary": title, "verified": tier == "ammo", "verified_note": "", "engagement": "", "asset_target": "" })).await
        }
        KbSubcommand::Rm { code } => run_v080_rpc_and_print("kb/delete", json!({ "code": code })).await,
        KbSubcommand::Export => run_v080_rpc_and_print("kb/export", json!({})).await,
        KbSubcommand::Ext { command } => match command {
            KbExtSubcommand::List => run_v080_rpc_and_print("kb/ext/list", json!({})).await,
            KbExtSubcommand::Add { name, location, kind, weight } => {
                run_v080_rpc_and_print("kb/ext/add", json!({ "name": name, "location": location, "kind": kind, "bm25_weight": weight })).await
            }
            KbExtSubcommand::Rm { source_id } => run_v080_rpc_and_print("kb/ext/remove", json!({ "source_id": source_id })).await,
            KbExtSubcommand::Toggle { source_id, mode } => {
                run_v080_rpc_and_print("kb/ext/toggle", json!({ "source_id": source_id, "enabled": mode == "on" })).await
            }
        },
    }
}

pub async fn handle_agent(sub: AgentSubcommand) -> Result<()> {
    match sub {
        AgentSubcommand::List => run_v080_rpc_and_print("agent/list", json!({})).await,
        AgentSubcommand::Show { slug } => run_v080_rpc_and_print("agent/show", json!({ "slug": slug })).await,
        AgentSubcommand::Reset { slug } => run_v080_rpc_and_print("agent/reset", json!({ "slug": slug })).await,
        AgentSubcommand::Clone { source_slug, new_slug, name } => {
            run_v080_rpc_and_print("agent/clone", json!({ "source_slug": source_slug, "new_slug": new_slug, "new_name": name.unwrap_or_else(|| new_slug.clone()) })).await
        }
        AgentSubcommand::Create { slug, name, summary, prompt } => {
            run_v080_rpc_and_print("agent/create", json!({ "slug": slug, "name": name, "summary": summary, "system_prompt": prompt, "mcp_servers": [], "preloaded_skills": [], "allowed_tools": [] })).await
        }
    }
}

pub async fn handle_project(sub: ProjectSubcommand) -> Result<()> {
    match sub {
        ProjectSubcommand::Dashboard { project_id } => run_v080_rpc_and_print("pentest/dashboard", json!({ "project_id": project_id })).await,
        ProjectSubcommand::Tasks { project_id } => run_v080_rpc_and_print("pentest/task/list", json!({ "project_id": project_id })).await,
        ProjectSubcommand::Findings { project_id } => run_v080_rpc_and_print("pentest/finding/list", json!({ "project_id": project_id })).await,
        ProjectSubcommand::Assets { project_id } => run_v080_rpc_and_print("pentest/asset/list", json!({ "project_id": project_id })).await,
        ProjectSubcommand::Graph { project_id } => run_v080_rpc_and_print("pentest/graph", json!({ "project_id": project_id })).await,
    }
}

pub async fn handle_company(sub: CompanySubcommand) -> Result<()> {
    match sub {
        CompanySubcommand::Add { name, scope, project_id } => {
            run_v080_rpc_and_print("pentest/company/add", json!({ "project_id": project_id, "name": name, "raw_scope": scope })).await
        }
        CompanySubcommand::List { project_id } => {
            run_v080_rpc_and_print("pentest/company/list", json!({ "project_id": project_id })).await
        }
    }
}

pub async fn handle_finding(sub: FindingSubcommand) -> Result<()> {
    match sub {
        FindingSubcommand::Retest { finding_id } => run_v080_rpc_and_print("pentest/finding/retest", json!({ "finding_id": finding_id })).await,
        FindingSubcommand::Deepen { finding_id } => run_v080_rpc_and_print("pentest/finding/deepen", json!({ "finding_id": finding_id })).await,
    }
}

pub async fn handle_guard(sub: GuardSubcommand) -> Result<()> {
    match sub {
        GuardSubcommand::Eval { command } => run_v080_rpc_and_print("guard/evaluate", json!({ "command": command })).await,
        GuardSubcommand::Turbo { mode } => run_v080_rpc_and_print("guard/turbo", json!({ "enabled": mode == "on" })).await,
    }
}

pub async fn handle_concurrency(sub: ConcurrencySubcommand) -> Result<()> {
    match sub {
        ConcurrencySubcommand::Get => run_v080_rpc_and_print("concurrency/get", json!({})).await,
        ConcurrencySubcommand::Set { worker_count } => run_v080_rpc_and_print("concurrency/set", json!({ "worker_count": worker_count })).await,
    }
}
