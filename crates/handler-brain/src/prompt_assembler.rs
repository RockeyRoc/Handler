use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptRole {
    Quick,
    SoloOperator,
    Coordinator,
    Worker,
    ClusterOrchestrator,
    Observer,
}

impl PromptRole {
    pub fn template_filename(&self) -> &'static str {
        match self {
            Self::Quick => "master_system.md",
            Self::SoloOperator => "solo_operator.md",
            Self::Coordinator => "coordinator.md",
            Self::Worker => "worker.md",
            Self::ClusterOrchestrator => "cluster_orchestrator.md",
            Self::Observer => "observer.md",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct DynamicPromptContext {
    pub host_label: String,
    pub work_dir: String,
    pub available_tools: Vec<String>,
    pub project_instructions: String,
    pub memory_digest: String,
    pub docker_workbench_summary: String,
}

#[derive(Debug, Clone, Default)]
pub struct TurnReminderContext {
    pub active_skills: Vec<String>,
    pub subagent_notifications: Vec<String>,
    pub pending_gates: Vec<String>,
    pub context_pressure_hint: Option<String>,
    pub cve_banner_hint: Option<String>,
}

/// Detects versioned service banners in shell/probe output (e.g. `Apache/2.4.49`, `OpenSSH 8.9`, `nginx/1.18.0`)
/// to inject a dynamic CTA hint recommending `cve:cve_search` / `cve:cve_enrich`.
pub fn detect_versioned_service_banner(output: &str) -> Option<String> {
    let re = regex::Regex::new(
        r"(?i)\b(Apache|nginx|OpenSSH|OpenSSL|PHP|MySQL|PostgreSQL|Redis|Spring|Tomcat|Jetty|IIS|ProFTPD|vsftpd|Samba|Jenkins|GitLab|Grafana|Kubernetes|Docker|WordPress|Drupal|Struts|Log4j|Fastjson|Shiro)[/\s_-]+v?(\d+\.\d+(?:\.\d+)?)\b"
    ).ok()?;
    let mut hits: Vec<String> = Vec::new();
    for cap in re.captures_iter(output) {
        let product = cap.get(1).map(|m| m.as_str()).unwrap_or("");
        let version = cap.get(2).map(|m| m.as_str()).unwrap_or("");
        let label = format!("{product} {version}");
        if !hits.iter().any(|h| h.eq_ignore_ascii_case(&label)) {
            hits.push(label);
        }
        if hits.len() >= 4 {
            break;
        }
    }
    if hits.is_empty() {
        None
    } else {
        Some(format!(
            "检测到带版本号的服务指纹 ({})：建议调用内置 `cve:cve_search` / `cve:cve_enrich` 核查已知高危 CVE、EPSS 与 CISA KEV 优先打点线索。",
            hits.join(", ")
        ))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssembledThreeLayerPrompt {
    /// Layer 1: Byte-stable static system prefix (maximized KV Cache hit rate).
    pub static_prefix: String,
    /// Layer 2: Session/Project dynamic system block.
    pub dynamic_context: String,
    /// Layer 3: Per-turn `<system-reminder>` block with strict boundary markers.
    pub turn_reminder: String,
}

impl AssembledThreeLayerPrompt {
    pub fn full_system_prompt(&self) -> String {
        let mut out = self.static_prefix.clone();
        if !self.dynamic_context.trim().is_empty() {
            out.push_str("\n\n");
            out.push_str(&self.dynamic_context);
        }
        out
    }
}

const STATIC_CORE_PREFIX: &str = "\
# Handler Core Execution Contract (v0.6.7 Cached Static Prefix)
- **Zero-Hallucination & Confirmed Evidence Iron Law**: Never claim a vulnerability, file edit, or command result without real observed tool output and a disk `evidence_path` under `artifacts/`. Bare HTTP 200 or empty responses are not proof.
- **MCP-First & Dedicated Tool Leverage**: ALWAYS prefer specialized MCP tools (`kali_*`, `cyberchef_*`, `cve_*`, `osint_*`, `semgrep_scan`, `aig_audit`, `memory_search`, `kb_search`, `report_asset`, plus `mcp_discover_tools` -> `mcp_call_server` for enabled servers like `burp-mcp`/`caido-mcp`/`yakit-mcp`/`pd-recon-mcp`/`playwright-mcp`/`trivy-mcp`/`ghidra-mcp`) and dedicated file tools (`Read`, `Write`, `Edit`, `Glob`, `Grep`) over raw shell loops (`cat`, `sed`, `grep`, `find`, serial `curl`).
- **Parallel Batching & Script Compression**: Emit independent read-only probes/MCP calls in ONE turn; compress >3 repetitive HTTP/payload tests into ONE `scratch/` Python script; run >20s scans via `start_background_task`.
- **Tool Description & Concise Output**: Every tool `description` concisely states intent in the user's language; responses stay sharp, structured, and free of filler.
- **Anti-Premature-Stop & Fast Pivot**: Drive authorized tasks autonomously to JEV-verified completion or surface exhaustion; after 2–3 identical dead ends, immediately pivot vector, query `kb_search`/`memory_search`, or escalate via Decision Gate.";

/// Assembles the 3-layer KV-Cache-friendly prompt (`design-v0-6.md` §3.1).
pub fn assemble_three_layer_prompt(
    role: PromptRole,
    role_template_body: &str,
    dynamic: &DynamicPromptContext,
    reminder: &TurnReminderContext,
) -> AssembledThreeLayerPrompt {
    // Layer 1: Strictly deterministic, zero timestamps or mutable fields -> byte-identical across turns.
    let role_header = match role {
        PromptRole::Quick => "## Role: Quick Responder (Tools Disabled)",
        PromptRole::SoloOperator => "## Role: Solo Autonomous Operator",
        PromptRole::Coordinator => "## Role: MasterWorker Coordinator (Read-Only Probe & Orchestration)",
        PromptRole::Worker => "## Role: Scoped Execution Worker",
        PromptRole::ClusterOrchestrator => "## Role: Cluster DAG Orchestrator",
        PromptRole::Observer => "## Role: Read-Only Verification Observer",
    };
    let static_prefix = format!(
        "{STATIC_CORE_PREFIX}\n\n{role_header}\n\n{}",
        role_template_body.trim()
    );

    // Layer 2: Session/project environment + AGENTS.md + Shared Memory Digest
    let mut dyn_parts = Vec::new();
    if !dynamic.host_label.trim().is_empty() || !dynamic.work_dir.trim().is_empty() {
        dyn_parts.push(format!(
            "### Active Execution Host\n- Host: `{}`\n- Working Directory: `{}`",
            dynamic.host_label.trim(),
            dynamic.work_dir.trim()
        ));
    }
    if !dynamic.available_tools.is_empty() {
        dyn_parts.push(format!(
            "### Probed Host Security Tools\n{}",
            dynamic.available_tools.join(", ")
        ));
    }
    if !dynamic.project_instructions.trim().is_empty() {
        dyn_parts.push(format!(
            "### Project Instructions (AGENTS.md)\n{}",
            dynamic.project_instructions.trim()
        ));
    }
    if !dynamic.memory_digest.trim().is_empty() {
        dyn_parts.push(dynamic.memory_digest.trim().to_string());
    }
    if !dynamic.docker_workbench_summary.trim().is_empty() {
        dyn_parts.push(format!(
            "### Docker Container Workbench\n{}",
            dynamic.docker_workbench_summary.trim()
        ));
    }
    let dynamic_context = dyn_parts.join("\n\n");

    // Layer 3: Per-turn <system-reminder> with [SYSTEM NOTIFICATION - NOT USER INPUT] isolation
    let mut rem_parts = Vec::new();
    if !reminder.active_skills.is_empty() {
        rem_parts.push(format!(
            "Active Skills Referenced: {}",
            reminder.active_skills.join(", ")
        ));
    }
    for notif in &reminder.subagent_notifications {
        rem_parts.push(format!(
            "[SYSTEM NOTIFICATION - NOT USER INPUT]\n<task-notification>\n{}\n</task-notification>",
            notif.trim()
        ));
    }
    for gate in &reminder.pending_gates {
        rem_parts.push(format!(
            "[SYSTEM NOTIFICATION - NOT USER INPUT]\n<decision-gate>\n{}\n</decision-gate>",
            gate.trim()
        ));
    }
    if let Some(hint) = reminder.context_pressure_hint.as_deref().filter(|s| !s.trim().is_empty()) {
        rem_parts.push(format!("Context Budget Hint: {}", hint.trim()));
    }
    if let Some(cve_hint) = reminder.cve_banner_hint.as_deref().filter(|s| !s.trim().is_empty()) {
        rem_parts.push(format!("CVE Intelligence CTA: {}", cve_hint.trim()));
    }

    let turn_reminder = if rem_parts.is_empty() {
        String::new()
    } else {
        format!("<system-reminder>\n{}\n</system-reminder>", rem_parts.join("\n\n"))
    };

    AssembledThreeLayerPrompt {
        static_prefix,
        dynamic_context,
        turn_reminder,
    }
}
