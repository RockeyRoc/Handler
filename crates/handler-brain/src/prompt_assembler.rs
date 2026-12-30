//! Single-stack prompt bridge backed by `handler-prompt` (v0.9.1).
//! Legacy dual-profile (`Minimal`/`Guided`) templates and switches have been removed.

use std::fs;
use std::path::Path;

use handler_prompt::{
    build_effective_system_prompt, format_policy_redline_block as core_format_policy_redline,
    subagent_role_prompt, DynamicLayerInput, EffectivePromptRequest, UserContext,
};
use serde::{Deserialize, Serialize};

use crate::error::BrainResult;

/// Maximum token budget for the `policy.json` redline block injected into the system prompt.
pub const POLICY_REDLINE_MAX_TOKENS: usize = handler_prompt::POLICY_REDLINE_MAX_TOKENS;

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

    pub fn canonical_slug(&self) -> &'static str {
        match self {
            Self::Quick => "mainagent",
            Self::SoloOperator => "pentest",
            Self::Coordinator => "coordinator",
            Self::Worker => "worker",
            Self::ClusterOrchestrator => "mainagent",
            Self::Observer => "reviewer",
        }
    }
}

/// Loads the single canonical prompt template for `role` from `handler-prompt` (or override in `prompts_dir`).
pub fn load_role_prompt_template(prompts_dir: &Path, role: PromptRole) -> BrainResult<String> {
    if let Some(embedded) = subagent_role_prompt(role.canonical_slug()) {
        return Ok(embedded.to_string());
    }
    let fallback = prompts_dir.join(role.template_filename());
    Ok(fs::read_to_string(&fallback)?)
}

/// Formats and strictly caps the injected `policy.json` redline block to `<= 150` tokens.
pub fn format_policy_redline_block(raw_redlines: &str) -> String {
    core_format_policy_redline(raw_redlines)
}

#[derive(Debug, Clone, Default)]
pub struct DynamicPromptContext {
    pub host_label: String,
    pub work_dir: String,
    pub available_tools: Vec<String>,
    pub project_instructions: String,
    pub memory_digest: String,
    pub docker_workbench_summary: String,
    pub policy_redlines: Option<String>,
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
    /// Layer 1: Byte-stable static system prefix (before `SYSTEM_PROMPT_DYNAMIC_BOUNDARY`).
    pub static_prefix: String,
    /// Layer 2: Session/Project dynamic system block (after boundary).
    pub dynamic_context: String,
    /// Layer 3: Per-turn `<system-reminder>` block with strict boundary markers.
    pub turn_reminder: String,
}

impl AssembledThreeLayerPrompt {
    pub fn full_system_prompt(&self) -> String {
        let mut out = self.static_prefix.clone();
        if !self.dynamic_context.trim().is_empty() {
            out.push_str("\n\n");
            out.push_str(handler_prompt::SYSTEM_PROMPT_DYNAMIC_BOUNDARY);
            out.push_str("\n\n");
            out.push_str(&self.dynamic_context);
        }
        out
    }
}

/// Assembles the unified Claude 6-layer prompt via `handler-prompt`.
pub fn assemble_three_layer_prompt(
    role: PromptRole,
    role_template_body: &str,
    dynamic: &DynamicPromptContext,
    reminder: &TurnReminderContext,
) -> AssembledThreeLayerPrompt {
    let mut req = EffectivePromptRequest {
        enabled_tools: dynamic.available_tools.clone(),
        dynamic: DynamicLayerInput {
            host_label: dynamic.host_label.clone(),
            work_dir: dynamic.work_dir.clone(),
            isolation_level: "ReportedByRuntime".to_string(),
            policy_redlines: dynamic.policy_redlines.clone(),
            memory_index: if dynamic.memory_digest.trim().is_empty() {
                None
            } else {
                Some(dynamic.memory_digest.clone())
            },
            language_preference: None,
            mcp_instructions: None,
            docker_workbench_summary: if dynamic.docker_workbench_summary.trim().is_empty() {
                None
            } else {
                Some(dynamic.docker_workbench_summary.clone())
            },
        },
        user_context: UserContext {
            agents_md_instructions: if dynamic.project_instructions.trim().is_empty() {
                Vec::new()
            } else {
                vec![dynamic.project_instructions.clone()]
            },
            current_date: String::new(),
        },
        ..Default::default()
    };

    let body = role_template_body.trim();
    if !body.is_empty() {
        match role {
            PromptRole::Coordinator | PromptRole::ClusterOrchestrator => {
                req.coordinator_prompt = Some(body.to_string());
            }
            _ => {
                req.agent_definition_prompt = Some(body.to_string());
            }
        }
    }

    let assembled = build_effective_system_prompt(&req);

    let mut rem_parts = Vec::new();
    if !reminder.active_skills.is_empty() {
        rem_parts.push(format!(
            "Explicitly Loaded Skills: {}",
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
    if let Some(hint) = reminder
        .context_pressure_hint
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        rem_parts.push(format!("Context Budget Hint: {}", hint.trim()));
    }
    if let Some(cve_hint) = reminder
        .cve_banner_hint
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        rem_parts.push(format!("CVE Intelligence CTA: {}", cve_hint.trim()));
    }

    let turn_reminder = if rem_parts.is_empty() {
        String::new()
    } else {
        format!(
            "<system-reminder>\n{}\n</system-reminder>",
            rem_parts.join("\n\n")
        )
    };

    AssembledThreeLayerPrompt {
        static_prefix: assembled.static_prefix,
        dynamic_context: assembled.dynamic_tail,
        turn_reminder,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn repo_prompts_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../prompts")
            .canonicalize()
            .expect("prompts dir should exist")
    }

    #[test]
    fn single_prompt_runtime_static_stability_and_redline_cap() {
        let prompts_dir = repo_prompts_dir();
        let tpl = load_role_prompt_template(&prompts_dir, PromptRole::Coordinator)
            .expect("load coordinator prompt");
        assert!(tpl.len() >= handler_prompt::SUBAGENT_PROMPT_MIN_BYTES);
        assert!(tpl.len() <= handler_prompt::SUBAGENT_PROMPT_MAX_BYTES);

        let long_redlines = "禁止脱库、禁止 webshell、禁止内网横向扫描、越权读取不得超过5组、AK/SK严禁业务验证。".repeat(12);
        let redline_block = format_policy_redline_block(&long_redlines);
        assert!(
            handler_prompt::estimate_tokens(&redline_block) <= POLICY_REDLINE_MAX_TOKENS
        );

        let p1 = assemble_three_layer_prompt(
            PromptRole::Coordinator,
            &tpl,
            &DynamicPromptContext {
                policy_redlines: Some(long_redlines.clone()),
                ..Default::default()
            },
            &TurnReminderContext::default(),
        );
        let p2 = assemble_three_layer_prompt(
            PromptRole::Coordinator,
            &tpl,
            &DynamicPromptContext {
                policy_redlines: Some(long_redlines),
                memory_digest: "- [Note](a.md) — updated".into(),
                ..Default::default()
            },
            &TurnReminderContext {
                context_pressure_hint: Some("70%".into()),
                ..Default::default()
            },
        );
        assert_eq!(p1.static_prefix, p2.static_prefix);
        assert!(p1.dynamic_context.contains("Policy Redlines"));
    }
}
