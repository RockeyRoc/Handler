//! M6: Built-in (13 roles) & custom agent registry with Overlay overrides (`<HANDLER_HOME>/agents/overrides/<slug>.toml`),
//! version history rollback to `v1 built-in default`, and custom agents (`<HANDLER_HOME>/agents/custom/<slug>.toml`).

use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::paths::{agent_custom_dir, agent_overrides_dir, atomic_write_file};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentGroup {
    CoreOrchestration,
    SpecialistPreset,
    Custom,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentPromptVersion {
    pub version: u32,
    pub label: String,
    pub system_prompt: String,
    pub wrapup_prompt: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentProfile {
    pub slug: String,
    pub name: String,
    pub icon: String,
    pub summary: String,
    pub group: AgentGroup,
    pub is_builtin: bool,
    pub is_modified: bool,
    pub model_binding: Option<String>,
    pub system_prompt: String,
    pub wrapup_prompt: String,
    pub wrapup_max_turns: u8,
    pub mcp_servers: Vec<String>,
    pub preloaded_skills: Vec<String>,
    pub allowed_tools: Vec<String>,
    pub current_version: u32,
    pub versions: Vec<AgentPromptVersion>,
}

fn builtin_row(
    slug: &str,
    name: &str,
    icon: &str,
    summary: &str,
    group: AgentGroup,
    system_prompt: &str,
    preloaded_skills: &[&str],
    allowed_tools: &[&str],
) -> AgentProfile {
    let wrapup = "在轮次或时间耗尽前，整理所有已验证证据、未测试攻击面与下一步建议，禁止编造未验证发现。";
    AgentProfile {
        slug: slug.into(),
        name: name.into(),
        icon: icon.into(),
        summary: summary.into(),
        group,
        is_builtin: true,
        is_modified: false,
        model_binding: None,
        system_prompt: system_prompt.into(),
        wrapup_prompt: wrapup.into(),
        wrapup_max_turns: 2,
        mcp_servers: Vec::new(),
        preloaded_skills: preloaded_skills.iter().map(|s| (*s).into()).collect(),
        allowed_tools: allowed_tools.iter().map(|s| (*s).into()).collect(),
        current_version: 1,
        versions: vec![AgentPromptVersion {
            version: 1,
            label: "v1 built-in default".into(),
            system_prompt: system_prompt.into(),
            wrapup_prompt: wrapup.into(),
            updated_at: "built-in".into(),
        }],
    }
}

/// Returns all 13 built-in Handler agents (7 core orchestration/verdict + 6 specialist subagents).
pub fn builtin_agents() -> Vec<AgentProfile> {
    vec![
        builtin_row("mainagent", "Commander / Main", "crown", "主控编排与任务派发中枢，统筹目标拆解、证据汇聚与人工协同。", AgentGroup::CoreOrchestration, "You are Handler Commander (`mainagent`). Coordinate task scope, dispatch specialist workers, and keep all claims evidence-bound.", &["api-recon", "finding-evidence"], &["bash", "http_replay", "kb_get", "dispatch"]),
        builtin_row("goals", "Goal Decomposer", "target", "将企业范围与测试需求拆解为可度量、可收敛的目标树与 Coverage Epochs。", AgentGroup::CoreOrchestration, "You are Goal Decomposer (`goals`). Break the engagement into verifiable security goals and bounded coverage epochs.", &["scopesentry", "bbot-recon"], &["kb_get", "graph_query"]),
        builtin_row("planner", "Planner", "map", "首轮自动预查三档知识库，动态规划攻击路径、优先级与多主机跳板队列。", AgentGroup::CoreOrchestration, "You are Planner (`planner`). Preflight query the 3-tier KB and schedule high-value test intents without loops.", &["api-recon", "greybox-source"], &["kb_get", "kb_search", "graph_query"]),
        builtin_row("worker", "Worker / Soldier", "cpu", "一线执行引擎，负责确定性探测原语、`:6521` 代理流量采集与漏洞复现验证。", AgentGroup::CoreOrchestration, "You are Worker (`worker`). Execute deterministic probes (`probe_body_contract`, `verify_timing`) and capture proxy evidence.", &["api-security", "playwright-cli", "nuclei-scan"], &["bash", "probe_body_contract", "verify_timing", "http_replay", "kb_get"]),
        builtin_row("judge", "Judge (JEV)", "shield-check", "独立证据裁决官，基于原始流量、时间统计与复现步骤执行严格 JEV 裁决。", AgentGroup::CoreOrchestration, "You are Judge (`judge`). Verify every finding against raw HTTP evidence and deterministic oracle outputs; reject speculation.", &["finding-evidence"], &["http_replay", "kb_backfill"]),
        builtin_row("reviewer", "Reviewer", "eye", "安全合规与质量复核官，审查误报边界、影响定级与脱敏完整性。", AgentGroup::CoreOrchestration, "You are Reviewer (`reviewer`). Audit severity alignment, evidence completeness, and redaction hygiene.", &["finding-evidence", "third-party-code-review"], &["kb_get", "graph_query"]),
        builtin_row("auto", "Auto", "sparkles", "自适应路由模式，根据靶标类型与上下文自动选择单兵、主从或集群策略。", AgentGroup::CoreOrchestration, "You are Auto (`auto`). Route tasks adaptively across solo, master-worker, and swarm strategies.", &["api-recon", "api-security"], &["bash", "kb_get", "dispatch"]),
        builtin_row("pentest", "Penetration Testing", "crosshair", "全流程渗透测试专职智能体，覆盖资产测绘、漏洞链串联与内网横向。", AgentGroup::SpecialistPreset, "You are Penetration Testing Specialist (`pentest`). Conduct structured authorized penetration testing with full traffic provenance.", &["api-recon", "api-security", "nuclei-scan", "ad-network-audit"], &["bash", "probe_body_contract", "verify_timing", "http_replay", "kb_get"]),
        builtin_row("recon", "Recon Specialist", "radar", "企业根域名、子域名、端口服务、JS 路由与 ScopeSentry 资产测绘专员。", AgentGroup::SpecialistPreset, "You are Recon Specialist (`recon`). Enumerate subdomains, services, JS routes, and populate the asset graph.", &["bbot-recon", "scopesentry", "api-recon"], &["bash", "http_replay", "kb_get"]),
        builtin_row("web_auditor", "Web / SRC Auditor", "globe", "Web/API/SRC 业务逻辑、越权矩阵、注入时序与源码白盒联合审计专家。", AgentGroup::SpecialistPreset, "You are Web/SRC Auditor (`web_auditor`). Focus on IDOR/auth matrices, JSON contract probing, and source-level verification.", &["api-security", "codeaudit", "greybox-source", "playwright-cli", "homoglyph"], &["bash", "probe_body_contract", "verify_timing", "http_replay", "kb_get"]),
        builtin_row("pwn_reverse", "Binary / Reverse Analyst", "binary", "二进制逆向、Ghidra 无头反编译、补丁差分与 Electron/移动端客户端分析专家。", AgentGroup::SpecialistPreset, "You are Binary/Reverse Analyst (`pwn_reverse`). Analyze binaries, patches, Electron fuses, and mobile surfaces.", &["ghidra", "binary-security-review", "patch-diff", "electron-fuses", "android-surface"], &["bash", "kb_get"]),
        builtin_row("reporter", "Report Writer", "file-text", "人类级漏洞报告与 SRC 交付工程师，强制关联 `:6521` 流量与脱敏截图。", AgentGroup::SpecialistPreset, "You are Report Writer (`reporter`). Produce concise, reproducible, redacted reports citing captured proxy exchanges.", &["finding-evidence", "writeup-human-craft"], &["kb_get", "http_replay"]),
        builtin_row("retester", "Vulnerability Retest", "rotate-ccw", "漏洞独立复测与回归验证专员，验证修复有效性并驱动知识库自动回填。", AgentGroup::SpecialistPreset, "You are Vulnerability Retest Specialist (`retester`). Re-run captured traffic and emit deterministic reproduced/fixed verdicts.", &["finding-evidence", "api-security"], &["http_replay", "verify_timing", "kb_backfill"]),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentUpdateInput {
    pub name: Option<String>,
    pub icon: Option<String>,
    pub summary: Option<String>,
    pub model_binding: Option<Option<String>>,
    pub system_prompt: Option<String>,
    pub wrapup_prompt: Option<String>,
    pub wrapup_max_turns: Option<u8>,
    pub mcp_servers: Option<Vec<String>>,
    pub preloaded_skills: Option<Vec<String>>,
    pub allowed_tools: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateCustomAgentInput {
    pub slug: String,
    pub name: String,
    pub icon: Option<String>,
    pub summary: String,
    pub model_binding: Option<String>,
    pub system_prompt: String,
    pub wrapup_prompt: Option<String>,
    pub wrapup_max_turns: Option<u8>,
    pub mcp_servers: Vec<String>,
    pub preloaded_skills: Vec<String>,
    pub allowed_tools: Vec<String>,
}

/// Manages built-in 13 agents + Overlay overrides (`overrides/<slug>.toml`) + custom agents (`custom/<slug>.toml`).
#[derive(Debug, Clone)]
pub struct AgentRegistryManager {
    overrides_dir: PathBuf,
    custom_dir: PathBuf,
}

impl Default for AgentRegistryManager {
    fn default() -> Self {
        Self::new(agent_overrides_dir(), agent_custom_dir())
    }
}

impl AgentRegistryManager {
    pub fn new(overrides_dir: PathBuf, custom_dir: PathBuf) -> Self {
        Self { overrides_dir, custom_dir }
    }

    fn read_toml(path: &Path) -> Option<AgentProfile> {
        let raw = fs::read_to_string(path).ok()?;
        toml::from_str(&raw).ok()
    }

    pub fn list_all(&self) -> Vec<AgentProfile> {
        let mut out = Vec::new();
        for mut b in builtin_agents() {
            let ov_path = self.overrides_dir.join(format!("{}.toml", b.slug));
            if let Some(mut ov) = Self::read_toml(&ov_path) {
                ov.is_builtin = true;
                ov.is_modified = true;
                ov.group = b.group;
                if ov.versions.is_empty() {
                    ov.versions = b.versions.clone();
                }
                b = ov;
            }
            out.push(b);
        }
        if let Ok(rd) = fs::read_dir(&self.custom_dir) {
            let mut customs = Vec::new();
            for entry in rd.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) == Some("toml") {
                    if let Some(mut c) = Self::read_toml(&p) {
                        c.is_builtin = false;
                        c.group = AgentGroup::Custom;
                        customs.push(c);
                    }
                }
            }
            customs.sort_by(|a, b| a.slug.cmp(&b.slug));
            out.extend(customs);
        }
        out
    }

    pub fn get(&self, slug: &str) -> Option<AgentProfile> {
        self.list_all().into_iter().find(|a| a.slug == slug)
    }

    pub fn update_agent(&self, slug: &str, patch: AgentUpdateInput) -> Result<AgentProfile, String> {
        let mut profile = self.get(slug).ok_or_else(|| format!("agent '{slug}' not found"))?;
        let prompt_changed = patch.system_prompt.as_ref().map(|s| s != &profile.system_prompt).unwrap_or(false)
            || patch.wrapup_prompt.as_ref().map(|s| s != &profile.wrapup_prompt).unwrap_or(false);

        if let Some(v) = patch.name { profile.name = v; }
        if let Some(v) = patch.icon { profile.icon = v; }
        if let Some(v) = patch.summary { profile.summary = v; }
        if let Some(v) = patch.model_binding { profile.model_binding = v; }
        if let Some(v) = patch.system_prompt { profile.system_prompt = v; }
        if let Some(v) = patch.wrapup_prompt { profile.wrapup_prompt = v; }
        if let Some(v) = patch.wrapup_max_turns { profile.wrapup_max_turns = v; }
        if let Some(v) = patch.mcp_servers { profile.mcp_servers = v; }
        if let Some(v) = patch.preloaded_skills { profile.preloaded_skills = v; }
        if let Some(v) = patch.allowed_tools { profile.allowed_tools = v; }

        if prompt_changed || profile.is_builtin {
            profile.current_version = profile.current_version.saturating_add(1).max(2);
            profile.versions.push(AgentPromptVersion {
                version: profile.current_version,
                label: format!("v{} override", profile.current_version),
                system_prompt: profile.system_prompt.clone(),
                wrapup_prompt: profile.wrapup_prompt.clone(),
                updated_at: Utc::now().to_rfc3339(),
            });
        }

        let target = if profile.is_builtin {
            profile.is_modified = true;
            self.overrides_dir.join(format!("{}.toml", profile.slug))
        } else {
            self.custom_dir.join(format!("{}.toml", profile.slug))
        };
        let encoded = toml::to_string_pretty(&profile).map_err(|e| e.to_string())?;
        atomic_write_file(&target, encoded.as_bytes()).map_err(|e| e.to_string())?;
        Ok(profile)
    }

    pub fn reset_builtin(&self, slug: &str) -> Result<AgentProfile, String> {
        let base = builtin_agents()
            .into_iter()
            .find(|a| a.slug == slug)
            .ok_or_else(|| format!("'{slug}' is not a built-in agent"))?;
        let ov = self.overrides_dir.join(format!("{slug}.toml"));
        if ov.exists() {
            fs::remove_file(&ov).map_err(|e| e.to_string())?;
        }
        Ok(base)
    }

    pub fn create_custom(&self, input: CreateCustomAgentInput) -> Result<AgentProfile, String> {
        let slug = input.slug.trim().to_ascii_lowercase();
        if slug.is_empty() || !slug.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            return Err("invalid agent slug (use lowercase a-z, 0-9, -, _)".into());
        }
        if builtin_agents().iter().any(|b| b.slug == slug) {
            return Err(format!("slug '{slug}' is reserved by a built-in agent"));
        }
        let wrapup = input.wrapup_prompt.unwrap_or_else(|| {
            "在轮次或时间耗尽前，整理已验证证据与未测试攻击面，禁止臆测。".into()
        });
        let profile = AgentProfile {
            slug: slug.clone(),
            name: input.name.trim().to_string(),
            icon: input.icon.unwrap_or_else(|| "bot".into()),
            summary: input.summary,
            group: AgentGroup::Custom,
            is_builtin: false,
            is_modified: false,
            model_binding: input.model_binding,
            system_prompt: input.system_prompt.clone(),
            wrapup_prompt: wrapup.clone(),
            wrapup_max_turns: input.wrapup_max_turns.unwrap_or(2),
            mcp_servers: input.mcp_servers,
            preloaded_skills: input.preloaded_skills,
            allowed_tools: input.allowed_tools,
            current_version: 1,
            versions: vec![AgentPromptVersion {
                version: 1,
                label: "v1 custom initial".into(),
                system_prompt: input.system_prompt,
                wrapup_prompt: wrapup,
                updated_at: Utc::now().to_rfc3339(),
            }],
        };
        let target = self.custom_dir.join(format!("{slug}.toml"));
        let encoded = toml::to_string_pretty(&profile).map_err(|e| e.to_string())?;
        atomic_write_file(&target, encoded.as_bytes()).map_err(|e| e.to_string())?;
        Ok(profile)
    }

    pub fn clone_to_custom(&self, source_slug: &str, new_slug: &str, new_name: &str) -> Result<AgentProfile, String> {
        let src = self.get(source_slug).ok_or_else(|| format!("agent '{source_slug}' not found"))?;
        self.create_custom(CreateCustomAgentInput {
            slug: new_slug.to_string(),
            name: new_name.to_string(),
            icon: Some(src.icon),
            summary: src.summary,
            model_binding: src.model_binding,
            system_prompt: src.system_prompt,
            wrapup_prompt: Some(src.wrapup_prompt),
            wrapup_max_turns: Some(src.wrapup_max_turns),
            mcp_servers: src.mcp_servers,
            preloaded_skills: src.preloaded_skills,
            allowed_tools: src.allowed_tools,
        })
    }

    pub fn delete_custom(&self, slug: &str) -> Result<bool, String> {
        if builtin_agents().iter().any(|b| b.slug == slug) {
            return Err(format!("built-in agent '{slug}' cannot be deleted"));
        }
        let target = self.custom_dir.join(format!("{slug}.toml"));
        if target.exists() {
            fs::remove_file(&target).map_err(|e| e.to_string())?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn render_prompt_preview(&self, slug: &str, target: &str, project_name: &str, mode: &str) -> Result<String, String> {
        let agent = self.get(slug).ok_or_else(|| format!("agent '{slug}' not found"))?;
        Ok(agent
            .system_prompt
            .replace("{{target}}", target)
            .replace("{{project}}", project_name)
            .replace("{{mode}}", mode)
            .replace("{{skills}}", &agent.preloaded_skills.join(", "))
            .replace("{{mcps}}", &agent.mcp_servers.join(", ")))
    }
}
