//! Built-in (15 roles, each backed by 12–20 KiB industrial prompts in `handler-prompt`) & custom agent registry
//! with Overlay overrides (`<HANDLER_HOME>/agents/overrides/<slug>.toml`),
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
    mcp_servers: &[&str],
    preloaded_skills: &[&str],
    allowed_tools: &[&str],
) -> AgentProfile {
    let system_prompt = handler_prompt::subagent_role_prompt(slug)
        .unwrap_or("You are a Handler specialist agent.");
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
        mcp_servers: mcp_servers.iter().map(|s| (*s).into()).collect(),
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

/// Returns all 16 built-in Handler agents (8 core orchestration/verdict + 8 specialist subagents),
/// synchronized 1:1 with `handler-prompt` (12–20 KiB role contracts), real `McpHub` server names,
/// real `skills/registry.json` skills, and callable runtime tools (with on-demand `find_skill`/`load_skill`).
pub fn builtin_agents() -> Vec<AgentProfile> {
    vec![
        builtin_row(
            "mainagent",
            "Commander / Main",
            "crown",
            "主控编排与任务派发中枢，统筹目标拆解、证据汇聚与多智能体协同。",
            AgentGroup::CoreOrchestration,
            &["knowledge_base", "memory", "cve", "kali_mcp", "osint-mcp-server"],
            &["speculative-fanout-planner", "multi-agent-handoff-composer", "jev-evidence-packager", "src-scope-recon", "ctf-fast-triage"],
            &["run_shell", "Read", "Write", "Edit", "Glob", "Grep", "list_dir", "find_skill", "load_skill", "mcp_discover_tools", "mcp_call_server", "kb_search", "kb_read", "memory_search", "memory_read", "memory_write", "report_asset", "report_capability", "report_finding"],
        ),
        builtin_row(
            "coordinator",
            "Swarm Coordinator",
            "network",
            "主从与多智能体并行协同调度官，负责任务切片、结果综合与只读交叉复核派发。",
            AgentGroup::CoreOrchestration,
            &["knowledge_base", "memory", "cve", "kali_mcp"],
            &["speculative-fanout-planner", "multi-agent-handoff-composer", "jev-evidence-packager"],
            &["Read", "Glob", "Grep", "list_dir", "find_skill", "load_skill", "kb_search", "kb_read", "memory_search", "memory_read", "memory_write", "report_asset", "report_finding"],
        ),
        builtin_row(
            "goals",
            "Goal Decomposer",
            "target",
            "将企业范围、测试需求或 CTF 赛题拆解为可度量、可收敛的目标树与阶段里程碑。",
            AgentGroup::CoreOrchestration,
            &["knowledge_base", "memory", "osint-mcp-server"],
            &["src-scope-recon", "attack-surface-mapper", "speculative-fanout-planner", "ctf-fast-triage"],
            &["Read", "Glob", "Grep", "list_dir", "find_skill", "load_skill", "kb_search", "kb_read", "memory_search", "memory_read", "osint_recon", "report_asset"],
        ),
        builtin_row(
            "planner",
            "Planner",
            "map",
            "首轮自动预查三档知识库与历史记忆，动态规划测试路径、优先级与并行任务队列。",
            AgentGroup::CoreOrchestration,
            &["knowledge_base", "memory", "cve", "osint-mcp-server"],
            &["speculative-fanout-planner", "multi-agent-handoff-composer", "attack-surface-mapper", "api-recon", "greybox-source"],
            &["Read", "Glob", "Grep", "list_dir", "find_skill", "load_skill", "kb_search", "kb_read", "memory_search", "memory_read", "cve_search_latest", "cve_enrich", "osint_recon"],
        ),
        builtin_row(
            "worker",
            "Worker / Exploit Builder",
            "cpu",
            "一线执行与验证构建引擎，负责确定性探测脚本、代理流量采集与漏洞链复现验证。",
            AgentGroup::CoreOrchestration,
            &["kali_mcp", "cyberchef", "docker", "cve", "knowledge_base", "memory"],
            &["poc-script-hardening", "sqli-boolean-time-gate", "ssrf-cloud-metadata", "ssti-sandbox-escape", "api-security", "nuclei-scan", "finding-evidence"],
            &["run_shell", "start_background_task", "check_background_task", "stop_background_task", "Read", "Write", "Edit", "Glob", "Grep", "list_dir", "find_skill", "load_skill", "mcp_discover_tools", "mcp_call_server", "kb_search", "kb_read", "memory_search", "memory_read", "cve_search_latest", "container_run", "report_asset", "report_capability", "report_finding"],
        ),
        builtin_row(
            "judge",
            "Judge (JEV)",
            "shield-check",
            "独立证据裁决官，基于原始流量、时间统计与复现步骤执行严格 JEV 裁决。",
            AgentGroup::CoreOrchestration,
            &["knowledge_base", "memory", "cyberchef"],
            &["jev-evidence-packager", "finding-evidence", "grounded-report-writer"],
            &["Read", "Glob", "Grep", "list_dir", "find_skill", "load_skill", "kb_search", "kb_read", "memory_search", "memory_read", "memory_write", "report_finding"],
        ),
        builtin_row(
            "reviewer",
            "Reviewer / Observer",
            "eye",
            "只读安全合规与证据复核官，独立核查误报边界、影响定级与脱敏完整性。",
            AgentGroup::CoreOrchestration,
            &["knowledge_base", "memory", "semgrep-mcp", "cyberchef"],
            &["finding-evidence", "jev-evidence-packager", "secure-diff-code-review", "third-party-code-review"],
            &["Read", "Glob", "Grep", "list_dir", "find_skill", "load_skill", "kb_search", "kb_read", "memory_search", "memory_read", "semgrep_scan"],
        ),
        builtin_row(
            "auto",
            "Auto Router",
            "sparkles",
            "自适应路由模式，根据靶标类型与上下文自动选择单兵、主从或集群协同策略。",
            AgentGroup::CoreOrchestration,
            &["kali_mcp", "osint-mcp-server", "cyberchef", "cve", "knowledge_base", "memory"],
            &["speculative-fanout-planner", "attack-surface-mapper", "api-security", "ctf-fast-triage", "finding-evidence"],
            &["run_shell", "Read", "Write", "Edit", "Glob", "Grep", "list_dir", "find_skill", "load_skill", "mcp_discover_tools", "mcp_call_server", "kb_search", "kb_read", "memory_search", "memory_read", "osint_recon", "cve_search_latest", "report_asset", "report_finding"],
        ),
        builtin_row(
            "pentest",
            "Security Assessment",
            "crosshair",
            "全流程授权安全评估专职智能体，覆盖资产测绘、漏洞链验证、云原生与内网评估。",
            AgentGroup::SpecialistPreset,
            &["kali_mcp", "tscanplus-mcp", "pd-recon-mcp", "yakit-mcp", "burp-mcp", "caido-mcp", "cve", "knowledge_base", "memory", "docker"],
            &["src-scope-recon", "api-recon", "api-security", "nuclei-scan", "sqli-boolean-time-gate", "idor-tenant-matrix", "ssrf-cloud-metadata", "ad-network-audit", "k8s-rbac-audit", "finding-evidence"],
            &["run_shell", "start_background_task", "check_background_task", "stop_background_task", "Read", "Write", "Edit", "Glob", "Grep", "list_dir", "find_skill", "load_skill", "mcp_discover_tools", "mcp_call_server", "kb_search", "kb_read", "memory_search", "memory_read", "cve_search_latest", "cve_enrich", "osint_recon", "container_run", "hacker_browser_get_cookies", "hacker_browser_traffic", "report_asset", "report_capability", "report_finding"],
        ),
        builtin_row(
            "recon",
            "Recon Specialist",
            "radar",
            "企业根域名、子域名、端口服务、JS Webpack 路由与指纹 CVE 资产测绘专员。",
            AgentGroup::SpecialistPreset,
            &["osint-mcp-server", "kali_mcp", "pd-recon-mcp", "cyberspace-map-mcp", "tscanplus-mcp", "cve", "knowledge_base", "memory"],
            &["src-scope-recon", "src-js-webpack-hunt", "attack-surface-mapper", "nmap-service-triage", "bbot-recon", "scopesentry", "api-recon"],
            &["run_shell", "start_background_task", "check_background_task", "stop_background_task", "Read", "Write", "Glob", "Grep", "list_dir", "find_skill", "load_skill", "mcp_discover_tools", "mcp_call_server", "kb_search", "kb_read", "memory_search", "memory_read", "osint_recon", "cve_search_latest", "cve_enrich", "report_asset", "report_capability"],
        ),
        builtin_row(
            "web_auditor",
            "Web / SRC Auditor",
            "globe",
            "Web / API / SRC 业务逻辑、越权矩阵、注入时序与白盒源码联合审计专家。",
            AgentGroup::SpecialistPreset,
            &["kali_mcp", "cyberchef", "tscanplus-mcp", "burp-mcp", "caido-mcp", "yakit-mcp", "semgrep-mcp", "cve", "knowledge_base", "memory"],
            &["src-authz-idor-matrix", "src-business-logic", "src-api-graphql-audit", "sqli-boolean-time-gate", "xss-context-bypass", "ssrf-cloud-metadata", "ssti-sandbox-escape", "jwt-key-audit", "oauth-csrf-redirect", "codeaudit", "greybox-source", "playwright-cli"],
            &["run_shell", "start_background_task", "check_background_task", "stop_background_task", "Read", "Write", "Edit", "Glob", "Grep", "list_dir", "find_skill", "load_skill", "mcp_discover_tools", "mcp_call_server", "kb_search", "kb_read", "memory_search", "memory_read", "cve_search_latest", "cve_enrich", "semgrep_scan", "hacker_browser_get_cookies", "hacker_browser_traffic", "report_asset", "report_capability", "report_finding"],
        ),
        builtin_row(
            "pwn_reverse",
            "Binary / Pwn & Reverse",
            "binary",
            "二进制逆向、ELF/PE/APK 反编译、内存安全与补丁差分分析专家。",
            AgentGroup::SpecialistPreset,
            &["ghidra-reva-mcp", "re-mcp", "pwndbg-mcp", "x64dbg-mcp", "jadx-mcp", "docker", "cyberchef", "kali_mcp", "knowledge_base", "memory"],
            &["pwn-env-triage-patch", "pwn-stack-rop-ret2libc", "pwn-heap-tcache-fastbin", "pwn-fmtstr-exploitation", "re-triage-static-dynamic", "re-crypto-algo-recovery", "re-android-apk-jni", "elf-got-plt-triage", "ghidra", "binary-security-review", "patch-diff"],
            &["run_shell", "start_background_task", "check_background_task", "stop_background_task", "Read", "Write", "Edit", "Glob", "Grep", "list_dir", "find_skill", "load_skill", "mcp_discover_tools", "mcp_call_server", "kb_search", "kb_read", "memory_search", "memory_read", "container_run", "container_session_start", "container_session_exec", "container_session_stop", "report_capability", "report_finding"],
        ),
        builtin_row(
            "crypto_decoder",
            "Crypto & Protocol Decoder",
            "key",
            "密码学分析、JWT/签名审计、编码解码与协议流量取证专家。",
            AgentGroup::SpecialistPreset,
            &["cyberchef", "docker", "knowledge_base", "memory"],
            &["padding-oracle-probe", "weak-prng-seed-audit", "jwt-key-audit", "re-crypto-algo-recovery", "pcap-protocol-forensics"],
            &["run_shell", "Read", "Write", "Edit", "Glob", "Grep", "list_dir", "find_skill", "load_skill", "mcp_discover_tools", "mcp_call_server", "kb_search", "kb_read", "memory_search", "memory_read", "container_run", "report_capability", "report_finding"],
        ),
        builtin_row(
            "ai_security_auditor",
            "AI / LLM Security Auditor",
            "shield",
            "AI 基础设施指纹与 CVE 审查、提示词注入评估及 MCP/Skill 意图一致性审计专家。",
            AgentGroup::SpecialistPreset,
            &["aig-mcp-scan", "semgrep-mcp", "trivy-mcp", "kali_mcp", "cve", "knowledge_base", "memory"],
            &["ai-infra-fingerprint-audit", "mcp-skill-intent-audit", "llm-prompt-injection-eval", "ai-app-security", "codeaudit"],
            &["run_shell", "Read", "Write", "Edit", "Glob", "Grep", "list_dir", "find_skill", "load_skill", "mcp_discover_tools", "mcp_call_server", "kb_search", "kb_read", "memory_search", "memory_read", "aig_audit", "semgrep_scan", "cve_search_latest", "cve_enrich", "report_asset", "report_finding"],
        ),
        builtin_row(
            "reporter",
            "Report & Writeup Writer",
            "file-text",
            "人类级 SRC 漏洞报告与 CTF Writeup 交付工程师，强制绑定原始流量与脱敏证据。",
            AgentGroup::SpecialistPreset,
            &["knowledge_base", "memory"],
            &["src-report-composer", "ctf-writeup-composer", "writeup-human-craft", "grounded-report-writer", "finding-evidence"],
            &["Read", "Write", "Edit", "Glob", "Grep", "list_dir", "find_skill", "load_skill", "kb_search", "kb_read", "kb_create", "memory_search", "memory_read", "memory_write"],
        ),
        builtin_row(
            "retester",
            "Vulnerability Retest",
            "rotate-ccw",
            "漏洞独立复测与回归验证专员，验证修复有效性并驱动知识库弹药自动回填。",
            AgentGroup::SpecialistPreset,
            &["kali_mcp", "cyberchef", "yakit-mcp", "burp-mcp", "knowledge_base", "memory"],
            &["finding-evidence", "jev-evidence-packager", "api-security", "poc-script-hardening"],
            &["run_shell", "Read", "Write", "Glob", "Grep", "list_dir", "find_skill", "load_skill", "mcp_discover_tools", "mcp_call_server", "kb_search", "kb_read", "memory_search", "memory_read", "memory_write", "hacker_browser_get_cookies", "hacker_browser_traffic", "report_finding"],
        ),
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
