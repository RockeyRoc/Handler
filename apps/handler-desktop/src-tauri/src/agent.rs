use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use handler_brain::{
    assemble_three_layer_prompt_with_profile, load_role_prompt_template, DynamicPromptContext,
    MemoryKind, MemoryReadStatus, MemoryScope, MemoryVerdict, PromptProfile, PromptRole,
    SessionReportInput, SharedMemoryWriteRequest, TurnReminderContext,
};
use handler_core::{
    is_loopback_url, resolve_host_path_for_os, scan_and_sanitize_l1, AssetAnchorRecord,
    AssetAnchorRelation, AssetNodeRecord, AssetNormalizer, AssetTestStatus, AssetType,
    CapabilityKind, ChatMessageRecord, ContextBudget, CoreStateBlock, EgressPolicy, ExecutionMode,
    ExecutionStepRecord, FindingTrustState, GlobalConfig, GraphEdge, GraphNode, NodeType,
    ProbeObservation, ProjectMode, ReasoningEffort, RunStatus, ScopeGuard, ScoringPolicy,
    SessionCapabilityRecord, SessionMessageRecord, StateAnchor, StepKind, Verdict, VulnSeverity,
    Workspace,
};
use handler_gateway::resolve_secret_ref;
use handler_judge::{CommandEvidence, HardGateOutcome, HardGateValidator, JudgeRequest};
use handler_llm::split_think_and_content;
use handler_runner::{
    evaluate_command_guard, is_wsl_distro_usable, win_to_wsl_path, CommandGuardContext,
    ExecutionRequest, ShellBackend, ToolOutputCompactor, WindowsShellExecutor,
    DEFAULT_COMPACT_THRESHOLD_BYTES,
};
use handler_store::GraphStore;
use handler_swarm::{StepStreamItem, SwarmEvent, TaskStreamEvent};
use serde_json::{json, Value};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::agent_modes::{
    auto_extract_capabilities_and_findings, build_desktop_judge_router,
    build_workspace_artifact_index, detect_flag_candidate, ensure_evidence_file,
    execute_master_worker_delegation, execute_observer_audit, execute_swarm_legion,
    extract_concise_evidence_summary, is_non_evidence_meta_tool, is_operational_task,
    list_available_external_cli_agents, looks_like_premature_stop,
    master_worker_extra_tools_for_state, phase_display, record_script_tracking,
    run_jev_finding_validation, swarm_extra_tools_for_state,
};
use crate::async_lanes::{async_lane_extra_tools_for_state, AsyncLaneManager};
use crate::state::{DesktopState, LaunchTaskRequest};

#[derive(Debug, Clone)]
pub struct ResolvedLlmTarget {
    pub provider_id: String,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub is_local: bool,
    pub max_output_tokens: Option<usize>,
    /// Canonical Handler routing group name ONLY when the target was resolved from a Handler
    /// routing group (`auto/<group>` or `req.group_name` fallback). Always `None` when the user
    /// explicitly selected a direct `<provider>/<model>`.
    pub route_group: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct ParsedToolCall {
    pub id: String,
    pub name: String,
    pub arguments_json: String,
}

#[derive(Debug, Default)]
struct IncrementalThinkSplitter {
    in_think: bool,
    carry: String,
}

impl IncrementalThinkSplitter {
    fn feed(&mut self, chunk: &str) -> (String, String) {
        self.carry.push_str(chunk);
        let mut thinking_out = String::new();
        let mut content_out = String::new();

        loop {
            if self.in_think {
                if let Some(end_idx) = self.carry.find("</think>") {
                    thinking_out.push_str(&self.carry[..end_idx]);
                    self.carry.drain(..end_idx + "</think>".len());
                    self.in_think = false;
                } else {
                    let keep = suffix_tag_overlap(&self.carry, "</think>");
                    let safe_len = self.carry.len().saturating_sub(keep);
                    if safe_len > 0 {
                        thinking_out.push_str(&self.carry[..safe_len]);
                        self.carry.drain(..safe_len);
                    }
                    break;
                }
            } else if let Some(start_idx) = self.carry.find("<think>") {
                content_out.push_str(&self.carry[..start_idx]);
                self.carry.drain(..start_idx + "<think>".len());
                self.in_think = true;
            } else {
                let keep = suffix_tag_overlap(&self.carry, "<think>");
                let safe_len = self.carry.len().saturating_sub(keep);
                if safe_len > 0 {
                    content_out.push_str(&self.carry[..safe_len]);
                    self.carry.drain(..safe_len);
                }
                break;
            }
        }

        (thinking_out, content_out)
    }

    fn finish(mut self) -> (String, String) {
        let rest = std::mem::take(&mut self.carry);
        if self.in_think {
            (rest, String::new())
        } else {
            (String::new(), rest)
        }
    }
}

fn suffix_tag_overlap(haystack: &str, tag: &str) -> usize {
    let max_k = haystack.len().min(tag.len().saturating_sub(1));
    for k in (1..=max_k).rev() {
        if haystack.is_char_boundary(haystack.len() - k)
            && haystack.ends_with(&tag[..k])
        {
            return k;
        }
    }
    0
}

fn resolve_group_with_legacy_alias<'a>(
    cfg: &'a GlobalConfig,
    raw_name: &str,
) -> Option<(&'a str, &'a handler_core::AgentGroupConfig)> {
    let key = raw_name.trim();
    if let Some((k, grp)) = cfg.agent_groups.get_key_value(key) {
        return Some((k.as_str(), grp));
    }
    let alias = match key {
        "offline_solo" => Some("local"),
        "deep_audit" | "web_assault" => Some("legion"),
        "ultra-judge" => Some("judge"),
        s if s.starts_with("profile_") => Some("local"),
        _ => None,
    };
    alias.and_then(|mapped| {
        cfg.agent_groups
            .get_key_value(mapped)
            .map(|(k, grp)| (k.as_str(), grp))
    })
}

fn find_provider_id_for_prefix(cfg: &GlobalConfig, raw_prefix: &str) -> Option<String> {
    let prefix = raw_prefix.trim();
    if prefix.is_empty() || prefix.eq_ignore_ascii_case("auto") {
        return None;
    }
    if cfg.providers.contains_key(prefix) {
        return Some(prefix.to_string());
    }
    if let Some((id, _)) = cfg
        .providers
        .iter()
        .find(|(id, _)| id.eq_ignore_ascii_case(prefix))
    {
        return Some(id.clone());
    }
    if prefix.eq_ignore_ascii_case("magpie") {
        if let Some((id, _)) = cfg
            .providers
            .iter()
            .find(|(id, _)| id.to_ascii_lowercase().contains("magpie"))
        {
            return Some(id.clone());
        }
    }
    None
}

fn resolve_provider_target_optional(
    state: &DesktopState,
    cfg: &GlobalConfig,
    provider_id: &str,
    model: &str,
    max_output_tokens: Option<usize>,
    route_group: Option<String>,
) -> Option<ResolvedLlmTarget> {
    let provider = cfg.providers.get(provider_id)?;
    let is_local = provider.is_local.unwrap_or(false) || is_loopback_url(&provider.base_url);
    if state.gateway.is_egress_blocked() && !is_local {
        return None;
    }
    let eff_ref = provider.effective_key_ref();
    let api_key = if eff_ref.is_empty() {
        provider.api_key.clone()
    } else if is_local && eff_ref == "local-no-key" {
        "local-no-key".to_string()
    } else {
        resolve_secret_ref(eff_ref, state.gateway.secrets.as_ref())
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                if !provider.api_key.trim().is_empty() {
                    provider.api_key.clone()
                } else if is_local {
                    "local-no-key".to_string()
                } else {
                    String::new()
                }
            })
    };
    if api_key.trim().is_empty() && !is_local {
        return None;
    }
    Some(ResolvedLlmTarget {
        provider_id: provider_id.to_string(),
        base_url: provider.base_url.trim_end_matches('/').to_string(),
        api_key,
        model: model.to_string(),
        is_local,
        max_output_tokens: max_output_tokens.filter(|&n| n > 0),
        route_group,
    })
}

fn pick_group_native_member(
    grp: &handler_core::AgentGroupConfig,
    desired_role: handler_core::RouteMemberRole,
) -> Option<&handler_core::AgentMemberConfig> {
    let eligible = |m: &&handler_core::AgentMemberConfig| {
        m.enabled
            && m.kind == "native_llm"
            && !m.provider.trim().is_empty()
            && !m.model.trim().is_empty()
    };
    if grp.parsed_strategy() == handler_core::RoutingStrategy::DelegentTiered {
        grp.members
            .iter()
            .filter(eligible)
            .find(|m| m.role == desired_role)
            .or_else(|| {
                grp.members
                    .iter()
                    .filter(eligible)
                    .find(|m| m.role == handler_core::RouteMemberRole::General)
            })
            .or_else(|| grp.members.iter().find(eligible))
    } else {
        grp.members.iter().find(eligible)
    }
}

/// Resolves the Delegent `Soldier` model slot ONLY when the active target was explicitly
/// resolved from a Handler routing group (`fallback.route_group.is_some()`) using
/// `DelegentTiered` strategy (e.g. `auto/legion` or a custom tiered routing group).
///
/// When the user selected a direct `<provider>/<model>` (`fallback.route_group.is_none()`),
/// built-in specialist subagents strictly inherit `fallback` and NEVER jump to `legion` / local models.
pub fn resolve_soldier_llm_target(
    state: &DesktopState,
    cfg: &GlobalConfig,
    fallback: &ResolvedLlmTarget,
) -> ResolvedLlmTarget {
    let Some(group_name) = fallback.route_group.as_deref() else {
        return fallback.clone();
    };
    let Some((canonical_name, grp)) = resolve_group_with_legacy_alias(cfg, group_name) else {
        return fallback.clone();
    };
    if grp.parsed_strategy() != handler_core::RoutingStrategy::DelegentTiered {
        return fallback.clone();
    }
    let Some(soldier) = grp.members.iter().find(|m| {
        m.enabled
            && m.kind == "native_llm"
            && m.role == handler_core::RouteMemberRole::Soldier
            && !m.provider.trim().is_empty()
            && !m.model.trim().is_empty()
    }) else {
        return fallback.clone();
    };
    resolve_provider_target_optional(
        state,
        cfg,
        &soldier.provider,
        &soldier.model,
        None,
        Some(canonical_name.to_string()),
    )
    .unwrap_or_else(|| fallback.clone())
}

/// Resolves the effective LLM target for subagents given the main target and optional
/// Composer `subagent` preference:
/// - Explicit `auto/<group>` in `selected_subagent`: routes through that Handler routing group
///   (preferring its `Soldier` slot when `DelegentTiered`).
/// - Explicit `<provider>/<model>` in `selected_subagent`: pins subagents to that direct model
///   (`route_group = None`) without applying `legion` Soldier substitution.
/// - `"follow"` / empty / preset specialist / external CLI: inherits `main_target` via
///   `resolve_soldier_llm_target`, which uses `Soldier` ONLY when the main model itself selected
///   a Handler `DelegentTiered` routing group.
pub fn resolve_subagent_llm_target(
    state: &DesktopState,
    cfg: &GlobalConfig,
    main_target: &ResolvedLlmTarget,
    selected_subagent: Option<&str>,
    _effort: ReasoningEffort,
) -> ResolvedLlmTarget {
    let pref = selected_subagent.map(str::trim).unwrap_or("");
    if !pref.is_empty() && !pref.eq_ignore_ascii_case("follow") && pref != "worker-llm" {
        if let Some(group_name) = pref.strip_prefix("auto/") {
            if let Some((canonical_name, grp)) = resolve_group_with_legacy_alias(cfg, group_name) {
                let desired = if grp.parsed_strategy() == handler_core::RoutingStrategy::DelegentTiered
                {
                    handler_core::RouteMemberRole::Soldier
                } else {
                    handler_core::RouteMemberRole::Commander
                };
                if let Some(member) = pick_group_native_member(grp, desired) {
                    if let Some(resolved) = resolve_provider_target_optional(
                        state,
                        cfg,
                        &member.provider,
                        &member.model,
                        None,
                        Some(canonical_name.to_string()),
                    ) {
                        return resolved;
                    }
                }
            }
        } else if let Some((prov_prefix, model_rest)) = pref.split_once('/') {
            let clean_model = model_rest.trim();
            if !clean_model.is_empty() {
                if let Some(prov_id) = find_provider_id_for_prefix(cfg, prov_prefix) {
                    if let Some(resolved) = resolve_provider_target_optional(
                        state,
                        cfg,
                        &prov_id,
                        clean_model,
                        None,
                        None,
                    ) {
                        return resolved;
                    }
                }
            }
        }
    }
    resolve_soldier_llm_target(state, cfg, main_target)
}

pub fn resolve_llm_target(
    state: &DesktopState,
    cfg: &GlobalConfig,
    req: &LaunchTaskRequest,
    _effort: ReasoningEffort,
) -> Result<ResolvedLlmTarget, String> {
    let label = req.model_label.as_deref().map(str::trim).unwrap_or("");

    let mut chosen_provider_id = String::new();
    let mut chosen_model = String::new();
    let mut resolved_route_group: Option<String> = None;

    if let Some(group_name) = label.strip_prefix("auto/") {
        if let Some((canonical_name, grp)) = resolve_group_with_legacy_alias(cfg, group_name) {
            if let Some(member) =
                pick_group_native_member(grp, handler_core::RouteMemberRole::Commander)
            {
                chosen_provider_id = member.provider.clone();
                chosen_model = member.model.clone();
                resolved_route_group = Some(canonical_name.to_string());
            }
        }
    } else if let Some((prov_prefix, model_rest)) = label.split_once('/') {
        let clean_model = model_rest.trim();
        if !clean_model.is_empty() {
            if let Some(prov_id) = find_provider_id_for_prefix(cfg, prov_prefix) {
                chosen_provider_id = prov_id;
                chosen_model = clean_model.to_string();
                resolved_route_group = None;
            }
        }
    }

    if chosen_provider_id.is_empty() && !req.group_name.trim().is_empty() {
        if let Some((canonical_name, grp)) =
            resolve_group_with_legacy_alias(cfg, req.group_name.trim())
        {
            if let Some(member) =
                pick_group_native_member(grp, handler_core::RouteMemberRole::Commander)
            {
                chosen_provider_id = member.provider.clone();
                chosen_model = member.model.clone();
                resolved_route_group = Some(canonical_name.to_string());
            }
        }
    }

    if chosen_provider_id.is_empty() {
        if let Some((pid, prov)) = cfg
            .providers
            .iter()
            .find(|(_, p)| !p.base_url.trim().is_empty() && !p.models.is_empty())
            .or_else(|| cfg.providers.iter().find(|(_, p)| !p.base_url.trim().is_empty()))
        {
            chosen_provider_id = pid.clone();
            chosen_model = prov
                .models
                .first()
                .cloned()
                .unwrap_or_else(|| "default".to_string());
        }
    }

    if chosen_provider_id.is_empty() {
        return Err("未在配置中找到可用的模型供应商（请在「设置 → 模型与网关」中配置 Provider 与模型）。".to_string());
    }

    let provider = cfg.providers.get(&chosen_provider_id).ok_or_else(|| {
        format!("模型供应商 `{chosen_provider_id}` 未在 handler.toml 中配置。")
    })?;

    let is_local = provider.is_local.unwrap_or(false) || is_loopback_url(&provider.base_url);
    if state.gateway.is_egress_blocked() && !is_local {
        return Err(format!(
            "当前已开启「断网锁」，已拦截对云端供应商 `{chosen_provider_id}` ({}) 的出站请求。请切换为本地/回环模型或关闭断网锁。",
            provider.base_url
        ));
    }

    let eff_ref = provider.effective_key_ref();
    let api_key = if eff_ref.is_empty() {
        provider.api_key.clone()
    } else if is_local && eff_ref == "local-no-key" {
        "local-no-key".to_string()
    } else {
        match resolve_secret_ref(eff_ref, state.gateway.secrets.as_ref()) {
            Ok(val) if !val.trim().is_empty() => val,
            _ if !provider.api_key.trim().is_empty() => provider.api_key.clone(),
            _ if is_local => "local-no-key".to_string(),
            Err(e) => {
                return Err(format!(
                    "无法解析供应商 `{chosen_provider_id}` 的密钥（{}）：{e}。请在「设置 → 模型与网关」填写并保存 API Key。",
                    eff_ref
                ));
            }
            Ok(_) => {
                return Err(format!(
                    "供应商 `{chosen_provider_id}` 的密钥为空，请在「设置 → 模型与网关」中填入 API Key。"
                ));
            }
        }
    };

    Ok(ResolvedLlmTarget {
        provider_id: chosen_provider_id,
        base_url: provider.base_url.trim_end_matches('/').to_string(),
        api_key,
        model: chosen_model,
        is_local,
        max_output_tokens: None,
        route_group: resolved_route_group,
    })
}

fn is_mcp_server_mounted(mounted: &[String], aliases: &[&str]) -> bool {
    mounted.iter().any(|m| {
        let norm = m.trim().to_ascii_lowercase().replace('_', "-");
        aliases.iter().any(|a| norm == *a)
    })
}

pub(crate) fn build_runtime_tools_schema(state: &DesktopState) -> Vec<Value> {
    // v0.6.8 progressive disclosure default: keep core tool schemas lean; expand heavy MCP tool
    // schemas strictly on demand via `/mcp <name>` or `mcp_discover_tools` -> `mcp_call_server`.
    build_runtime_tools_schema_for_session(state, &[])
}

pub(crate) fn build_runtime_tools_schema_for_session(
    state: &DesktopState,
    mounted_mcps: &[String],
) -> Vec<Value> {
    use handler_mcp::BuiltinMcpServer;
    let mut tools = Vec::new();

    // v0.6.8 progressive MCP loading: only inject full first-class MCP server tool schemas when
    // explicitly mounted via `/mcp <name>` so default turns never pay schema bloat tokens.
    if is_mcp_server_mounted(mounted_mcps, &["kali-mcp", "kali"]) {
        for info in state.kali_server.list_tools() {
            tools.push(json!({
                "type": "function",
                "function": {
                    "name": format!("mcp__kali_mcp__{}", info.name),
                    "description": format!("[MCP·已挂载] [kali-mcp] {}", info.description),
                    "parameters": info.input_schema,
                }
            }));
        }
    }

    if is_mcp_server_mounted(mounted_mcps, &["cyberchef-mcp", "cyberchef"]) {
        for info in state.cyberchef_server.list_tools() {
            tools.push(json!({
                "type": "function",
                "function": {
                    "name": info.name,
                    "description": format!("[MCP·已挂载] [cyberchef-mcp] {}", info.description),
                    "parameters": info.input_schema,
                }
            }));
        }
    }

    if is_mcp_server_mounted(mounted_mcps, &["cve", "cve-mcp"]) {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "cve_search_latest",
                "description": "[MCP·已挂载] [cve-mcp] 五源实时联邦检索组件最新 CVE/PoC（cvelistV5 + OSV + GHSA + KEV/EPSS + NVD 2.0）。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "product": { "type": "string", "description": "产品或框架名（如 Spring Boot, Nginx, Ollama, Fastjson）" },
                        "version": { "type": "string", "description": "可选精确版本号（如 2.7.18）" },
                        "days": { "type": "integer", "default": 90 },
                        "force_refresh": { "type": "boolean", "default": false }
                    },
                    "required": ["product"]
                }
            }
        }));
    }

    if is_mcp_server_mounted(mounted_mcps, &["osint-mcp-server", "osint"]) {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "osint_recon",
                "description": "[MCP·已挂载] [osint-mcp-server] 被动子域名枚举(crt.sh)、RDAP/WHOIS、DNS 解析与 HTTP 安全头指纹侦察。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "target": { "type": "string", "description": "目标 URL 或域名" },
                        "mode": { "type": "string", "enum": ["http_fingerprint", "subdomains", "rdap", "dns", "robots"], "default": "http_fingerprint" }
                    },
                    "required": ["target"]
                }
            }
        }));
    }

    if is_mcp_server_mounted(mounted_mcps, &["aig-mcp-scan", "aig"]) {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "aig_audit",
                "description": "[MCP·已挂载] [aig-mcp-scan] AI 基础设施端口指纹、SKILL.md 意图一致性审计、MCP 配置投毒检测与提示词注入扫描。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "mode": { "type": "string", "enum": ["ai_infra", "skill_md", "mcp_config", "prompt_injection", "secrets"], "default": "ai_infra" },
                        "target": { "type": "string", "description": "目标主机/文件路径/待检文本" }
                    },
                    "required": ["target"]
                }
            }
        }));
    }

    if is_mcp_server_mounted(mounted_mcps, &["semgrep-mcp", "semgrep"]) {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "semgrep_scan",
                "description": "[MCP·已挂载] [semgrep-mcp] 本地极速白盒 SAST 安全规则扫描（支持目录路径或代码片段，内置 OWASP Top 10 规则）。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "待扫描本地文件或目录路径" },
                        "code": { "type": "string", "description": "可选：直接扫描源码片段" },
                        "language": { "type": "string", "description": "代码语言（如 python, java, javascript, go, php）" }
                    }
                }
            }
        }));
    }

    // Include ALL enabled MCP servers from `mcp_servers_v2` (both builtin Rust & external stdio/Docker/SSE)
    // plus any legacy `handler.toml` entries so every configured MCP is reachable via `mcp_call_server`.
    let mut mcp_entries: Vec<String> = Vec::new();
    let mut seen_mcp_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    for srv in state.load_mcp_v2_servers() {
        if !srv.enabled {
            continue;
        }
        let low_id = srv.id.to_ascii_lowercase();
        seen_mcp_ids.insert(low_id.clone());
        seen_mcp_ids.insert(srv.name.to_ascii_lowercase());
        if matches!(low_id.as_str(), "cve" | "kb" | "docker" | "kali-mcp" | "cyberchef-mcp") {
            // Already exposed as direct first-class schemas, still callable via mcp_call_server too.
            continue;
        }
        let cnt = if !srv.last_tools.is_empty() {
            srv.last_tools.len()
        } else {
            srv.last_tool_count.max(0) as usize
        };
        if cnt > 0 {
            let preview: Vec<&str> = srv.last_tools.iter().take(3).map(String::as_str).collect();
            if preview.is_empty() {
                mcp_entries.push(format!("{}({}t)", srv.id, cnt));
            } else {
                mcp_entries.push(format!("{}({}t: {})", srv.id, cnt, preview.join("/")));
            }
        } else {
            mcp_entries.push(srv.id);
        }
    }
    for m in &crate::state::lock_or_recover(&state.config).mcp_servers {
        let low = m.name.to_ascii_lowercase();
        if m.transport != "builtin_rust"
            && !matches!(low.as_str(), "cyberchef" | "kali_mcp" | "cve" | "kb" | "docker")
            && !seen_mcp_ids.contains(&low)
        {
            mcp_entries.push(m.name.clone());
        }
    }
    // MCP-Zero on-demand tool discovery across all enabled MCP servers (respecting PermissionCeiling).
    tools.push(json!({
        "type": "function",
        "function": {
            "name": "mcp_discover_tools",
            "description": "MCP-Zero on-demand discovery across enabled Handler MCP servers. Pass `query` and optional `server_hint`; returns concise tool names, purpose, and required params (respects PermissionCeiling).",
            "parameters": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Capability keyword (e.g. 'sqli', 'jwt', 'binary', 'cve', 'semgrep')." },
                    "server_hint": { "type": "string", "description": "Optional MCP server id filter (e.g. 'kali-mcp', 'yakit-mcp', 'aig-mcp-scan')." }
                },
                "required": ["query"]
            }
        }
    }));

    if !mcp_entries.is_empty() {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "mcp_call_server",
                "description": format!(
                    "[MCP·全量路由] Call ANY enabled Handler MCP server: [{}]. Use action='list_tools' or action='call_tool' with tool_name and arguments.",
                    mcp_entries.join(", ")
                ),
                "parameters": {
                    "type": "object",
                    "properties": {
                        "server_name": { "type": "string", "description": "Enabled MCP server id or name (e.g. kali-mcp, tscanplus-mcp, yakit-mcp, burp-mcp, re-mcp, rea-mcp, jadx-mcp, trivy-mcp, semgrep-mcp, aig-mcp-scan, osint-mcp-server, cloud-audit-mcp, memory-mcp)." },
                        "action": { "type": "string", "enum": ["list_tools", "call_tool"] },
                        "tool_name": { "type": "string", "description": "Tool name when action='call_tool'." },
                        "arguments": { "type": "object", "description": "JSON arguments object for the MCP tool." }
                    },
                    "required": ["server_name", "action"]
                }
            }
        }));
    }

    tools.extend(openai_tools_schema());
    tools
}

pub(crate) fn openai_tools_schema() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "run_shell",
                "description": "Primary shell executor on the active execution host (WSL2 Kali bash / PowerShell / SSH) inside the conversation workspace. Prefer `code_mode` (`h.http` / `h.src`) for batch probing (>2 requests), dedicated MCP tools (`kali_*`, `cyberchef_*`, `cve_*`, `kb_*`, `mcp_call_server`) for structured security ops, and file tools (`Read`/`Write`/`Edit`/`Glob`/`Grep`) for workspace files. For long scans >20s (ffuf/dirsearch/nmap/nuclei), prefer `start_background_task`.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "command": {
                            "type": "string",
                            "description": "Shell command to run inside the workspace or target host."
                        },
                        "host_id": {
                            "type": "string",
                            "description": "Optional target host ID or SSH alias (e.g. wsl_kali, host_local, or ssh_vps) to override the default execution host."
                        },
                        "timeout_secs": {
                            "type": "integer",
                            "description": "Optional timeout in seconds (default 120, max 600) for slow probes or exploit scripts."
                        }
                    },
                    "required": ["command"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "start_background_task",
                "description": "Start a non-blocking background shell task scoped to the current conversation (you can launch multiple concurrent background tasks such as ffuf/dirsearch/nmap/sqlmap/scripts). Returns task_id and log_path immediately; poll with check_background_task or stop with stop_background_task.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "command": { "type": "string", "description": "Shell command to execute asynchronously in the background." },
                        "title": { "type": "string", "description": "Short human-readable task title (<= 48 chars)." },
                        "host_id": { "type": "string", "description": "Optional host override (default: active conversation host)." },
                        "timeout_secs": { "type": "integer", "description": "Optional timeout in seconds (default 300, max 1800)." }
                    },
                    "required": ["command"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "check_background_task",
                "description": "Check status and latest output of a specific background task (by task_id) or list all background tasks in the current conversation when task_id is omitted.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "task_id": { "type": "string", "description": "Optional background task ID; omit to list all background tasks in this conversation." }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "stop_background_task",
                "description": "Stop a running background task in the current conversation by task_id.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "task_id": { "type": "string", "description": "Background task ID to stop." }
                    },
                    "required": ["task_id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "read_file",
                "description": "Read text/code files AND rich documents (.pdf, .docx, .xlsx, .pptx, .odt, .rtf, .doc, UTF-16/GB18030) from the workspace or host path with automatic text extraction.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {
                            "type": "string",
                            "description": "Relative path within workspace or absolute/Linux path."
                        },
                        "start_line": { "type": "integer" },
                        "end_line": { "type": "integer" }
                    },
                    "required": ["path"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "write_file",
                "description": "Create or overwrite a file in the active conversation workspace directory.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "content": { "type": "string" }
                    },
                    "required": ["path", "content"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "list_dir",
                "description": "List files and subdirectories in the workspace directory (or a subdirectory).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "record_wp_step",
                "description": "Record a CTF Writeup-style milestone node in the Research Graph whenever a key clue, vulnerability discovery, exploit script, pivot, or confirmed flag is achieved.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "stage": {
                            "type": "string",
                            "enum": ["recon", "analysis", "exploit", "pivot", "confirmed"]
                        },
                        "title": {
                            "type": "string",
                            "description": "Concise WP step heading (<= 60 chars)"
                        },
                        "summary": {
                            "type": "string",
                            "description": "Key finding, payload, or grounded conclusion"
                        },
                        "branch_from_parent": {
                            "type": "boolean"
                        }
                    },
                    "required": ["stage", "title", "summary"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "canvas_upsert_node",
                "description": "Create or update a free-form reasoning node on the shared Research Graph canvas (supports local call graphs, dual symbol names, dual-track pseudocode/cleaned/asm code, and extracted data).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "node_id": { "type": "string", "description": "Optional existing node_id to update in place." },
                        "title": { "type": "string", "description": "Short readable card headline." },
                        "summary": { "type": "string", "description": "Concise human-readable takeaway or observation." },
                        "kind": { "type": "string", "enum": ["entity", "data", "analysis", "group", "finding", "capability"] },
                        "parent_ids": { "type": "array", "items": { "type": "string" }, "description": "Optional parent node IDs to connect from." },
                        "edge_label": { "type": "string", "description": "Semantic edge label (e.g. 'calls', 'extracts', 'decrypts', 'leads_to', 'verifies', 'refutes')." },
                        "group_id": { "type": "string", "description": "Optional macro group node ID this node belongs to." },
                        "original_name": { "type": "string", "description": "Original symbol name (e.g. sub_4015A0)." },
                        "semantic_name": { "type": "string", "description": "Human-meaningful semantic name (e.g. rc4_crypt)." },
                        "address": { "type": "string", "description": "Address or location anchor (e.g. 0x4015a0)." },
                        "raw_pseudocode": { "type": "string", "description": "Verbatim decompiler pseudocode for verification." },
                        "cleaned_code": { "type": "string", "description": "Annotated/cleaned readable code for fast human review." },
                        "raw_asm": { "type": "string", "description": "Relevant disassembly snippet when needed." },
                        "extracted_data": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "label": { "type": "string" },
                                    "value": { "type": "string" },
                                    "note": { "type": "string" }
                                },
                                "required": ["label", "value"]
                            }
                        },
                        "evidence_path": { "type": "string", "description": "Optional workspace evidence artifact path." }
                    },
                    "required": ["title", "summary"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "canvas_group_nodes",
                "description": "Converge a cluster of related canvas nodes (e.g. local call subgraph + extracted constants) into one collapsible macro group node.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "group_id": { "type": "string", "description": "Optional existing group node_id to update." },
                        "title": { "type": "string", "description": "Macro group headline." },
                        "summary": { "type": "string", "description": "Plain-language summary of what this logical cluster does." },
                        "member_ids": { "type": "array", "items": { "type": "string" }, "description": "Child node IDs to fold into this macro group." },
                        "parent_ids": { "type": "array", "items": { "type": "string" }, "description": "Optional upstream parent node IDs for the macro group." },
                        "collapsed_default": { "type": "boolean", "description": "Whether to show collapsed by default (default true)." }
                    },
                    "required": ["title", "summary", "member_ids"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "Read",
                "description": "Read a file inside the workspace or host path with line numbers (preferred over shell cat/head/tail).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "file_path": { "type": "string" },
                        "path": { "type": "string" },
                        "offset": { "type": "integer" },
                        "limit": { "type": "integer" },
                        "description": { "type": "string" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "Write",
                "description": "Create or overwrite a file cleanly (preferred over shell echo/cat redirection).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "file_path": { "type": "string" },
                        "path": { "type": "string" },
                        "content": { "type": "string" },
                        "description": { "type": "string" }
                    },
                    "required": ["content"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "Edit",
                "description": "Perform an exact search-and-replace edit in a file (preferred over sed/python one-liners).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "file_path": {
                            "type": "string",
                            "description": "Path to the target file to edit (relative to workspace or absolute)."
                        },
                        "path": { "type": "string" },
                        "old_string": { "type": "string" },
                        "new_string": { "type": "string" },
                        "replace_all": { "type": "boolean" },
                        "description": { "type": "string" }
                    },
                    "required": ["file_path", "old_string", "new_string"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "Glob",
                "description": "Find files matching a filename/extension glob pattern (e.g. **/*.rs, *.py) inside workspace.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "pattern": { "type": "string" },
                        "path": { "type": "string" },
                        "description": { "type": "string" }
                    },
                    "required": ["pattern"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "Grep",
                "description": "Search file contents with regex or literal substring across the workspace (preferred over raw grep/rg in shell).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "pattern": { "type": "string" },
                        "path": { "type": "string" },
                        "case_insensitive": { "type": "boolean" },
                        "description": { "type": "string" }
                    },
                    "required": ["pattern"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "deliver_files",
                "description": "Register final deliverable/report/evidence file paths generated during the task.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "files": { "type": "array", "items": { "type": "string" } },
                        "summary": { "type": "string" }
                    },
                    "required": ["files"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "AskUserQuestion",
                "description": "Ask the user for clarification or confirmation when target scope/intent is genuinely ambiguous.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "question": { "type": "string" },
                        "options": { "type": "array", "items": { "type": "string" } }
                    },
                    "required": ["question"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "Skill",
                "description": "Load the full SKILL.md methodology, tool recipes, & scripts of an installed Handler skill by its exact slug from the Installed Skills Catalog in the system prompt.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "slug": { "type": "string" }
                    },
                    "required": ["slug"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "kb_search",
                "description": "Search the built-in Rust Knowledge Base (FTS5 + cybersecurity synonyms). Prefer short keywords and optionally filter by category (e.g. '01-Web', '02-Pwn', '03-Reverse', '07-Mobile').",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "category": { "type": "string" },
                        "limit": { "type": "integer" }
                    },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "kb_read",
                "description": "Read a Knowledge Base entry by relative path.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" }
                    },
                    "required": ["path"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "kb_create",
                "description": "Create a persistent Knowledge Base Markdown note in one of the 13 domain categories.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "category": { "type": "string" },
                        "title": { "type": "string" },
                        "tags": { "type": "array", "items": { "type": "string" } },
                        "content": { "type": "string" }
                    },
                    "required": ["category", "title", "content"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "memory_search",
                "description": "Search Handler Multi-Agent Shared Memory (FTS5 + 2-hop [[wikilink]] spreading).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "scope": { "type": "string", "enum": ["everywhere", "project", "agent"] },
                        "kind": { "type": "string", "enum": ["user", "feedback", "project", "reference", "finding"] },
                        "limit": { "type": "integer" }
                    },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "memory_read",
                "description": "Read a Shared Memory note by slug (returns Unknown if missing or corrupt).",
                "parameters": {
                    "type": "object",
                    "properties": { "slug": { "type": "string" } },
                    "required": ["slug"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "memory_write",
                "description": "Write an atomic Shared Memory note with explicit `kind` and `scope`. Use `scope='project'` for project-shared facts/assets/findings/session reports, `scope='agent'` for standalone/private notes, and `scope='everywhere'` for cross-project preferences/lessons. Findings targeting project/everywhere require Confirmed + non-empty evidence_path.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "slug": { "type": "string" },
                        "scope": { "type": "string", "enum": ["everywhere", "project", "agent"] },
                        "kind": { "type": "string", "enum": ["session_report", "global_asset", "lesson_learned", "project", "finding", "reference", "feedback", "user"] },
                        "title": { "type": "string" },
                        "body": { "type": "string" },
                        "tags": { "type": "array", "items": { "type": "string" } },
                        "verdict": { "type": "string", "enum": ["Confirmed", "Draft"] },
                        "evidence_path": { "type": "string" },
                        "pinned": { "type": "boolean" }
                    },
                    "required": ["scope", "kind", "title", "body"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "memory_link",
                "description": "Link two Shared Memory notes bidirectionally via [[slug]].",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "from_slug": { "type": "string" },
                        "to_slug": { "type": "string" }
                    },
                    "required": ["from_slug", "to_slug"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "kb_list_tree",
                "description": "Browse the real folder tree of the local Knowledge Base (respecting .kbignore).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "rel_dir": { "type": "string" },
                        "depth": { "type": "integer" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "container_run",
                "description": "Run a fast command inside a Docker tool slot (java8/java/pwn/forensics/iot/sage/deno/python) or any local image. Automatically mirrors the active conversation workspace (including WSL & non-ASCII paths) into `/work` and syncs artifacts back; reuses warm session containers when active.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "slot": { "type": "string", "description": "Tool slot (java8/java/pwn/forensics/iot/sage/deno/python) or local Docker image tag" },
                        "cmd": { "type": "array", "items": { "type": "string" }, "description": "Command argv array, e.g. [\"bash\", \"-lc\", \"javac /work/Stage1.java && java -cp /work Stage1\"]" },
                        "workdir": { "type": "string" },
                        "network": { "type": "string", "enum": ["none", "bridge", "host"] },
                        "timeout_secs": { "type": "integer" }
                    },
                    "required": ["slot", "cmd"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "container_session_start",
                "description": "Start a persistent Docker debugging/solving session container mounted at /work.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "slot": { "type": "string" },
                        "workdir": { "type": "string" },
                        "network": { "type": "string", "enum": ["none", "bridge", "host"] }
                    },
                    "required": ["slot"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "container_session_exec",
                "description": "Execute an argv array command inside an active Docker session container.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "session_id": { "type": "string" },
                        "cmd": { "type": "array", "items": { "type": "string" } },
                        "timeout_secs": { "type": "integer" }
                    },
                    "required": ["session_id", "cmd"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "container_session_stop",
                "description": "Stop and remove an active Docker session container.",
                "parameters": {
                    "type": "object",
                    "properties": { "session_id": { "type": "string" } },
                    "required": ["session_id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "cve_lookup",
                "description": "Lookup a single CVE record from NVD v2 with 24h local SQLite cache & offline fallback.",
                "parameters": {
                    "type": "object",
                    "properties": { "cve_id": { "type": "string" } },
                    "required": ["cve_id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "cve_search",
                "description": "Search CVEs by product/component/version keyword and optional severity (LOW/MEDIUM/HIGH/CRITICAL).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "keyword": { "type": "string" },
                        "severity": { "type": "string" },
                        "limit": { "type": "integer" }
                    },
                    "required": ["keyword"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "cve_enrich",
                "description": "Enrich a CVE in parallel with NVD + FIRST EPSS + CISA KEV + GitHub PoC/Nuclei hints + MITRE ATT&CK mapping.",
                "parameters": {
                    "type": "object",
                    "properties": { "cve_id": { "type": "string" } },
                    "required": ["cve_id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "cve_prioritize",
                "description": "Prioritize a list of CVEs by CVSS * EPSS * KEV(2x) * Exploit(1.5x).",
                "parameters": {
                    "type": "object",
                    "properties": { "cve_ids": { "type": "array", "items": { "type": "string" } } },
                    "required": ["cve_ids"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "osv_batch",
                "description": "Batch check dependency packages against OSV.dev.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "packages": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "name": { "type": "string" },
                                    "ecosystem": { "type": "string" },
                                    "version": { "type": "string" }
                                },
                                "required": ["name"]
                            }
                        }
                    },
                    "required": ["packages"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "cve_trending",
                "description": "List recent actively exploited vulnerabilities from CISA KEV.",
                "parameters": {
                    "type": "object",
                    "properties": { "limit": { "type": "integer" } }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "cvss_parse",
                "description": "Offline parse CVSS v3.1 / v4.0 vector string and compute base score & severity.",
                "parameters": {
                    "type": "object",
                    "properties": { "vector": { "type": "string" } },
                    "required": ["vector"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "cve_to_attack",
                "description": "Offline map CWE IDs to MITRE ATT&CK tactics & techniques.",
                "parameters": {
                    "type": "object",
                    "properties": { "cwes": { "type": "array", "items": { "type": "string" } } },
                    "required": ["cwes"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "cve_save_to_kb",
                "description": "Archive an enriched CVE intelligence report directly into the local Knowledge Base.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "cve_id": { "type": "string" },
                        "category": { "type": "string" },
                        "notes": { "type": "string" }
                    },
                    "required": ["cve_id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "report_capability",
                "description": "Report an unlocked offensive capability (credential/token, arbitrary file read/write, sensitive endpoint, leaked secret/key/algorithm, or RCE shell) with its real disk evidence_path to light up the Capabilities Backpack and causal TDG attack graph.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "kind": { "type": "string", "enum": ["credential", "file_read", "file_write", "endpoint", "secret", "rce"] },
                        "label": { "type": "string", "description": "Short capability label, e.g. 'admin:123456' or '/download 任意文件读'" },
                        "detail": { "type": "string", "description": "Brief factual explanation of how this capability was obtained" },
                        "evidence_path": { "type": "string", "description": "Relative path to saved proof under artifacts/" }
                    },
                    "required": ["kind", "label", "evidence_path"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "report_finding",
                "description": "Submit a verified vulnerability or captured Flag to Track-A JEV verification with real disk evidence_path to record a Confirmed/Verify Finding node in the TDG causal graph and automatically sync it to the Project Master Asset Graph (全局态势图).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "title": { "type": "string" },
                        "summary": { "type": "string" },
                        "severity": { "type": "string", "enum": ["critical", "high", "medium", "low", "info"] },
                        "evidence_path": { "type": "string" },
                        "target_url": { "type": "string", "description": "Optional target URL/host/endpoint affected by this finding so it links directly to the Master Asset Graph" },
                        "requires_capability_ids": { "type": "array", "items": { "type": "string" } }
                    },
                    "required": ["title", "summary", "evidence_path"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "code_mode",
                "description": "Execute a short Python script inside the persistent warm L1 Code Mode worker (<2ms startup) with preloaded `h` SDK (`h.http`, `h.src`, `h.re`, `h.mcp`, `h.blackboard`). Prefer `code_mode` to collapse >2 requests, passive asset discovery (`h.src.passive_recon`), SPA/JS route harvesting (`h.src.harvest_js`), zero-request proxy identity diff (`h.src.diff_identity`), greybox source route extraction (`h.src.extract_source_surface`), or response differential analysis into ONE high-SNR turn.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "code": { "type": "string", "description": "Python script to execute (`h` is pre-imported). Print only high-SNR filtered results." },
                        "timeout_secs": { "type": "integer", "description": "Optional timeout in seconds (default 45, max 180)." }
                    },
                    "required": ["code"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "src_frontier_next",
                "description": "Query the 4D SRC Coverage Frontier (`surface x risk_area x vector x actor`) for the Top-N highest-priority queued or degraded cells plus project coverage stats. Use in SRC mode to prevent blind re-testing and guarantee systematic authorized coverage.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "limit": { "type": "integer", "description": "Number of top frontier cells to return (default 8, max 50)." },
                        "risk_area": { "type": "string", "description": "Optional filter: authz | input_validation | business_logic | ssrf | info_leak | upload | cache | graphql | cloud" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "src_frontier_record",
                "description": "Batch-enqueue or update 4D SRC Coverage Frontier cells (`surface_key`, `risk_area`, `vector`, `actor`, `status`: queued|testing|verified_vuln|clean|blocked_waf|degraded_err|ignored). Enforces Scanner-Failure Discipline (`degraded_err` never marked `clean`) and `DUP_BETTER` evidence upgrades.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "surface_key": { "type": "string" },
                        "risk_area": { "type": "string" },
                        "vector": { "type": "string" },
                        "actor": { "type": "string" },
                        "status": { "type": "string", "enum": ["queued", "testing", "verified_vuln", "clean", "blocked_waf", "degraded_err", "ignored"] },
                        "priority_score": { "type": "number" },
                        "evidence_ref": { "type": "string" },
                        "notes": { "type": "string" },
                        "cells": {
                            "type": "array",
                            "description": "Optional batch array of cell objects to upsert in one call.",
                            "items": { "type": "object" }
                        }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "report_asset",
                "description": "Upload one or more discovered assets (root_domain, subdomain, site, service, endpoint, parameter, fingerprint, credential_ref) into the Project Master Asset Graph (全局态势图), automatically linked to the active Motivation Graph node and mirrored to assets/inventory.json & memory/global_assets.md.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "asset_type": { "type": "string", "enum": ["root_domain", "subdomain", "site", "service", "endpoint", "parameter", "fingerprint", "credential_ref"] },
                        "display_name": { "type": "string", "description": "Canonical host, URL, endpoint path, service, or fingerprint value" },
                        "secondary": { "type": "string", "description": "Optional secondary key (e.g. HTTP method for endpoint, port for service)" },
                        "parent_key": { "type": "string", "description": "Optional parent canonical key or host URL" },
                        "test_status": { "type": "string", "enum": ["untested", "in_progress", "tested", "out_of_scope"] },
                        "metadata_json": { "type": "string", "description": "Optional JSON object string with tech stack, status code, or notes" },
                        "relation": { "type": "string", "enum": ["discovered", "tested"] },
                        "assets": {
                            "type": "array",
                            "description": "Optional batch list of asset objects to upload in one call",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "asset_type": { "type": "string" },
                                    "display_name": { "type": "string" },
                                    "secondary": { "type": "string" },
                                    "parent_key": { "type": "string" },
                                    "test_status": { "type": "string" },
                                    "metadata_json": { "type": "string" }
                                },
                                "required": ["asset_type", "display_name"]
                            }
                        }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "hacker_browser_get_cookies",
                "description": "Retrieve live cookies (including HttpOnly & Secure session cookies) and a ready-to-use `Cookie` header from Handler's built-in Hacker Browser for an authorized target URL/domain where the user has logged in.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "description": "Optional target URL (e.g. https://target.example.com). Defaults to the current URL open in the built-in Hacker Browser." }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "hacker_browser_navigate",
                "description": "Navigate Handler's built-in Hacker Browser (routed through its persistent proxy) to an authorized in-scope URL so the user can inspect or authenticate.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "description": "Authorized target URL (http:// or https://)" }
                    },
                    "required": ["url"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "hacker_browser_traffic",
                "description": "List recent HTTP/HTTPS requests captured by Handler's built-in Hacker Browser persistent proxy (hosts, methods, Cookie/Authorization header presence).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "limit": { "type": "integer", "description": "Maximum number of recent proxy entries to return (default 40, max 200)." }
                    }
                }
            }
        }),
    ]
}

pub(crate) fn build_compact_skill_catalog_summary(state: &DesktopState) -> String {
    use std::collections::{BTreeMap, HashSet};

    let hidden_slugs = state.load_hidden_skill_slugs();
    let mut grouped: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut seen_slugs: HashSet<String> = HashSet::new();

    for item in state.list_builtin_skill_catalog() {
        if !item.installed || !item.enabled {
            continue;
        }
        let norm = handler_core::normalize_skill_slug(&item.slug);
        if hidden_slugs.contains(&norm) || !seen_slugs.insert(norm) {
            continue;
        }
        grouped.entry(item.category).or_default().push(item.slug);
    }

    if let Ok(entries) = fs::read_dir(&state.user_skills_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.join("SKILL.md").is_file() {
                continue;
            }
            if let Some(slug) = path.file_name().and_then(|n| n.to_str()) {
                let norm = handler_core::normalize_skill_slug(slug);
                if hidden_slugs.contains(&norm) || !seen_slugs.insert(norm) {
                    continue;
                }
                grouped
                    .entry("user-custom".to_string())
                    .or_default()
                    .push(slug.to_string());
            }
        }
    }

    if grouped.is_empty() {
        return String::new();
    }

    let priority = [
        "binary-re",
        "binary-pwn",
        "web-api",
        "mobile-iot",
        "code-audit",
        "crypto-web3",
        "forensics-ir",
        "cloud-native",
        "internal-ad",
        "ai-security",
        "src-bounty",
        "meta-orchestration",
        "ctf",
        "red-blue",
        "general-dev",
        "user-custom",
    ];

    let mut lines = Vec::new();
    for cat in priority {
        if let Some(mut slugs) = grouped.remove(cat) {
            if slugs.is_empty() {
                continue;
            }
            slugs.sort();
            let joined = slugs
                .iter()
                .map(|s| format!("`{s}`"))
                .collect::<Vec<_>>()
                .join(", ");
            lines.push(format!("- **{cat}** ({}): {joined}", slugs.len()));
        }
    }
    for (cat, mut slugs) in grouped {
        if slugs.is_empty() {
            continue;
        }
        slugs.sort();
        let joined = slugs
            .iter()
            .map(|s| format!("`{s}`"))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!("- **{cat}** ({}): {joined}", slugs.len()));
    }

    lines.join("\n")
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_agent_system_prompt(
    state: &DesktopState,
    ws: &Workspace,
    host_env: &str,
    wsl_distro: &str,
    exec_mode: ExecutionMode,
    core_state: &CoreStateBlock,
    prompt_profile: PromptProfile,
    goal_auto_active: bool,
    goal_text: &str,
    plan_first: bool,
) -> String {
    let role = match exec_mode {
        ExecutionMode::Fast => PromptRole::Quick,
        ExecutionMode::Solo => PromptRole::SoloOperator,
        ExecutionMode::MasterWorker => PromptRole::Coordinator,
        ExecutionMode::Swarm => PromptRole::ClusterOrchestrator,
    };

    let role_template = load_role_prompt_template(&state.prompts_dir, role, prompt_profile)
        .or_else(|_| fs::read_to_string(state.prompts_dir.join("master_system.md")))
        .unwrap_or_else(|_| crate::state::EMBEDDED_MASTER_SYSTEM_PROMPT.to_string());

    let policy_redlines = {
        let p = ws.policy_json_path();
        if p.is_file() {
            ScoringPolicy::load_from_path(&p)
                .ok()
                .map(|pol| pol.build_redline_summary(150))
                .filter(|s| !s.trim().is_empty())
        } else {
            None
        }
    };

    let active_work_dir = ws.task_work_dir(&core_state.run_id);
    let is_wsl_exec = crate::hosts::is_wsl_host_id(host_env);
    let ws_display = if is_wsl_exec {
        crate::hosts::native_host_path_for_host(&active_work_dir, host_env)
    } else {
        active_work_dir.display().to_string()
    };
    let wsl_path_hint = if cfg!(windows) {
        win_to_wsl_path(&active_work_dir.display().to_string())
            .unwrap_or_else(|_| ws_display.clone())
    } else {
        ws_display.clone()
    };

    let hosts_disk = crate::hosts::load_hosts_disk_state(&state.handler_home());
    let ssh_summary = if hosts_disk.ssh_hosts.is_empty() {
        "None configured".to_string()
    } else {
        hosts_disk
            .ssh_hosts
            .iter()
            .map(|h| {
                format!(
                    "`{}` ({}@{}:{}, notes: {})",
                    h.id,
                    h.username,
                    h.host,
                    h.port,
                    if h.notes.trim().is_empty() {
                        "-"
                    } else {
                        h.notes.trim()
                    }
                )
            })
            .collect::<Vec<_>>()
            .join("; ")
    };

    let mut project_instructions_parts: Vec<String> = Vec::new();
    let dot_agent_goal = fs::read_to_string(ws.root().join(".agent").join("goal.md")).unwrap_or_default();
    let agents_md = fs::read_to_string(ws.agents_md_path())
        .or_else(|_| fs::read_to_string(ws.root().join("AGENTS.md")))
        .unwrap_or_default();
    if !dot_agent_goal.trim().is_empty() {
        project_instructions_parts.push(dot_agent_goal.trim().to_string());
    }
    if !agents_md.trim().is_empty() && agents_md.trim() != dot_agent_goal.trim() {
        project_instructions_parts.push(agents_md.trim().to_string());
    }
    let agents_md = project_instructions_parts.join("\n\n");
    let memory_digest = if ws.config().is_standalone {
        state
            .shared_memory
            .build_agent_digest(Some(&format!("standalone:{}", core_state.run_id)), Some("main"), 1200)
            .unwrap_or_default()
    } else if ws.config().project_mode == ProjectMode::Ctf {
        // v0.7.1: CTF mode disables global_assets.md recall to prevent dynamic target IP cross-contamination
        state
            .shared_memory
            .build_project_startup_digest_ctf(
                Some(&ws.config().project_slug),
                Some("main"),
                1200,
            )
            .unwrap_or_default()
    } else {
        state
            .shared_memory
            .build_project_startup_digest(
                Some(&ws.config().project_slug),
                Some(ws.root()),
                Some("main"),
                1200,
            )
            .unwrap_or_default()
    };

    let available_tools: Vec<String> = crate::state::lock_or_recover(&state.cached_security_tools)
        .iter()
        .filter(|t| t.installed)
        .map(|t| t.name.clone())
        .take(36)
        .collect();

    let prompt_work_dir = if is_wsl_exec {
        wsl_path_hint.clone()
    } else {
        format!("{ws_display} (Linux/Kali path: {wsl_path_hint})")
    };

    let prefer_host_shell = ws.config().project_mode != ProjectMode::Ctf
        && !host_env.to_ascii_lowercase().contains("docker");

    let assembled = assemble_three_layer_prompt_with_profile(
        role,
        prompt_profile,
        &role_template,
        &DynamicPromptContext {
            host_label: format!("{host_env} (WSL Distro: {wsl_distro}; SSH: {ssh_summary})"),
            work_dir: prompt_work_dir.clone(),
            available_tools,
            project_instructions: agents_md,
            memory_digest,
            docker_workbench_summary: state.build_docker_prompt_summary_for_mode(
                &ws.config().project_slug,
                prefer_host_shell,
            ),
        },
        policy_redlines.as_deref(),
        &TurnReminderContext::default(),
    );

    let mut prompt = format!(
        "{}\n\n## Live Desktop Agent Runtime\n\
         - **Active Mode**: `{}` (Execution Mode: {:?} | Prompt Profile: `{}`)\n\
         - **Default Execution Host**: `{host_env}` (WSL Distro: `{wsl_distro}`)\n\
         - **Configured SSH Hosts**: {ssh_summary}\n\
         - **Conversation Workdir**: `{prompt_work_dir}`\n\
         - **Conversational Intelligence Rule**:\n\
           1. Respond naturally, thoughtfully, and accurately in the same language as the user (Chinese if the user writes Chinese).\n\
           2. For ordinary greetings or purely conceptual Q&A that need no target/file interaction, reply directly without calling tools.\n\
           3. Never fabricate command outputs, file contents, vulnerabilities, or flags. Only cite facts observed from real tool outputs.\n",
        assembled.full_system_prompt(),
        exec_mode.as_str(),
        exec_mode,
        prompt_profile.as_str()
    );
    if goal_auto_active {
        prompt.push_str(&format!(
            "\n## Goal 自主推进模式（已自动激活）\n\
             - **终极研究目标**：{}\n\
             - **退出判据**：仅在 JEV 确认达成目标、命中 ScopeGuard/policy.json 红线、触发 L3 疑似蜜罐熔断或用户手动停止时退出，严禁中途草率结束。\n",
            if goal_text.trim().is_empty() {
                "围绕当前靶标完成授权范围内的深度攻防排查与证据验证"
            } else {
                goal_text.trim()
            }
        ));
    }
    if plan_first {
        prompt.push_str(
            "\n## /plan 先行规划模式\n\
             - 本轮请先输出结构化分步攻防/排查计划（目标范围、关键假设、优先 MCP/探针顺序、红线边界），待用户确认后再执行侵入式探测。\n",
        );
    }

    if exec_mode != ExecutionMode::Fast {
        let enabled_v2 = state.load_mcp_v2_servers();
        let mcp_inventory_summary: Vec<String> = enabled_v2
            .iter()
            .filter(|m| m.enabled)
            .map(|m| {
                let cnt = if !m.last_tools.is_empty() {
                    m.last_tools.len()
                } else {
                    m.last_tool_count.max(0) as usize
                };
                let tag = mcp_server_capability_tag(&m.id, &m.notes);
                format!("`{}`({tag}, {cnt}t)", m.id)
            })
            .collect();
        let ready_tools_summary: Vec<String> = crate::state::lock_or_recover(&state.cached_security_tools)
            .iter()
            .filter(|t| t.installed)
            .take(28)
            .map(|t| t.binary.clone())
            .collect();
        let (docker_ok, docker_ver, _) = state.docker_engine.check_daemon();
        let docker_summary = if docker_ok {
            if prefer_host_shell {
                format!(
                    "Docker standby ({}) — isolated slots only (NEVER use container_run for Web/SRC recon; execute directly on active host `{host_env}` via run_shell / code_mode / MCPs)",
                    docker_ver.unwrap_or_else(|| "ready".to_string())
                )
            } else {
                format!(
                    "Docker ONLINE ({}) — available for isolated slots (java8/pwn/forensics/sage) when host lacks runtime",
                    docker_ver.unwrap_or_else(|| "ready".to_string())
                )
            }
        } else {
            "Docker offline (use WSL2 Kali / builtin Rust MCPs)".to_string()
        };
        let installed_cli_summary = if exec_mode == ExecutionMode::Swarm {
            let clis = list_available_external_cli_agents(state);
            if clis.is_empty() {
                "builtin specialists (`recon_scout`, `web_auditor`, `crypto_decoder`, `pwn_reverse`, `exploit_builder`, `forensics_observer`, `ai_security_auditor`)".to_string()
            } else {
                let list: Vec<String> = clis
                    .iter()
                    .map(|(id, label, env)| format!("`{id}` ({label} @ {env})"))
                    .collect();
                format!(
                    "**Cluster External CLIs**: [{}] + builtin specialists (`recon_scout`, `web_auditor`, `crypto_decoder`, `pwn_reverse`, `exploit_builder`, `forensics_observer`, `ai_security_auditor`)",
                    list.join(", ")
                )
            }
        } else {
            "builtin specialists ONLY (`recon_scout`, `web_auditor`, `crypto_decoder`, `pwn_reverse`, `exploit_builder`, `forensics_observer`, `ai_security_auditor`; external CLIs restricted to Cluster mode)".to_string()
        };
        let mode_orchestration_rule = match exec_mode {
            ExecutionMode::MasterWorker => {
                "  8. **Context-Rich Subagent Delegation (MasterWorker)**: You are the Commander. Keep your context lean & high-signal: run at most 1–2 parallel kickoff probes (`memory_search`/`kb_search` + quick recon + `report_asset`), then immediately fan out 2–3 built-in specialists (`spawn_agent` / `delegate_to_worker`: `recon_scout`/`web_auditor`/`crypto_decoder`/`pwn_reverse`/`exploit_builder`/`forensics_observer`/`ai_security_auditor`) whenever ≥2 surfaces, attack chains, or noisy scans appear. Every brief MUST carry discovered endpoints/versions/creds + priority MCP tools + verifiable `artifacts/` criteria. Default `fork_turns='none'`, reuse idle experts via `followup_task`, collect with `wait_agent`, and `interrupt_agent` on `[TargetBackpressure]` or loops. External CLIs are disabled in MasterWorker.\n"
            }
            ExecutionMode::Swarm => {
                "  8. **Parallel DAG & External CLI Orchestration (Cluster)**: After fast parallel kickoff + `report_asset`, immediately fan out independent lanes via `spawn_agent` / `spawn_agent_lane` (5 default, 8 max) across built-in specialists and external CLIs (`codex`/`claude`/`grok`/`cyberstrike`/`opencode`). Pass context-rich briefs (observed intel + priority MCPs + objective `artifacts/` proof criteria), default `fork_turns='none'`, prioritize multi-step attack chains, reuse idle agents via `followup_task`, steer via `send_message`, collect with `wait_agent`, and `interrupt_agent` on overload.\n"
            }
            _ => "",
        };
        prompt.push_str(&format!(
            "  4. **Autonomous Drive & Anti-Loop**: Never stop halfway after writing a script or spawning subagents—execute and drive to JEV-verified completion or surface exhaustion; never ask unnecessary permission inside authorized scope. After 2–3 identical dead ends, immediately pivot vector or query `kb_search`/`memory_search`.\n\
               5. **ReAct Micro-Narration**: Before each tool batch, write one crisp sentence in the user's language stating your hypothesis and what you are testing; emit 2–6 independent read-only probes/MCP calls in ONE turn.\n\
               6. **Runtime Arsenal (MCP-First High-Efficiency Routing)**:\n\
                  - **Enabled MCPs**: {}\n\
                  - **Docker**: {} | **Kali CLI**: [{}]\n\
                  - **Subagent Roster**: {}\n\
                  - **Tool Leverage**: Always call specialized MCPs BEFORE raw shell: `cyberchef_*` (decode/JWT), `cve_search_latest`/`cve_enrich` (immediately on any version banner), `osint_*`/`tscanplus-mcp`/`pd-recon-mcp`/`cyberspace-map-mcp`/`kali_web_fingerprint`/`kali_dir_fuzz` (recon/SRC), `kali_http_raw_replay`/`kali_sqli_three_gate`/`kali_jwt_cookie_audit`/`burp-mcp`/`caido-mcp`/`yakit-mcp` + built-in `hacker_browser_get_cookies`/`hacker_browser_navigate`/`hacker_browser_traffic` (web/auth cookies/proxy), `semgrep_scan`/`trivy-mcp`/`cloud-audit-mcp`/`aig_audit`/`kali_binary_triage`/`ghidra-mcp` (code/cloud/AI/RE), `memory_search`/`kb_search` (recall). For any enabled MCP not directly top-level, call `mcp_discover_tools` -> `mcp_call_server` with exact schema JSON args. Batch >3 HTTP/payload probes into ONE `scratch/` Python script; run >20s scans via `start_background_task`. Mount `Skill` playbooks strictly on demand.\n\
               7. **Intel Sync & Grounded Hygiene**: Immediately log every discovered domain/URL/API/tech/service with `report_asset` to sync the Master Asset Graph; actively connect findings into attack chains; check L2 Capabilities Backpack & Workspace Index before re-reading files; call `report_capability`/`report_finding` once per verified item with real `artifacts/` evidence (bare HTTP 200 is not proof).\n{}{}",
            if mcp_inventory_summary.is_empty() {
                "builtin MCPs".to_string()
            } else {
                mcp_inventory_summary.join(", ")
            },
            docker_summary,
            ready_tools_summary.join(", "),
            installed_cli_summary,
            mode_orchestration_rule,
            {
                let skill_catalog_summary = build_compact_skill_catalog_summary(state);
                if skill_catalog_summary.is_empty() {
                    String::new()
                } else {
                    format!(
                        "\n### Installed Skills Catalog (call `Skill(slug)` on demand)\n{skill_catalog_summary}\n"
                    )
                }
            }
        ));
    } else {
        prompt.push_str(
            "  4. Fast/Quick zero-tool mode is active: do not call tools; answer directly.\n",
        );
    }

    if ws.config().project_mode == ProjectMode::Src {
        if let Ok(pool_store) = state.db_pool.get_or_open(&ws.graph_db_path()) {
            if let Ok(g) = pool_store.lock() {
                let digest = g.format_src_frontier_digest(&ws.config().project_slug, 5);
                if !digest.trim().is_empty() {
                    prompt.push('\n');
                    prompt.push_str(&digest);
                    prompt.push('\n');
                }
            }
        }
    }

    prompt.push('\n');
    prompt.push_str(&core_state.render_prompt_markdown());
    prompt
}

pub(crate) fn extract_xml_tool_calls(text: &str) -> (Vec<ParsedToolCall>, String) {
    let mut calls = Vec::new();
    let mut cleaned = String::new();
    let mut rest = text;

    while let Some(start) = rest.find("<tool_call>") {
        cleaned.push_str(&rest[..start]);
        let after_open = &rest[start + "<tool_call>".len()..];
        if let Some(end) = after_open.find("</tool_call>") {
            let inner = after_open[..end].trim();
            if let Ok(val) = serde_json::from_str::<Value>(inner) {
                if let Some(name) = val.get("name").and_then(Value::as_str) {
                    let args_val = val.get("arguments").cloned().unwrap_or_else(|| json!({}));
                    let args_str = if let Some(s) = args_val.as_str() {
                        s.to_string()
                    } else {
                        args_val.to_string()
                    };
                    calls.push(ParsedToolCall {
                        id: format!("call_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
                        name: name.to_string(),
                        arguments_json: args_str,
                    });
                }
            }
            rest = &after_open[end + "</tool_call>".len()..];
        } else {
            break;
        }
    }
    cleaned.push_str(rest);
    (calls, cleaned.trim().to_string())
}

/// Returns the canonical filename if `target_path` points to a user-owned project-global
/// governance file (`scope.md`, `policy.json`, `project_meta.json`, `workspace.toml`, `AGENTS.md`)
/// that single-task Agents must NEVER overwrite or append per-task targets into.
fn is_protected_project_governance_file(ws: &Workspace, target_path: &Path) -> Option<&'static str> {
    let rel = target_path.strip_prefix(ws.root()).ok()?;
    let norm = rel
        .to_string_lossy()
        .replace('\\', "/")
        .trim_start_matches("./")
        .to_ascii_lowercase();
    match norm.as_str() {
        "scope.md" => Some("scope.md"),
        "policy.json" | ".handler/policy.json" => Some("policy.json"),
        "project_meta.json" | ".handler/project_meta.json" => Some("project_meta.json"),
        "workspace.toml" | ".handler/workspace.toml" => Some("workspace.toml"),
        "agents.md" | ".handler/agents.md" => Some("AGENTS.md"),
        _ => None,
    }
}

/// Best-effort shell command guard preventing Agents from redirecting/editing project-global
/// `scope.md` or `policy.json` via `>`, `>>`, `tee`, `sed -i`, `cp`, `mv`, etc.
fn shell_command_modifies_governance_file(cmd: &str) -> Option<&'static str> {
    let low = cmd.to_ascii_lowercase();
    for (needle, label) in [
        ("scope.md", "scope.md"),
        ("policy.json", "policy.json"),
        ("project_meta.json", "project_meta.json"),
        ("agents.md", "AGENTS.md"),
    ] {
        if !low.contains(needle) {
            continue;
        }
        // Only flag mutating shell patterns targeting the file (allow read-only cat/grep/head/python read)
        let write_re = regex::Regex::new(&format!(
            r"(?:>>?\s*[^\n;|&]*{n}\b|\btee\s+(?:-a\s+)?[^\n;|&]*{n}\b|\bsed\s+-i[^\n;|&]*{n}\b|\b(?:mv|cp)\s+[^\n;|&]+\s+[^\n;|&]*{n}\b|open\([^\n)]*{n}[^\n)]*['\x22][wa])",
            n = regex::escape(needle)
        ))
        .ok();
        if write_re.map(|re| re.is_match(&low)).unwrap_or(false) {
            return Some(label);
        }
    }
    None
}

pub(crate) fn is_path_inside_workspace(target: &Path, ws_root: &Path) -> bool {
    fn lexically_normalize(p: &Path) -> PathBuf {
        use std::path::Component;
        let mut out = PathBuf::new();
        for comp in p.components() {
            match comp {
                Component::Prefix(_) | Component::RootDir => out.push(comp.as_os_str()),
                Component::CurDir => {}
                Component::ParentDir => {
                    let can_pop = matches!(out.components().next_back(), Some(Component::Normal(_)));
                    if can_pop {
                        out.pop();
                    }
                }
                Component::Normal(s) => out.push(s),
            }
        }
        out
    }

    let norm_target = lexically_normalize(target);
    let norm_root = lexically_normalize(ws_root);

    if cfg!(windows) {
        let canonical_win = |p: &Path| -> String {
            let s = p.to_string_lossy().replace('/', "\\");
            let s = s.strip_prefix(r"\\?\").unwrap_or(&s).to_string();
            let trimmed = s.trim_end_matches('\\');
            if trimmed.ends_with(':') {
                format!("{trimmed}\\").to_ascii_lowercase()
            } else {
                trimmed.to_ascii_lowercase()
            }
        };
        let t = canonical_win(&norm_target);
        let r = canonical_win(&norm_root);
        if r.is_empty() {
            return false;
        }
        if t == r {
            return true;
        }
        let prefix = if r.ends_with('\\') {
            r
        } else {
            format!("{r}\\")
        };
        t.starts_with(&prefix)
    } else {
        norm_target.starts_with(&norm_root)
    }
}

fn resolve_workspace_file_path(
    ws: &Workspace,
    raw: &str,
    wsl_distro: &str,
) -> PathBuf {
    resolve_task_file_path(ws, "", raw, wsl_distro, false)
}

fn resolve_task_file_path(
    ws: &Workspace,
    run_id: &str,
    raw: &str,
    wsl_distro: &str,
    for_write: bool,
) -> PathBuf {
    let base = if run_id.trim().is_empty() {
        ws.root().to_path_buf()
    } else {
        ws.task_work_dir(run_id)
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "." {
        return base;
    }
    // Strict CTF one-challenge-one-folder isolation: never fall back to project root or other challenges.
    if ws.is_ctf_project() && !run_id.trim().is_empty() {
        let candidate = if trimmed.starts_with('/') {
            resolve_host_path_for_os(trimmed, wsl_distro)
        } else {
            PathBuf::from(trimmed.strip_prefix("./").unwrap_or(trimmed))
        };
        if let Ok(scoped) = ws.topic_file(run_id, &candidate) {
            return scoped;
        }
        return base.join(
            candidate
                .file_name()
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(trimmed.trim_start_matches("./"))),
        );
    }
    if let Some(rel) = trimmed.strip_prefix("./") {
        let in_task = base.join(rel);
        if for_write || in_task.exists() || base == ws.root() {
            return in_task;
        }
        let in_root = ws.root().join(rel);
        return if in_root.exists() { in_root } else { in_task };
    }
    if trimmed.starts_with('/') {
        return resolve_host_path_for_os(trimmed, wsl_distro);
    }
    let p = PathBuf::from(trimmed);
    if p.is_absolute() {
        p
    } else {
        let in_task = base.join(&p);
        if for_write {
            return in_task;
        }
        if in_task.exists() {
            in_task
        } else {
            let in_ws = ws.root().join(&p);
            if in_ws.exists() {
                in_ws
            } else if let Some(ref src) = ws.config().source_dir {
                let src_path = resolve_host_path_for_os(src, wsl_distro).join(&p);
                if src_path.exists() {
                    return src_path;
                }
                in_task
            } else {
                in_task
            }
        }
    }
}

pub(crate) fn truncate_preview(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        let mut s: String = trimmed.chars().take(max_chars).collect();
        s.push_str("\n...(truncated)");
        s
    }
}

/// v0.6.6 §3.2: Gentle Efficiency Guard State (replaces noisy L3 enforcement & 24-nudge cap).
/// - Max 2 gentle soft hints per task.
/// - 3 strict silent exemptions:
///   1. `active_or_idle_subagents >= 1`
///   2. `target_overloaded` (`Throttled` or `CircuitOpen`)
///   3. `single_surface_focused` (focused single-PoC / single-surface debugging)
#[derive(Debug, Clone)]
pub(crate) struct EfficiencyGuardState {
    pub solo_commander_turns: usize,
    pub consecutive_ignored_nudges: usize,
    pub total_guard_nudges: usize,
    pub turns_since_last_nudge: usize,
}

impl EfficiencyGuardState {
    pub const MAX_GENTLE_NUDGES: usize = 2;

    pub(crate) fn new() -> Self {
        Self {
            solo_commander_turns: 0,
            consecutive_ignored_nudges: 0,
            total_guard_nudges: 0,
            turns_since_last_nudge: 2,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn evaluate_turn_v066(
        &mut self,
        exec_mode: ExecutionMode,
        delegated_this_turn: bool,
        http_probe_streak: &mut usize,
        discovered_surfaces: &[String],
        cli_hint: &str,
        active_or_idle_subagents: usize,
        target_overloaded: bool,
        single_surface_focused: bool,
    ) -> Option<String> {
        const COOLDOWN_TURNS: usize = 3;

        if delegated_this_turn {
            self.solo_commander_turns = 0;
            self.consecutive_ignored_nudges = 0;
            *http_probe_streak = 0;
            self.turns_since_last_nudge = self.turns_since_last_nudge.saturating_add(1);
            return None;
        }

        // Three strict silent exemptions (`design-v0-6-6.md` §3.2):
        if active_or_idle_subagents >= 1 || target_overloaded || single_surface_focused {
            self.turns_since_last_nudge = self.turns_since_last_nudge.saturating_add(1);
            return None;
        }

        self.turns_since_last_nudge = self.turns_since_last_nudge.saturating_add(1);
        let is_multi_agent = matches!(exec_mode, ExecutionMode::MasterWorker | ExecutionMode::Swarm);
        if is_multi_agent {
            self.solo_commander_turns += 1;
        }

        if self.total_guard_nudges >= Self::MAX_GENTLE_NUDGES
            || self.turns_since_last_nudge < COOLDOWN_TURNS
        {
            return None;
        }

        let http_limit = if is_multi_agent { 4 } else { 6 };
        let should_nudge_fanout = is_multi_agent && discovered_surfaces.len() >= 2;
        let should_nudge_http = *http_probe_streak >= http_limit;
        let should_nudge_solo = is_multi_agent && self.solo_commander_turns >= 4;

        if !should_nudge_fanout && !should_nudge_http && !should_nudge_solo {
            return None;
        }

        self.total_guard_nudges += 1;
        self.consecutive_ignored_nudges += 1;
        self.turns_since_last_nudge = 0;
        let hint_idx = self.total_guard_nudges;

        let msg = if should_nudge_fanout {
            self.solo_commander_turns = 0;
            let preview_list = discovered_surfaces
                .iter()
                .take(3)
                .map(|s| format!("`{s}`"))
                .collect::<Vec<_>>()
                .join("、");
            match exec_mode {
                ExecutionMode::MasterWorker => format!(
                    "温和提示（{hint_idx}/2）：已发现 {} 个独立攻击面（{preview_list}），可按需派发最多 2–3 个内置专家并行探索（注意靶机健康度，避免高频扫崩）。",
                    discovered_surfaces.len()
                ),
                ExecutionMode::Swarm => format!(
                    "温和提示（{hint_idx}/2）：已发现 {} 个独立攻击面（{preview_list}），可按需通过 `dispatch_swarm_legion` 拆分 2–5 个并发分支{cli_hint}。",
                    discovered_surfaces.len()
                ),
                _ => String::new(),
            }
        } else if should_nudge_http {
            let streak = *http_probe_streak;
            *http_probe_streak = 0;
            self.solo_commander_turns = 0;
            match exec_mode {
                ExecutionMode::MasterWorker => format!(
                    "温和提示（{hint_idx}/2）：连续执行了 {streak} 次单步探测；若有独立分支可拆出 1–2 个子智能体并行，或合并为一个轻量 `scratch/` 探测脚本以降低往返轮次。"
                ),
                ExecutionMode::Swarm => format!(
                    "温和提示（{hint_idx}/2）：连续执行了 {streak} 次单步探测；可按需通过 `dispatch_swarm_legion` 分担独立探测任务{cli_hint}。"
                ),
                _ => format!(
                    "温和提示（{hint_idx}/2）：连续执行了 {streak} 次单条探测，可考虑将批量探测合并到 `scratch/` 脚本一次执行。"
                ),
            }
        } else {
            let solo_turns = self.solo_commander_turns;
            self.solo_commander_turns = 0;
            match exec_mode {
                ExecutionMode::MasterWorker => format!(
                    "温和提示（{hint_idx}/2）：主线程已推进 {solo_turns} 轮；若存在多个独立假设，可适度委派最多 3 路子智能体并行（如仍聚焦单一 PoC 调试可忽略此提示）。"
                ),
                ExecutionMode::Swarm => format!(
                    "温和提示（{hint_idx}/2）：主线程已推进 {solo_turns} 轮；如存在独立分支，可适度使用集群并发分担{cli_hint}。"
                ),
                _ => String::new(),
            }
        };

        if msg.is_empty() {
            None
        } else {
            Some(msg)
        }
    }

    pub(crate) fn evaluate_turn(
        &mut self,
        exec_mode: ExecutionMode,
        delegated_this_turn: bool,
        http_probe_streak: &mut usize,
        discovered_surfaces: &[String],
        cli_hint: &str,
    ) -> Option<String> {
        self.evaluate_turn_v066(
            exec_mode,
            delegated_this_turn,
            http_probe_streak,
            discovered_surfaces,
            cli_hint,
            0,
            false,
            false,
        )
    }
}

/// v0.6.6 §4.1: Zero-LLM Runtime Feature Hint Injector.
/// Inspects tool outputs in < 0.5 ms and appends a concise 1-line hint when encoded/token blobs
/// or versioned components are observed, breaking non-Kali MCP zero-invocation.
pub(crate) fn inject_runtime_feature_hints(tool_name: &str, output: &str) -> Option<String> {
    let trimmed = output.trim();
    if trimmed.is_empty()
        || tool_name.contains("cyberchef")
        || tool_name == "cve_search_latest"
        || tool_name == "cve_enrich"
    {
        return None;
    }
    let mut hints: Vec<&'static str> = Vec::new();

    // 1. Encoded / token / hex data detection -> suggest cyberchef_magic / cyberchef_bake
    let has_jwt = trimmed.contains("eyJ")
        && regex::Regex::new(r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{4,}\b")
            .ok()
            .is_some_and(|re| re.is_match(trimmed));
    let has_b64_or_hex = regex::Regex::new(
        r"(?:[A-Za-z0-9+/]{28,}={1,2}|\\x[0-9a-fA-F]{2}(?:\\x[0-9a-fA-F]{2}){5,}|\b[0-9a-fA-F]{32,}\b)",
    )
    .ok()
    .is_some_and(|re| re.is_match(trimmed));
    if has_jwt || has_b64_or_hex {
        hints.push("[Hint: 检测到疑似编码/令牌数据，优先使用 cyberchef_magic 或 cyberchef_bake 解析]");
    }

    // 2. Concrete component + version detection -> suggest cve_search_latest
    let has_versioned_component = regex::Regex::new(
        r"(?i)\b(?:Spring\s*Boot|Nginx|Apache|Tomcat|Ollama|vLLM|OpenSSH|PHP|WordPress|Struts|Fastjson|Log4j|Jetty|Werkzeug|Flask|Django|Express|Grafana|Jenkins|Redis|MySQL|PostgreSQL|MinIO|ComfyUI|Dify)[\s/_:-]+v?\d+\.\d+(?:\.\d+)?",
    )
    .ok()
    .is_some_and(|re| re.is_match(trimmed));
    if has_versioned_component {
        hints.push("[Hint: 识别到组件版本，建议调用 cve_search_latest 检索最新公开漏洞与利用链]");
    }

    if hints.is_empty() {
        None
    } else {
        Some(hints.join("\n"))
    }
}

/// Extracts HTTP status code (e.g. 502/503/429/200) and timeout cues from tool output for `TargetBackpressureController`.
pub(crate) fn detect_http_status_for_backpressure(output: &str) -> (Option<u16>, bool) {
    let low = output.to_ascii_lowercase();
    let timed_out = low.contains("timed out")
        || low.contains("connection timeout")
        || low.contains("operation timed out")
        || low.contains("read timeout")
        || low.contains("请求超时");
    if let Ok(re) = regex::Regex::new(r#"(?i)(?:HTTP/\d(?:\.\d)?\s+|"status"\s*:\s*|status_code["']?\s*[:=]\s*)([1-5]\d{2})\b"#) {
        if let Some(cap) = re.captures(output) {
            if let Some(code) = cap.get(1).and_then(|m| m.as_str().parse::<u16>().ok()) {
                return (Some(code), timed_out);
            }
        }
    }
    if low.contains("502 bad gateway") {
        return (Some(502), timed_out);
    }
    if low.contains("503 service unavailable") {
        return (Some(503), timed_out);
    }
    if low.contains("429 too many requests") {
        return (Some(429), timed_out);
    }
    (None, timed_out)
}

fn mcp_server_capability_tag(id: &str, notes: &str) -> String {
    let key = id.trim().to_ascii_lowercase();
    let static_tag = match key.as_str() {
        "kali-mcp" | "kali_mcp" => "native HTTP/fingerprint/fuzz/SQLi/Pwn/Kali",
        "yakit-mcp" | "yakit_mcp" => "HTTP proxy/MITM/fuzz/audit",
        "osint-mcp-server" | "osint_mcp_server" | "osint" => "DNS/headers/crt.sh/OSINT",
        "tscanplus-mcp" | "tscanplus_mcp" | "tscanplus" => "SRC recon/fingerprint/POC/multi-proxy/AK",
        "cyberchef-mcp" | "cyberchef_mcp" | "cyberchef" => "decode/crypto/encoding",
        "cve" | "cve-mcp" => "CVE/EPSS/KEV intel",
        "kb" | "kb-mcp" => "writeups/playbooks",
        "docker" | "docker-mcp" => "containers",
        "aig-mcp-scan" | "aig_mcp_scan" => "AI/Skill/MCP security audit",
        "semgrep-mcp" | "semgrep_mcp" => "SAST code scan",
        "trivy-mcp" | "trivy_mcp" => "CVE/IaC/container scan",
        "cloud-audit-mcp" | "cloud_audit_mcp" => "K8s/Docker/cloud audit",
        "jadx-mcp" | "jadx_mcp" => "APK/Java decompile",
        "ida-pro-mcp" | "ida_pro_mcp" | "rea-mcp" | "re-mcp" => "binary reverse",
        "memory-mcp" | "memory_mcp" => "knowledge graph",
        _ => "",
    };
    if !static_tag.is_empty() {
        return static_tag.to_string();
    }
    let clean = notes.trim();
    if !clean.is_empty() {
        clean.chars().take(28).collect()
    } else {
        "MCP".to_string()
    }
}

pub(crate) fn normalize_tool_call_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "bash"
        | "sh"
        | "shell"
        | "exec_command"
        | "run_command"
        | "run_terminal_command"
        | "execute_command"
        | "run_shell_command" => return "run_shell".to_string(),
        "lookup_kb" => return "kb_search".to_string(),
        _ => {}
    }
    for prefix in [
        "mcp__kali-mcp__",
        "mcp_kali_mcp_",
        "mcp_kali-mcp_",
        "kali-mcp__",
        "kali_mcp__",
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let tool = if rest.starts_with("kali_") {
                rest.to_string()
            } else {
                format!("kali_{rest}")
            };
            return format!("mcp__kali_mcp__{tool}");
        }
    }
    for prefix in [
        "mcp__cyberchef-mcp__",
        "mcp__cyberchef_mcp__",
        "mcp_cyberchef_mcp_",
        "mcp_cyberchef_",
        "cyberchef-mcp__",
        "cyberchef__",
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return format!("mcp__cyberchef__{rest}");
        }
    }
    if trimmed.starts_with("kali_") && !trimmed.contains("__") {
        return format!("mcp__kali_mcp__{trimmed}");
    }
    if trimmed.starts_with("cyberchef_") && !trimmed.contains("__") {
        return format!("mcp__cyberchef__{trimmed}");
    }
    trimmed.to_string()
}

fn canonical_mcp_key(s: &str) -> String {
    s.trim()
        .to_ascii_lowercase()
        .replace(['-', ' '], "_")
}

fn resolve_dynamic_mcp_alias(name: &str, state: &DesktopState) -> Option<(String, String)> {
    if name.starts_with("mcp__kali_mcp__") || name.starts_with("mcp__cyberchef__") {
        return None;
    }
    let (raw_srv, raw_tool) = if let Some(rest) = name.strip_prefix("mcp__") {
        rest.split_once("__")?
    } else if let Some((s, t)) = name.split_once("__") {
        (s, t)
    } else {
        return None;
    };
    if raw_srv.trim().is_empty() || raw_tool.trim().is_empty() {
        return None;
    }
    let want_key = canonical_mcp_key(raw_srv);
    let servers = state.load_mcp_v2_servers();
    if let Some(matched) = servers.into_iter().find(|s| {
        s.enabled
            && (canonical_mcp_key(&s.id) == want_key || canonical_mcp_key(&s.name) == want_key)
    }) {
        return Some((matched.id, raw_tool.trim().to_string()));
    }
    if state.resolve_builtin_mcp_server(raw_srv).is_some() {
        return Some((raw_srv.trim().to_string(), raw_tool.trim().to_string()));
    }
    None
}

fn cap_canvas_blob(raw: &str, max_bytes: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.len() <= max_bytes {
        return trimmed.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n...(truncated)", &trimmed[..end])
}

fn merge_canvas_meta_json(existing_meta_json: Option<&str>, patch: serde_json::Map<String, Value>) -> String {
    let mut root_obj = existing_meta_json
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    let mut canvas_obj = root_obj
        .get("canvas_meta")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    for (k, v) in patch {
        if k == "edge_labels" {
            if let Some(new_labels) = v.as_object() {
                let mut merged_labels = canvas_obj
                    .get("edge_labels")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                for (ek, ev) in new_labels {
                    merged_labels.insert(ek.clone(), ev.clone());
                }
                canvas_obj.insert("edge_labels".to_string(), Value::Object(merged_labels));
                continue;
            }
        }
        canvas_obj.insert(k, v);
    }

    root_obj.insert("canvas_meta".to_string(), Value::Object(canvas_obj));
    serde_json::to_string(&Value::Object(root_obj)).unwrap_or_else(|_| "{}".to_string())
}

fn map_canvas_edge_relation(label: &str) -> handler_core::EdgeRelation {
    match label.trim().to_ascii_lowercase().as_str() {
        "verifies" | "confirms" | "verified_by" => handler_core::EdgeRelation::Verifies,
        "unlocks" => handler_core::EdgeRelation::Unlocks,
        "extracts" | "produces" | "outputs" => handler_core::EdgeRelation::Produces,
        "tests" | "probes" => handler_core::EdgeRelation::Tests,
        "requires" | "depends_on" => handler_core::EdgeRelation::Requires,
        "branches_to" | "refutes" | "pivots" => handler_core::EdgeRelation::BranchesTo,
        _ => handler_core::EdgeRelation::Derives,
    }
}

fn classify_tool_call(name: &str) -> (&'static str, &'static str) {
    let norm = normalize_tool_call_name(name);
    let name = norm.as_str();
    if name.starts_with("mcp__cyberchef__") {
        return ("mcp", "MCP · CyberChef 解码");
    }
    if name.starts_with("mcp__kali_mcp__") {
        return ("mcp", "MCP · Kali 工具链");
    }
    if name == "mcp_discover_tools" {
        return ("mcp", "MCP-Zero 工具发现");
    }
    if name.starts_with("mcp__") || name == "mcp_call_server" {
        return ("mcp", "调用 MCP 服务");
    }
    if name.starts_with("container_") {
        return ("container", "Docker 容器环境");
    }
    if name.starts_with("cve_") || name == "osv_batch" || name == "cvss_parse" {
        return ("mcp", "MCP · CVE 情报");
    }
    if name == "osint_recon" {
        return ("mcp", "MCP · OSINT 侦察");
    }
    if name == "aig_audit" {
        return ("mcp", "MCP · AIG 安全审计");
    }
    if name == "semgrep_scan" {
        return ("mcp", "MCP · Semgrep SAST");
    }
    match name {
        "read_file" | "list_dir" | "Read" | "Glob" | "Grep" => ("explore", "探索文件"),
        "run_shell" => ("command", "执行命令"),
        "start_background_task" | "check_background_task" | "stop_background_task" => {
            ("command", "后台任务")
        }
        "write_file" | "Write" | "Edit" => ("edit", "编辑文件"),
        "delegate_to_worker"
        | "dispatch_swarm_legion"
        | "spawn_observer"
        | "spawn_agent"
        | "send_message"
        | "followup_task"
        | "wait_agent"
        | "interrupt_agent"
        | "list_agents"
        | "close_agent"
        | "spawn_agent_lane"
        | "poll_agent_lanes"
        | "send_lane_directive"
        | "close_agent_lane" => ("subagent", "多智能体协同"),
        "code_mode" => ("shell", "编程式批量执行 (L1)"),
        "update_core_state" | "record_wp_step" | "report_asset" | "report_capability" | "report_finding"
        | "src_frontier_next" | "src_frontier_record"
        | "memory_search" | "memory_read" | "memory_write" | "memory_link" => {
            ("memory", "记忆与图谱")
        }
        "kb_search" | "kb_read" | "kb_create" | "kb_list_tree" => ("knowledge", "知识库检索"),
        "Skill" => ("skill", "调用技能"),
        "deliver_files" | "AskUserQuestion" => ("deliver", "交付与交互"),
        _ => ("tool", "调用工具"),
    }
}

fn format_step_title(name: &str, args: &Value) -> String {
    let norm = normalize_tool_call_name(name);
    let name = norm.as_str();
    if let Some(tool) = name.strip_prefix("mcp__cyberchef__") {
        return format!("MCP[cyberchef]: {tool}");
    }
    if let Some(tool) = name.strip_prefix("mcp__kali_mcp__") {
        if matches!(tool, "kali_http_request" | "kali_http_raw_replay") {
            let method = args
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or("GET")
                .to_ascii_uppercase();
            let raw_url = args
                .get("url")
                .or_else(|| args.get("target"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let path_part = raw_url
                .strip_prefix("http://")
                .or_else(|| raw_url.strip_prefix("https://"))
                .and_then(|rest| rest.find('/').map(|idx| &rest[idx..]))
                .unwrap_or(if raw_url.is_empty() { "/" } else { raw_url });
            return format!("HTTP {method} {}", truncate_preview(path_part, 46));
        }
        let hint = args
            .get("url")
            .or_else(|| args.get("target"))
            .or_else(|| args.get("command"))
            .and_then(Value::as_str)
            .map(|s| format!(" ({})", truncate_preview(s, 36)))
            .unwrap_or_default();
        return format!("MCP[kali-mcp]: {tool}{hint}");
    }
    if let Some(rest) = name.strip_prefix("mcp__") {
        if let Some((srv, tool)) = rest.split_once("__") {
            return format!("MCP[{srv}]: {tool}");
        }
    }
    if name == "mcp_call_server" {
        let srv = args.get("server_name").and_then(Value::as_str).unwrap_or("mcp");
        let tn = args.get("tool_name").and_then(Value::as_str).unwrap_or("list_tools");
        return format!("MCP[{srv}]: {tn}");
    }
    match name {
        "run_shell" => {
            let cmd = args
                .get("command")
                .or_else(|| args.get("cmd"))
                .or_else(|| args.get("script"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let short: String = cmd.chars().take(68).collect();
            if short.is_empty() {
                "执行命令".to_string()
            } else {
                format!("执行命令: {short}")
            }
        }
        "start_background_task" => {
            let label = args
                .get("title")
                .or_else(|| args.get("command"))
                .and_then(Value::as_str)
                .unwrap_or("后台命令")
                .trim();
            format!("启动后台任务: {}", label.chars().take(52).collect::<String>())
        }
        "check_background_task" => {
            let tid = args.get("task_id").and_then(Value::as_str).unwrap_or("全部");
            format!("查询后台任务: {tid}")
        }
        "stop_background_task" => {
            let tid = args.get("task_id").and_then(Value::as_str).unwrap_or("");
            format!("停止后台任务: {tid}")
        }
        "code_mode" => {
            let first = args
                .get("code")
                .and_then(Value::as_str)
                .and_then(|c| c.lines().find(|l| !l.trim().is_empty() && !l.trim().starts_with('#')))
                .unwrap_or("python h.sdk");
            format!("L1 Code Mode: {}", truncate_preview(first.trim(), 52))
        }
        "src_frontier_next" => {
            let area = args.get("risk_area").and_then(Value::as_str).unwrap_or("all");
            format!("SRC 覆盖前沿下一批 ({area})")
        }
        "src_frontier_record" => {
            let cnt = args
                .get("cells")
                .and_then(Value::as_array)
                .map(|a| a.len())
                .unwrap_or(1);
            format!("记录 SRC 覆盖前沿 ({cnt} 项)")
        }
        "report_asset" => {
            let disp = args
                .get("display_name")
                .and_then(Value::as_str)
                .map(|s| truncate_preview(s, 44))
                .or_else(|| {
                    args.get("assets")
                        .and_then(Value::as_array)
                        .map(|a| format!("{} 项批量资产", a.len()))
                })
                .unwrap_or_else(|| "项目资产".to_string());
            format!("同步资产至全局态势图: {disp}")
        }
        "read_file" | "Read" => {
            let p = args
                .get("file_path")
                .or_else(|| args.get("path"))
                .and_then(Value::as_str)
                .unwrap_or(".");
            format!("读取文件: {p}")
        }
        "write_file" | "Write" | "Edit" => {
            let p = args
                .get("file_path")
                .or_else(|| args.get("path"))
                .and_then(Value::as_str)
                .unwrap_or(".");
            format!("{name}: {p}")
        }
        "Glob" | "Grep" => {
            let pat = args.get("pattern").and_then(Value::as_str).unwrap_or("*");
            format!("{name}: {pat}")
        }
        "kb_search" | "memory_search" => {
            let q = args.get("query").and_then(Value::as_str).unwrap_or("");
            format!("{name}: {q}")
        }
        "kb_read" => format!(
            "kb_read: {}",
            args.get("path").and_then(Value::as_str).unwrap_or("")
        ),
        "kb_create" => format!(
            "kb_create: {}",
            args.get("title").and_then(Value::as_str).unwrap_or("")
        ),
        "memory_read" => format!(
            "memory_read: {}",
            args.get("slug").and_then(Value::as_str).unwrap_or("")
        ),
        "memory_write" => format!(
            "memory_write: {}",
            args.get("title").and_then(Value::as_str).unwrap_or("")
        ),
        "memory_link" => format!(
            "memory_link: {} <-> {}",
            args.get("from_slug").and_then(Value::as_str).unwrap_or(""),
            args.get("to_slug").and_then(Value::as_str).unwrap_or("")
        ),
        "Skill" => format!(
            "加载技能: {}",
            args.get("slug").and_then(Value::as_str).unwrap_or("")
        ),
        "list_dir" => {
            let p = args.get("path").and_then(Value::as_str).unwrap_or(".");
            format!("探索目录: {p}")
        }
        "delegate_to_worker" => {
            let obj = args.get("objective").and_then(Value::as_str).unwrap_or("微任务");
            format!("委派子智能体: {}", obj.chars().take(52).collect::<String>())
        }
        "spawn_observer" => {
            let obj = args.get("target_claim").and_then(Value::as_str).unwrap_or("结论核验");
            format!("Observer 审计: {}", obj.chars().take(52).collect::<String>())
        }
        "dispatch_swarm_legion" => "并发调度 Swarm 集群分支".to_string(),
        "update_core_state" => "更新 L2 核心状态块".to_string(),
        "record_wp_step" => {
            let t = args.get("title").and_then(Value::as_str).unwrap_or("关键节点");
            format!("记录 WP 节点: {}", t.chars().take(48).collect::<String>())
        }
        other => format!("调用工具: {other}"),
    }
}

fn build_pending_step_item(call: &ParsedToolCall) -> StepStreamItem {
    let args: Value = serde_json::from_str(&call.arguments_json).unwrap_or_else(|_| json!({}));
    let norm = normalize_tool_call_name(&call.name);
    let kind: String = if norm.starts_with("mcp__cyberchef__") {
        "mcp:cyberchef-mcp".to_string()
    } else if norm.starts_with("mcp__kali_mcp__") {
        "mcp:kali-mcp".to_string()
    } else if norm == "osint_recon" {
        "mcp:osint-mcp-server".to_string()
    } else if norm == "aig_audit" {
        "mcp:aig-mcp-scan".to_string()
    } else if norm == "semgrep_scan" {
        "mcp:semgrep-mcp".to_string()
    } else if norm.starts_with("cve_") {
        "mcp:cve".to_string()
    } else if norm == "memory_search" {
        "mcp:memory-mcp".to_string()
    } else if let Some(rest) = norm.strip_prefix("mcp__") {
        let srv = rest.split_once("__").map(|(s, _)| s).unwrap_or("external");
        format!("mcp:{srv}")
    } else if norm == "mcp_call_server" {
        let srv = args.get("server_name").and_then(Value::as_str).unwrap_or("external");
        format!("mcp:{srv}")
    } else if norm.starts_with("container_") {
        format!("docker:{}", norm)
    } else if norm == "Skill" {
        let slug = args.get("slug").and_then(Value::as_str).unwrap_or("skill");
        format!("skill:{slug}")
    } else if norm == "delegate_to_worker" {
        let sp = args.get("specialist").and_then(Value::as_str).unwrap_or("specialist");
        format!("subagent:{sp}")
    } else if norm == "run_shell" {
        "bash".to_string()
    } else {
        norm.clone()
    };
    StepStreamItem {
        id: call.id.clone(),
        kind,
        title: format_step_title(&norm, &args),
        detail: "正在执行...".to_string(),
        status: Some("running".to_string()),
        output_preview: None,
        exit_code: None,
        verdict_status: None,
        evidence_path: None,
        elapsed_ms: None,
    }
}

fn auto_phase_narration(calls: &[ParsedToolCall]) -> String {
    if calls.is_empty() {
        return String::new();
    }
    let first = &calls[0];
    let args: Value = serde_json::from_str(&first.arguments_json).unwrap_or_else(|_| json!({}));
    let target = args
        .get("command")
        .or_else(|| args.get("cmd"))
        .or_else(|| args.get("script"))
        .or_else(|| args.get("path"))
        .and_then(Value::as_str)
        .unwrap_or(".")
        .trim();
    let short: String = target.chars().take(52).collect();
    let suffix = if calls.len() > 1 {
        format!(" 等 {} 个操作", calls.len())
    } else {
        String::new()
    };
    let norm_first = normalize_tool_call_name(&first.name);
    match norm_first.as_str() {
        "run_shell" => format!("正在工作区中执行 `{short}`{suffix} 并收集输出..."),
        "read_file" | "Read" => format!("正在读取 `{short}`{suffix} 以确认上下文细节..."),
        "list_dir" => format!("正在浏览 `{short}`{suffix} 的目录结构..."),
        "write_file" | "Write" | "Edit" => format!("正在写入/更新 `{short}`{suffix}..."),
        "record_wp_step" => "正在向研究图谱记录关键 WP 里程碑...".to_string(),
        other => format!("正在调用 `{other}`{suffix}..."),
    }
}

/// Timeline metadata only: a saved step must not depend on the currently selected host.
/// Keep the original backend identifier and never attach SSH destinations or credentials.
pub(crate) fn is_known_ctf_environment_host(host: &str) -> bool {
    let low = host.trim().to_ascii_lowercase();
    if low.is_empty() {
        return false;
    }
    [
        ".ctf",
        "ctf.",
        "ctf-",
        ".wetolink.com",
        ".buuoj.cn",
        ".ctfhub.com",
        ".ctfshow.com",
        ".hackthebox.",
        ".tryhackme.",
        ".ctfd.",
        "node4.buuoj",
        "challenge.",
    ]
    .iter()
    .any(|pat| low.contains(pat))
}

fn normalize_external_mcp_tool_args(server_name: &str, tool_name: &str, mut args: Value) -> Value {
    let srv_low = server_name.trim().to_ascii_lowercase();
    let tool_low = tool_name.trim().to_ascii_lowercase();
    if (srv_low.contains("github") || tool_low.starts_with("search_"))
        && (tool_low.contains("search") || tool_low == "code_search")
    {
        if let Some(obj) = args.as_object_mut() {
            if !obj.contains_key("q") {
                for alias in ["query", "keyword", "keywords", "search", "term"] {
                    if let Some(v) = obj.remove(alias) {
                        if v.as_str().is_some_and(|s| !s.trim().is_empty()) {
                            obj.insert("q".to_string(), v);
                            break;
                        }
                    }
                }
            }
        }
    }
    args
}

pub(crate) fn shell_step_kind(backend: &str, distro: &str, wsl_fallback: bool) -> String {
    let prefix = if wsl_fallback { "shell:fallback" } else { "shell" };
    if matches!(backend, "wsl_kali" | "wsl_kali_persistent") && !distro.trim().is_empty() {
        format!("{prefix}:{backend}:{}", distro.trim())
    } else {
        format!("{prefix}:{backend}")
    }
}

pub(crate) async fn execute_agent_tool(
    state: &DesktopState,
    ws: &Workspace,
    run_id: &str,
    cfg: &GlobalConfig,
    host_env: &str,
    call: &ParsedToolCall,
    on_swarm_event: &mut (dyn FnMut(SwarmEvent) + Send),
) -> (String, StepStreamItem) {
    let started = Instant::now();
    let normalized_name = normalize_tool_call_name(&call.name);
    let mut args: Value = serde_json::from_str(&call.arguments_json).unwrap_or_else(|_| json!({}));
    let effective_name = if let Some((srv_id, tool_name)) =
        resolve_dynamic_mcp_alias(&normalized_name, state)
    {
        args = json!({
            "server_name": srv_id,
            "action": "call_tool",
            "tool_name": tool_name,
            "arguments": args,
        });
        "mcp_call_server".to_string()
    } else {
        normalized_name
    };

    // Unified Runtime P3: Content-addressed 0ms Read-Only Tool Cache (strictly scoped per run_id).
    let cache_scope = format!("{}::{}", ws.root().display(), run_id);
    let cache_args = if effective_name == "run_shell" && args.get("command").is_none() {
        let mut norm_args = args.clone();
        if let Some(cmd_alias) = args
            .get("cmd")
            .or_else(|| args.get("script"))
            .and_then(Value::as_str)
            .map(ToString::to_string)
        {
            if let Some(obj) = norm_args.as_object_mut() {
                obj.insert("command".to_string(), Value::String(cmd_alias));
            }
        }
        norm_args
    } else {
        args.clone()
    };
    if let Some(hit) = state.tool_cache.get(&effective_name, &cache_args, &cache_scope) {
        let step_kind = if effective_name == "run_shell" {
            shell_step_kind("execd_bash", "", false)
        } else {
            effective_name.clone()
        };
        let item = StepStreamItem {
            id: call.id.clone(),
            kind: step_kind,
            title: format!("缓存命中 (0ms): {}", effective_name),
            detail: "ReadOnlyToolCache 0ms hit".to_string(),
            status: Some("done".to_string()),
            output_preview: Some(truncate_preview(&hit.output, 1800)),
            exit_code: hit.exit_code.or(Some(0)),
            verdict_status: None,
            evidence_path: None,
            elapsed_ms: Some(0),
        };
        return (hit.output, item);
    }

    let (result_output, result_item) = match effective_name.as_str() {
        "run_shell" => {
            let cmd_str = args
                .get("command")
                .or_else(|| args.get("cmd"))
                .or_else(|| args.get("script"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if cmd_str.is_empty() {
                let item = StepStreamItem {
                    id: call.id.clone(),
                    kind: "bash".to_string(),
                    title: "执行命令（参数缺失）".to_string(),
                    detail: "Missing `command` argument".to_string(),
                    status: Some("error".to_string()),
                    output_preview: Some("Error: `command` must be a non-empty string.".to_string()),
                    exit_code: Some(1),
                    verdict_status: None,
                    evidence_path: None,
                    elapsed_ms: Some(1),
                };
                return ("Error: `command` must be a non-empty string.".to_string(), item);
            }
            if let Some(gov_file) = shell_command_modifies_governance_file(&cmd_str) {
                let msg = format!(
                    "拒绝修改项目全局配置文件 `{gov_file}`：`scope.md` / `policy.json` / `AGENTS.md` / `project_meta.json` 为用户维护的全局授权与计划基线，单次任务严禁覆写或追加本轮目标。请将当前任务笔记/计划写入 `scratch/` 或 `reports/`。"
                );
                let item = StepStreamItem {
                    id: call.id.clone(),
                    kind: "guard".to_string(),
                    title: format!("已保护项目全局文件: {gov_file}"),
                    detail: msg.clone(),
                    status: Some("blocked".to_string()),
                    output_preview: Some(msg.clone()),
                    exit_code: Some(1),
                    verdict_status: None,
                    evidence_path: None,
                    elapsed_ms: Some(started.elapsed().as_millis() as u64),
                };
                return (msg, item);
            }
            let guard_ctx = {
                let scope_guard = load_workspace_scope_guard(ws);
                let policy = {
                    let pp = ws.policy_json_path();
                    if pp.is_file() {
                        ScoringPolicy::load_from_path(&pp).ok()
                    } else {
                        None
                    }
                };
                CommandGuardContext {
                    egress_policy: Some(EgressPolicy::new(ws.config().project_mode, scope_guard)),
                    scoring_policy: policy,
                    isolate_host_sensitive_paths: true,
                    handler_home: Some(state.handler_home()),
                }
            };
            let guard_dec = evaluate_command_guard(&cmd_str, &guard_ctx);
            if !guard_dec.allowed {
                let layer = guard_dec
                    .blocked_layer
                    .clone()
                    .unwrap_or_else(|| "L2_CFI_EGRESS".to_string());
                let msg = format!(
                    "Blocked by v0.6.8 security guard [{}]: {}",
                    layer, guard_dec.reason
                );
                state.emit_security_alert(crate::state::SecurityAlertEvent {
                    id: format!("guard_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
                    run_id: run_id.to_string(),
                    workspace_path: ws.root().display().to_string(),
                    layer: if layer.contains("L5") {
                        "L5_HOST_ISOLATION".to_string()
                    } else {
                        "L2_CFI_EGRESS".to_string()
                    },
                    severity: "critical".to_string(),
                    title: format!("已阻断越界/红线命令（{}）", layer),
                    detail: format!("{} — cmd: {}", guard_dec.reason, truncate_preview(&cmd_str, 160)),
                    target_host: None,
                    asset_id: None,
                    sha256: None,
                    action_required: false,
                    paused: false,
                    created_at: chrono::Utc::now().to_rfc3339(),
                });
                let item = StepStreamItem {
                    id: call.id.clone(),
                    kind: "guard".to_string(),
                    title: format!("安全硬拦截: {}", cmd_str.chars().take(56).collect::<String>()),
                    detail: msg.clone(),
                    status: Some("blocked".to_string()),
                    output_preview: Some(msg.clone()),
                    exit_code: Some(1),
                    verdict_status: Some("rejected".to_string()),
                    evidence_path: None,
                    elapsed_ms: Some(started.elapsed().as_millis() as u64),
                };
                return (msg, item);
            }

            if let Some(perm_reason) = shell_permission_reason(&cmd_str) {
                if let Err(denied) = state
                    .request_tool_permission(run_id, "run_shell", "run_shell", &cmd_str, perm_reason)
                    .await
                {
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "guard".to_string(),
                        title: format!("权限已拒绝: {}", cmd_str.chars().take(56).collect::<String>()),
                        detail: denied.clone(),
                        status: Some("blocked".to_string()),
                        output_preview: Some(denied.clone()),
                        exit_code: Some(1),
                        verdict_status: Some("rejected".to_string()),
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    return (denied, item);
                }
            }

            let effective_host = args
                .get("host_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(host_env);

            let cmd_timeout = args
                .get("timeout_secs")
                .and_then(Value::as_u64)
                .unwrap_or_else(|| cfg.runtime.default_timeout_secs.max(120))
                .clamp(10, 600);

            let handler_home = state.handler_home();
            let disk = crate::hosts::load_hosts_disk_state(&handler_home);
            // In CTF mode, each task gets its own dedicated folder under the project root;
            // in SRC/Pentest/Audit mode, tasks share ws.root().
            let work_dir = ws
                .ensure_task_work_dir(run_id)
                .unwrap_or_else(|_| ws.task_work_dir(run_id));
            // ExecutionRequest::artifacts_dir expects the workspace `artifacts/` root because
            // spill_if_needed already appends `<run_id>/`.
            let art_dir = ws.artifacts_dir();
            let _ = fs::create_dir_all(ws.run_artifacts_dir(run_id));

            let step_output = |out: handler_runner::ExecutionOutput, distro: &str, fallback: bool| {
                (
                    out.exit_code,
                    out.timed_out,
                    out.inline_stdout_stderr,
                    out.artifact_path,
                    shell_step_kind(&out.backend, distro, fallback),
                )
            };
            let mut error_kind = "shell";
            let exec_result = if cfg!(windows) && effective_host == "host_local" {
                if disk.windows_shell == handler_core::WindowsShellKind::PowerShell {
                    // Unified Runtime P1: Warm persistent `handler-execd` worker (100x faster than cold spawn).
                    let mut ereq = handler_execd::ExecdRequest::shell(&cmd_str, Some(&work_dir));
                    ereq.timeout_secs = cmd_timeout;
                    let client = handler_execd::ExecdClient::in_process(state.execd.clone());
                    match client.execute(ereq).await {
                        Ok(resp) => Ok((
                            resp.exit_code,
                            resp.timed_out,
                            resp.output,
                            None,
                            shell_step_kind("execd_powershell", "", false),
                        )),
                        Err(_) => {
                            let win_exec = WindowsShellExecutor::new(disk.windows_shell);
                            win_exec
                                .execute(&ExecutionRequest {
                                    run_id: run_id.to_string(),
                                    action_id: call.id.clone(),
                                    command: cmd_str.clone(),
                                    scratch_dir: work_dir,
                                    artifacts_dir: art_dir,
                                    timeout_secs: cmd_timeout,
                                    max_inline_bytes: cfg.runtime.max_inline_output_bytes,
                                })
                                .await
                                .map(|out| step_output(out, "", false))
                                .map_err(|e| e.to_string())
                        }
                    }
                } else {
                    let win_exec = WindowsShellExecutor::new(disk.windows_shell);
                    win_exec
                        .execute(&ExecutionRequest {
                            run_id: run_id.to_string(),
                            action_id: call.id.clone(),
                            command: cmd_str.clone(),
                            scratch_dir: work_dir,
                            artifacts_dir: art_dir,
                            timeout_secs: cmd_timeout,
                            max_inline_bytes: cfg.runtime.max_inline_output_bytes,
                        })
                        .await
                        .map(|out| step_output(out, "", false))
                        .map_err(|e| e.to_string())
                }
            } else if !cfg!(windows) && effective_host == "host_local" {
                let mut ereq = handler_execd::ExecdRequest::shell(&cmd_str, Some(&work_dir));
                ereq.timeout_secs = cmd_timeout;
                let client = handler_execd::ExecdClient::in_process(state.execd.clone());
                match client.execute(ereq).await {
                    Ok(resp) => Ok((
                        resp.exit_code,
                        resp.timed_out,
                        resp.output,
                        None,
                        shell_step_kind("execd_bash", "", false),
                    )),
                    Err(e) => Err(e.to_string()),
                }
            } else if let Some(ssh_cfg) = disk
                .ssh_hosts
                .iter()
                .find(|h| h.id == effective_host || h.alias == effective_host)
            {
                match crate::hosts::materialize_ssh_spec(
                    &handler_home,
                    state.gateway.secrets.as_ref(),
                    ssh_cfg,
                ) {
                    Ok(spec) => state
                        .ssh_pool
                        .execute_on_ssh(&spec, None, &cmd_str, cmd_timeout)
                        .await
                        .map(|(rc, to, out, _ms)| {
                            (rc, to, out, None, shell_step_kind("ssh_bash", "", false))
                        })
                        .map_err(|e| e.to_string()),
                    Err(e) => Err(e.to_string()),
                }
            } else if let Some(target_distro) =
                crate::hosts::resolve_wsl_distro_for_host(&disk, effective_host, &cfg.shell.wsl_distro)
            {
                if cfg!(windows) && !is_wsl_distro_usable(&target_distro) {
                    error_kind = "shell:wsl_kali_persistent";
                    Err(format!(
                        "目标执行环境 WSL (`{target_distro}`) 当前未运行或不可用，已拒绝静默回退到 Windows 执行。请先在「执行主机池」启动该 WSL 发行版，或手动切换执行主机。"
                    ))
                } else {
                    state
                        .shell_pool
                        .execute_in_wsl(
                            &target_distro,
                            cfg.shell.wsl_proxy_inherit,
                            &ExecutionRequest {
                                run_id: run_id.to_string(),
                                action_id: call.id.clone(),
                                command: cmd_str.clone(),
                                scratch_dir: work_dir,
                                artifacts_dir: art_dir,
                                timeout_secs: cmd_timeout,
                                max_inline_bytes: cfg.runtime.max_inline_output_bytes,
                            },
                        )
                        .await
                        .map(|out| step_output(out, &target_distro, false))
                        .map_err(|e| e.to_string())
                }
            } else {
                state
                    .shell_pool
                    .execute_in_wsl(
                        &cfg.shell.wsl_distro,
                        cfg.shell.wsl_proxy_inherit,
                        &ExecutionRequest {
                            run_id: run_id.to_string(),
                            action_id: call.id.clone(),
                            command: cmd_str.clone(),
                            scratch_dir: work_dir,
                            artifacts_dir: art_dir,
                            timeout_secs: cmd_timeout,
                            max_inline_bytes: cfg.runtime.max_inline_output_bytes,
                        },
                    )
                    .await
                    .map(|out| step_output(out, &cfg.shell.wsl_distro, false))
                    .map_err(|e| e.to_string())
            };

            match exec_result {
                Ok((exit_code, timed_out, output, art_path, step_kind)) => {
                    let ev_path = match art_path {
                        Some(p) => p,
                        None => {
                            let art_dir = ws.run_artifacts_dir(run_id);
                            let _ = fs::create_dir_all(&art_dir);
                            let p = art_dir.join(format!("{}.log", call.id));
                            let _ = fs::write(&p, &output);
                            p
                        }
                    };
                    let ev_str = ev_path.display().to_string();
                    on_swarm_event(SwarmEvent::WorkerOutput {
                        worker_id: "agent-1".to_string(),
                        task_id: call.id.clone(),
                        chunk: format!("$ {cmd_str}\n{output}\n"),
                    });

                    let verdict_status = if let Ok(HardGateOutcome::Decided(v)) =
                        (HardGateValidator).evaluate_deterministic(&JudgeRequest {
                            hypothesis: cmd_str.clone(),
                            success_criteria: "exit 0".to_string(),
                            evidence_path: ev_str.clone(),
                            http_diff: None,
                            command_evidence: Some(CommandEvidence {
                                command: cmd_str.clone(),
                                exit_code,
                                timed_out,
                                output_preview: output.clone(),
                                expected_regex: None,
                            }),
                        }) {
                        Some(v.status().as_str().to_string())
                    } else {
                        None
                    };

                    let status_str = if !timed_out && exit_code == Some(0) {
                        "done"
                    } else {
                        "error"
                    };
                    let summary_line = output.lines().take(2).collect::<Vec<_>>().join(" ");
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: step_kind,
                        title: format!("执行命令: {}", cmd_str.chars().take(68).collect::<String>()),
                        detail: if summary_line.is_empty() {
                            format!("exit={}", exit_code.unwrap_or(-1))
                        } else {
                            truncate_preview(&summary_line, 180)
                        },
                        status: Some(status_str.to_string()),
                        output_preview: if output.trim().is_empty() {
                            Some("(无输出)".to_string())
                        } else {
                            Some(truncate_preview(&output, 1800))
                        },
                        exit_code,
                        verdict_status,
                        evidence_path: Some(ev_str.clone()),
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    let mut obs = format!(
                        "exit_code={:?}, timed_out={timed_out}, artifact={ev_str}\noutput:\n{output}",
                        exit_code
                    );
                    if let Some(cve_cta) = handler_runtime::global_cve_auto_hint().format_hint_block(
                        &output,
                        |banner| {
                            vec![format!(
                                "[cve_auto_hint] 检测到 {} — 建议优先调用 `cve_search_latest(\"{}\")` 核查已知公告与默认配置基线。",
                                banner.display_label(),
                                banner.display_label()
                            )]
                        },
                    ) {
                        obs.push_str(&format!("\n\n<system-reminder>\n{cve_cta}\n</system-reminder>"));
                    }
                    (obs, item)
                }
                Err(err) => {
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: error_kind.to_string(),
                        title: format!("执行命令: {}", cmd_str.chars().take(68).collect::<String>()),
                        detail: err.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(truncate_preview(&err, 1800)),
                        exit_code: Some(1),
                        verdict_status: Some("rejected".to_string()),
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (format!("Shell execution failed: {err}"), item)
                }
            }
        }
        "read_file" | "Read" => {
            let raw_path = args
                .get("file_path")
                .or_else(|| args.get("path"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let mut target_path =
                resolve_task_file_path(ws, run_id, raw_path, &cfg.shell.wsl_distro, false);
            let mut fallback_note = String::new();
            if !target_path.is_file() {
                if let Some((alt_path, alt_rel)) = find_workspace_file_fallback(ws, run_id, raw_path) {
                    target_path = alt_path;
                    fallback_note = format!(" · 自动定位自 `{alt_rel}`");
                }
            }
            let rich_doc = {
                let tp = target_path.clone();
                let wd = cfg.shell.wsl_distro.clone();
                tokio::task::spawn_blocking(move || {
                    crate::doc_reader::try_extract_rich_document(&tp, &wd)
                })
                .await
                .ok()
                .flatten()
            };
            let read_result: std::io::Result<(String, Option<String>, bool)> = if let Some(doc) = rich_doc {
                Ok((doc.text, Some(doc.format_label), false))
            } else {
                fs::read(&target_path).map(|raw_bytes| {
                    let non_utf8 = std::str::from_utf8(&raw_bytes).is_err();
                    let nul_count = raw_bytes.iter().take(4096).filter(|&&b| b == 0).count();
                    let text = if nul_count > 16 {
                        // Extract readable strings cleanly for binary captures instead of crashing
                        let mut printable = String::new();
                        let mut cur = Vec::new();
                        for &b in raw_bytes.iter().take(128 * 1024) {
                            if (0x20..=0x7E).contains(&b) || matches!(b, b'\n' | b'\r' | b'\t') {
                                cur.push(b);
                            } else {
                                if cur.len() >= 4 {
                                    printable.push_str(&String::from_utf8_lossy(&cur));
                                    printable.push('\n');
                                }
                                cur.clear();
                            }
                        }
                        if cur.len() >= 4 {
                            printable.push_str(&String::from_utf8_lossy(&cur));
                        }
                        format!(
                            "[Binary/Mixed file: {} bytes, extracted readable text]\n{}",
                            raw_bytes.len(),
                            printable
                        )
                    } else {
                        let lossy = String::from_utf8_lossy(&raw_bytes);
                        if non_utf8 {
                            format!("[UTF-8 lossy decoded: {} bytes]\n{}", raw_bytes.len(), lossy)
                        } else {
                            lossy.into_owned()
                        }
                    };
                    (text, None, non_utf8)
                })
            };
            match read_result {
                Ok((text, doc_fmt, non_utf8)) => {
                    let lines: Vec<&str> = text.lines().collect();
                    let start = args
                        .get("offset")
                        .or_else(|| args.get("start_line"))
                        .and_then(Value::as_u64)
                        .map(|n| n.saturating_sub(1) as usize)
                        .unwrap_or(0)
                        .min(lines.len());
                    let end = if let Some(lim) = args.get("limit").and_then(Value::as_u64) {
                        (start + lim as usize).min(lines.len())
                    } else {
                        args.get("end_line")
                            .and_then(Value::as_u64)
                            .map(|n| (n as usize).min(lines.len()))
                            .unwrap_or_else(|| (start + 250).min(lines.len()))
                    };
                    let slice = lines[start..end].join("\n");
                    let fmt_tag = doc_fmt
                        .as_deref()
                        .map(|f| format!(", {f}"))
                        .unwrap_or_else(|| if non_utf8 { ", lossy-utf8".to_string() } else { String::new() });
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "read_file".to_string(),
                        title: format!("读取文件: {}", raw_path),
                        detail: format!(
                            "{} ({} lines read{}{})",
                            target_path.display(),
                            end.saturating_sub(start),
                            fmt_tag,
                            fallback_note
                        ),
                        status: Some("done".to_string()),
                        output_preview: Some(truncate_preview(&slice, 1800)),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: Some(target_path.display().to_string()),
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (format!("File: {}{}\n```\n{}\n```", target_path.display(), fallback_note, slice), item)
                }
                Err(e) => {
                    let avail = list_existing_workspace_artifact_hints(ws, run_id);
                    let err_str = if avail.is_empty() {
                        e.to_string()
                    } else {
                        format!("{e} (当前工作区已有产物: {avail})")
                    };
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "read_file".to_string(),
                        title: format!("读取文件: {}", raw_path),
                        detail: err_str.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(err_str.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (format!("Error reading {}: {err_str}", target_path.display()), item)
                }
            }
        }
        "write_file" | "Write" => {
            let raw_path = args
                .get("file_path")
                .or_else(|| args.get("path"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let content = args.get("content").and_then(Value::as_str).unwrap_or("");
            let target_path =
                resolve_task_file_path(ws, run_id, raw_path, &cfg.shell.wsl_distro, true);
            if let Some(gov_file) = is_protected_project_governance_file(ws, &target_path) {
                let msg = format!(
                    "拒绝修改项目全局配置文件 `{gov_file}`：`scope.md` / `policy.json` / `AGENTS.md` / `project_meta.json` 为用户维护的全局授权与计划基线，严禁在单次任务中覆写或追加「本轮任务目标」。请将本轮任务笔记或计划写入 `scratch/` 或 `reports/`。"
                );
                let item = StepStreamItem {
                    id: call.id.clone(),
                    kind: "guard".to_string(),
                    title: format!("已保护项目全局文件: {gov_file}"),
                    detail: msg.clone(),
                    status: Some("blocked".to_string()),
                    output_preview: Some(msg.clone()),
                    exit_code: Some(1),
                    verdict_status: None,
                    evidence_path: None,
                    elapsed_ms: Some(started.elapsed().as_millis() as u64),
                };
                return (msg, item);
            }
            if !is_path_inside_workspace(&target_path, ws.root()) {
                if let Err(denied) = state
                    .request_tool_permission(
                        run_id,
                        &call.name,
                        "write_outside_ws",
                        &target_path.display().to_string(),
                        "写入工作区目录之外的文件需要人工确认",
                    )
                    .await
                {
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "guard".to_string(),
                        title: format!("拒绝写越界文件: {raw_path}"),
                        detail: denied.clone(),
                        status: Some("blocked".to_string()),
                        output_preview: Some(denied.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    return (denied, item);
                }
            }
            if let Some(parent) = target_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            match write_file_atomic(&target_path, content.as_bytes()) {
                Ok(_) => {
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "write_file".to_string(),
                        title: format!("编辑文件: {}", raw_path),
                        detail: format!("{} ({} bytes)", target_path.display(), content.len()),
                        status: Some("done".to_string()),
                        output_preview: Some(truncate_preview(content, 1800)),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: Some(target_path.display().to_string()),
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (
                        format!("Successfully wrote {} bytes to {}", content.len(), target_path.display()),
                        item,
                    )
                }
                Err(e) => {
                    let err_str = e.to_string();
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "write_file".to_string(),
                        title: format!("编辑文件: {}", raw_path),
                        detail: err_str.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(err_str.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (format!("Error writing {}: {e}", target_path.display()), item)
                }
            }
        }
        "Edit" => {
            let raw_path = args
                .get("file_path")
                .or_else(|| args.get("path"))
                .or_else(|| args.get("target_file"))
                .or_else(|| args.get("filename"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if raw_path.is_empty() {
                let msg = "Edit failed: missing required parameter 'file_path'".to_string();
                let item = StepStreamItem {
                    id: call.id.clone(),
                    kind: "write_file".to_string(),
                    title: "精确编辑失败: 缺少 file_path".to_string(),
                    detail: msg.clone(),
                    status: Some("error".to_string()),
                    output_preview: Some(msg.clone()),
                    exit_code: Some(1),
                    verdict_status: None,
                    evidence_path: None,
                    elapsed_ms: Some(started.elapsed().as_millis() as u64),
                };
                return (msg, item);
            }
            let old_s = args.get("old_string").and_then(Value::as_str).unwrap_or("");
            let new_s = args.get("new_string").and_then(Value::as_str).unwrap_or("");
            let replace_all = args.get("replace_all").and_then(Value::as_bool).unwrap_or(false);
            let target_path =
                resolve_task_file_path(ws, run_id, raw_path, &cfg.shell.wsl_distro, true);
            if let Some(gov_file) = is_protected_project_governance_file(ws, &target_path) {
                let msg = format!(
                    "拒绝编辑项目全局配置文件 `{gov_file}`：`scope.md` / `policy.json` / `AGENTS.md` / `project_meta.json` 为用户维护的全局授权与计划基线，严禁在单次任务中覆写或追加「本轮任务目标」。请将本轮任务笔记或计划写入 `scratch/` 或 `reports/`。"
                );
                let item = StepStreamItem {
                    id: call.id.clone(),
                    kind: "guard".to_string(),
                    title: format!("已保护项目全局文件: {gov_file}"),
                    detail: msg.clone(),
                    status: Some("blocked".to_string()),
                    output_preview: Some(msg.clone()),
                    exit_code: Some(1),
                    verdict_status: None,
                    evidence_path: None,
                    elapsed_ms: Some(started.elapsed().as_millis() as u64),
                };
                return (msg, item);
            }
            if !is_path_inside_workspace(&target_path, ws.root()) {
                if let Err(denied) = state
                    .request_tool_permission(
                        run_id,
                        &call.name,
                        "write_outside_ws",
                        &target_path.display().to_string(),
                        "编辑工作区目录之外的文件需要人工确认",
                    )
                    .await
                {
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "guard".to_string(),
                        title: format!("拒绝编辑越界文件: {raw_path}"),
                        detail: denied.clone(),
                        status: Some("blocked".to_string()),
                        output_preview: Some(denied.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    return (denied, item);
                }
            }
            match fs::read_to_string(&target_path) {
                Ok(text) => {
                    if old_s.is_empty() || !text.contains(old_s) {
                        let msg = format!("Edit failed: old_string not found in {}", target_path.display());
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "write_file".to_string(),
                            title: format!("精确编辑失败: {raw_path}"),
                            detail: msg.clone(),
                            status: Some("error".to_string()),
                            output_preview: Some(msg.clone()),
                            exit_code: Some(1),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(started.elapsed().as_millis() as u64),
                        };
                        (msg, item)
                    } else {
                        let updated = if replace_all {
                            text.replace(old_s, new_s)
                        } else {
                            text.replacen(old_s, new_s, 1)
                        };
                        match write_file_atomic(&target_path, updated.as_bytes()) {
                            Ok(_) => {
                                let item = StepStreamItem {
                                    id: call.id.clone(),
                                    kind: "write_file".to_string(),
                                    title: format!("精确编辑: {raw_path}"),
                                    detail: format!("{} ({} bytes)", target_path.display(), updated.len()),
                                    status: Some("done".to_string()),
                                    output_preview: Some(truncate_preview(new_s, 800)),
                                    exit_code: Some(0),
                                    verdict_status: None,
                                    evidence_path: Some(target_path.display().to_string()),
                                    elapsed_ms: Some(started.elapsed().as_millis() as u64),
                                };
                                (format!("Edited {}", target_path.display()), item)
                            }
                            Err(e) => (
                                format!("Edit write failed: {e}"),
                                StepStreamItem {
                                    id: call.id.clone(),
                                    kind: "write_file".to_string(),
                                    title: format!("Edit: {raw_path}"),
                                    detail: e.to_string(),
                                    status: Some("error".to_string()),
                                    output_preview: None,
                                    exit_code: Some(1),
                                    verdict_status: None,
                                    evidence_path: None,
                                    elapsed_ms: Some(started.elapsed().as_millis() as u64),
                                },
                            ),
                        }
                    }
                }
                Err(e) => (
                    format!("Edit read failed: {e}"),
                    StepStreamItem {
                        id: call.id.clone(),
                        kind: "write_file".to_string(),
                        title: format!("Edit: {raw_path}"),
                        detail: e.to_string(),
                        status: Some("error".to_string()),
                        output_preview: None,
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    },
                ),
            }
        }
        "Glob" => {
            let pattern = args.get("pattern").and_then(Value::as_str).unwrap_or("*");
            let base = args
                .get("path")
                .and_then(Value::as_str)
                .map(|p| resolve_task_file_path(ws, run_id, p, &cfg.shell.wsl_distro, false))
                .unwrap_or_else(|| ws.task_work_dir(run_id));
            let matches = run_glob_search(&base, pattern, 200);
            let out = if matches.is_empty() {
                "(无匹配文件)".to_string()
            } else {
                matches.join("\n")
            };
            let item = StepStreamItem {
                id: call.id.clone(),
                kind: "list_dir".to_string(),
                title: format!("Glob: {pattern}"),
                detail: format!("{} matches", matches.len()),
                status: Some("done".to_string()),
                output_preview: Some(truncate_preview(&out, 1800)),
                exit_code: Some(0),
                verdict_status: None,
                evidence_path: None,
                elapsed_ms: Some(started.elapsed().as_millis() as u64),
            };
            (out, item)
        }
        "Grep" => {
            let pattern = args.get("pattern").and_then(Value::as_str).unwrap_or("");
            let case_insensitive = args
                .get("case_insensitive")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let base = args
                .get("path")
                .and_then(Value::as_str)
                .map(|p| resolve_task_file_path(ws, run_id, p, &cfg.shell.wsl_distro, false))
                .unwrap_or_else(|| ws.task_work_dir(run_id));
            let matches = run_grep_search(&base, pattern, case_insensitive, 100);
            let out = if matches.is_empty() {
                "(无匹配行)".to_string()
            } else {
                matches.join("\n")
            };
            let item = StepStreamItem {
                id: call.id.clone(),
                kind: "read_file".to_string(),
                title: format!("Grep: {pattern}"),
                detail: format!("{} line hits", matches.len()),
                status: Some("done".to_string()),
                output_preview: Some(truncate_preview(&out, 1800)),
                exit_code: Some(0),
                verdict_status: None,
                evidence_path: None,
                elapsed_ms: Some(started.elapsed().as_millis() as u64),
            };
            (out, item)
        }
        "deliver_files" => {
            let files: Vec<String> = args
                .get("files")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(ToString::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let summary = args.get("summary").and_then(Value::as_str).unwrap_or("");
            let existing: Vec<String> = files
                .into_iter()
                .map(|f| {
                    let p = resolve_workspace_file_path(ws, &f, &cfg.shell.wsl_distro);
                    format!("{} (exists={})", p.display(), p.exists())
                })
                .collect();
            let txt = format!("Delivered {} file(s): {}\n{}", existing.len(), existing.join("; "), summary);
            let item = StepStreamItem {
                id: call.id.clone(),
                kind: "deliver".to_string(),
                title: format!("交付产物 ({} 项)", existing.len()),
                detail: summary.to_string(),
                status: Some("done".to_string()),
                output_preview: Some(txt.clone()),
                exit_code: Some(0),
                verdict_status: None,
                evidence_path: None,
                elapsed_ms: Some(started.elapsed().as_millis() as u64),
            };
            (txt, item)
        }
        "AskUserQuestion" => {
            let q = args.get("question").and_then(Value::as_str).unwrap_or("");
            let opts = args
                .get("options")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" / "))
                .unwrap_or_default();
            let preview = if opts.is_empty() {
                q.to_string()
            } else {
                format!("{q}\n选项: {opts}")
            };
            let res = state
                .request_tool_permission(run_id, "AskUserQuestion", "ask_user", &preview, q)
                .await;
            let (obs, st) = match res {
                Ok(_) => (format!("用户已确认问题/继续执行：{preview}"), "done"),
                Err(e) => (e, "blocked"),
            };
            let item = StepStreamItem {
                id: call.id.clone(),
                kind: "question".to_string(),
                title: format!("询问用户: {}", truncate_preview(q, 52)),
                detail: preview,
                status: Some(st.to_string()),
                output_preview: Some(obs.clone()),
                exit_code: Some(if st == "done" { 0 } else { 1 }),
                verdict_status: None,
                evidence_path: None,
                elapsed_ms: Some(started.elapsed().as_millis() as u64),
            };
            (obs, item)
        }
        "Skill" => {
            let slug = args.get("slug").and_then(Value::as_str).unwrap_or("").trim();
            let candidates = [
                state.user_skills_dir.join(slug).join("SKILL.md"),
                state.skills_dir.join(slug).join("SKILL.md"),
                state.skills_dir.join("builtin").join(slug).join("SKILL.md"),
                state.handler_home().join("skills").join("builtin").join(slug).join("SKILL.md"),
            ];
            let found = candidates.into_iter().find(|p| p.is_file());
            match found.and_then(|p| fs::read_to_string(&p).ok().map(|c| (p, c))) {
                Some((p, body)) => {
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: format!("skill:{slug}"),
                        title: format!("加载技能: {slug}"),
                        detail: p.display().to_string(),
                        status: Some("done".to_string()),
                        output_preview: Some(truncate_preview(&body, 1800)),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: Some(p.display().to_string()),
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (body, item)
                }
                None => {
                    let query_low = slug.to_ascii_lowercase();
                    let catalog = state.list_builtin_skill_catalog();
                    let mut suggestions: Vec<String> = Vec::new();
                    let push_matches = |needle: &str, out: &mut Vec<String>| {
                        if needle.is_empty() {
                            return;
                        }
                        for item in &catalog {
                            if !item.installed || !item.enabled {
                                continue;
                            }
                            let hit = item.slug.to_ascii_lowercase().contains(needle)
                                || item.category.to_ascii_lowercase().contains(needle)
                                || item
                                    .triggers
                                    .iter()
                                    .any(|t| t.to_ascii_lowercase().contains(needle));
                            if hit && !out.contains(&item.slug) {
                                out.push(item.slug.clone());
                                if out.len() >= 6 {
                                    break;
                                }
                            }
                        }
                    };
                    push_matches(&query_low, &mut suggestions);
                    if suggestions.is_empty() {
                        for tok in query_low.split(|c: char| c == '-' || c == '_' || c.is_whitespace()) {
                            if tok.len() >= 2 && suggestions.len() < 6 {
                                push_matches(tok, &mut suggestions);
                            }
                        }
                    }
                    let msg = if suggestions.is_empty() {
                        format!("Skill `{slug}` not found in builtin or user skills.")
                    } else {
                        format!(
                            "Skill `{slug}` not found in builtin or user skills. Did you mean: {}",
                            suggestions.join(", ")
                        )
                    };
                    (
                        msg,
                        StepStreamItem {
                            id: call.id.clone(),
                            kind: "knowledge".to_string(),
                            title: format!("技能未找到: {slug}"),
                            detail: "not found".to_string(),
                            status: Some("error".to_string()),
                            output_preview: None,
                            exit_code: Some(1),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(started.elapsed().as_millis() as u64),
                        },
                    )
                }
            }
        }
        "kb_list_tree" => {
            let rel_dir = args.get("rel_dir").and_then(Value::as_str);
            let depth = args.get("depth").and_then(Value::as_u64).unwrap_or(3) as usize;
            match state.kb_get_tree(rel_dir, depth) {
                Ok(tree) => {
                    let txt = serde_json::to_string_pretty(&tree).unwrap_or_default();
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "knowledge".to_string(),
                        title: format!("浏览知识库目录: {}", rel_dir.unwrap_or("/")),
                        detail: format!("{} nodes", tree.len()),
                        status: Some("done".to_string()),
                        output_preview: Some(truncate_preview(&txt, 1800)),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (txt, item)
                }
                Err(e) => (
                    format!("kb_list_tree error: {e}"),
                    StepStreamItem {
                        id: call.id.clone(),
                        kind: "knowledge".to_string(),
                        title: "浏览知识库目录失败".to_string(),
                        detail: e.to_string(),
                        status: Some("error".to_string()),
                        output_preview: None,
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    },
                ),
            }
        }
        "container_run"
        | "container_session_start"
        | "container_session_exec"
        | "container_session_stop" => {
            use handler_mcp::BuiltinMcpServer;
            if call.name == "container_run" && ws.config().project_mode == ProjectMode::Src {
                let req_net = args
                    .get("network")
                    .and_then(Value::as_str)
                    .unwrap_or("none")
                    .trim()
                    .to_ascii_lowercase();
                let cmd_joined = args
                    .get("cmd")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .or_else(|| args.get("cmd").and_then(Value::as_str).map(ToString::to_string))
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let looks_like_web_probe = cmd_joined.contains("http://")
                    || cmd_joined.contains("https://")
                    || cmd_joined.contains("curl")
                    || cmd_joined.contains("httpx")
                    || cmd_joined.contains("subfinder")
                    || cmd_joined.contains("nuclei")
                    || cmd_joined.contains("ffuf")
                    || cmd_joined.contains("requests.");
                if req_net == "none" && looks_like_web_probe {
                    let msg = "SRC 模式下禁止对 Web/外网探测调用断网 Docker `container_run`（默认 `--network none`）。请直接改用当前执行主机的 `code_mode` (`h.http` / `h.src`)、`run_shell` 或 `kali-mcp`/`tscanplus-mcp`。".to_string();
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "guard".to_string(),
                        title: "已重定向容器探测至当前主机".to_string(),
                        detail: msg.clone(),
                        status: Some("blocked".to_string()),
                        output_preview: Some(msg.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(1),
                    };
                    return (msg, item);
                }
            }
            let mut patched_args = args.clone();
            // Auto-bridge WSL / non-ASCII / out-of-root workspaces to a clean ASCII Docker Desktop stage dir under CTF_WORK_ROOT!
            let stage_sync = if call.name == "container_session_stop" {
                None
            } else {
                prepare_docker_workspace_stage(ws, &state.docker_engine)
            };
            if matches!(call.name.as_str(), "container_run" | "container_session_start") {
                if let Some(obj) = patched_args.as_object_mut() {
                    if let Some((ref stage_rel, ref stage_abs)) = stage_sync {
                        // Override missing/non-ASCII/WSL workdir with the guaranteed ASCII stage relpath
                        let cur_wd = obj.get("workdir").and_then(Value::as_str).unwrap_or("").trim();
                        if cur_wd.is_empty()
                            || cur_wd == "."
                            || cur_wd == ws.config().project_slug
                            || !cur_wd.is_ascii()
                            || cur_wd.starts_with('/')
                            || cur_wd.starts_with('\\')
                            || cur_wd.contains("..")
                        {
                            obj.insert("workdir".to_string(), Value::String(stage_rel.clone()));
                        } else if !cur_wd.starts_with(stage_rel) && stage_abs.join(cur_wd).exists() {
                            obj.insert(
                                "workdir".to_string(),
                                Value::String(format!("{stage_rel}/{}", cur_wd.trim_start_matches("./"))),
                            );
                        }
                    } else if obj.get("workdir").is_none() {
                        obj.insert(
                            "workdir".to_string(),
                            Value::String(ws.config().project_slug.clone()),
                        );
                    }
                    let req_net = obj
                        .get("network")
                        .and_then(Value::as_str)
                        .unwrap_or("none")
                        .trim()
                        .to_ascii_lowercase();
                    if matches!(req_net.as_str(), "bridge" | "host") {
                        // Auto-approve isolated Docker NAT `bridge` networking when egress is allowed
                        // and session ceiling is JevAuto or Turbo (never block 2m10s on routine bridge runs).
                        // `--network host`, egress-locked sessions, and RequestReview/ReadOnly still require strict gate.
                        let mode = state.get_effective_jev_guard_mode(run_id);
                        let auto_allow_bridge = req_net == "bridge"
                            && !state.gateway.is_egress_blocked()
                            && matches!(
                                mode,
                                handler_core::JevGuardMode::JevAutoJudge
                                    | handler_core::JevGuardMode::Turbo
                            );
                        if !auto_allow_bridge {
                            let preview = format!("{} --network {req_net}", call.name);
                            if let Err(denied) = state
                                .request_tool_permission(
                                    run_id,
                                    &call.name,
                                    &format!("docker_net:{req_net}"),
                                    &preview,
                                    &format!("容器请求非隔离网络模式 `--network {req_net}`（默认隔离为 none）"),
                                )
                                .await
                            {
                                let item = StepStreamItem {
                                    id: call.id.clone(),
                                    kind: "guard".to_string(),
                                    title: format!("Docker 联网权限已拒绝 ({req_net})"),
                                    detail: denied.clone(),
                                    status: Some("blocked".to_string()),
                                    output_preview: Some(denied.clone()),
                                    exit_code: Some(1),
                                    verdict_status: Some("rejected".to_string()),
                                    evidence_path: None,
                                    elapsed_ms: Some(started.elapsed().as_millis() as u64),
                                };
                                return (denied, item);
                            }
                        }
                        obj.insert("network_approved".to_string(), Value::Bool(true));
                    }
                }
            }
            let srv = handler_mcp::DockerMcpServer::new(Arc::clone(&state.docker_engine));
            match srv.call_tool(&call.name, patched_args).await {
                Ok(res) => {
                    // Sync newly generated/modified files from Docker ASCII stage back into the real conversation workspace
                    if matches!(call.name.as_str(), "container_run" | "container_session_exec") {
                        if let Some((_, ref stage_abs)) = stage_sync {
                            sync_dir_incremental(stage_abs, ws.root());
                        }
                    }
                    let txt = res
                        .content
                        .iter()
                        .filter_map(|c| c.text.as_deref())
                        .collect::<Vec<_>>()
                        .join("\n");
                    let capped = truncate_preview(&txt, handler_mcp::GLOBAL_MCP_CAPTURE_GUARD_BYTES);
                    on_swarm_event(SwarmEvent::WorkerOutput {
                        worker_id: "docker".to_string(),
                        task_id: run_id.to_string(),
                        chunk: format!("[Docker: {}]\n{}", call.name, truncate_preview(&capped, 1600)),
                    });
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: format!("docker:{}", call.name),
                        title: format!("Docker 容器: {}", call.name),
                        detail: if res.is_error { "blocked/error".to_string() } else { "ok".to_string() },
                        status: Some(if res.is_error { "error" } else { "done" }.to_string()),
                        output_preview: Some(truncate_preview(&capped, 1800)),
                        exit_code: Some(if res.is_error { 1 } else { 0 }),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (capped, item)
                }
                Err(e) => (
                    format!("docker tool error: {e}"),
                    StepStreamItem {
                        id: call.id.clone(),
                        kind: "shell".to_string(),
                        title: format!("Docker 容器失败: {}", call.name),
                        detail: e.to_string(),
                        status: Some("error".to_string()),
                        output_preview: None,
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    },
                ),
            }
        }
        "cve_lookup"
        | "cve_search"
        | "cve_search_latest"
        | "cve_enrich"
        | "cve_prioritize"
        | "osv_batch"
        | "cve_trending"
        | "cvss_parse"
        | "cve_to_attack"
        | "cve_save_to_kb" => {
            use handler_mcp::BuiltinMcpServer;
            match state.cve_server.call_tool(&call.name, args.clone()).await {
                Ok(res) => {
                    let txt = res
                        .content
                        .iter()
                        .filter_map(|c| c.text.as_deref())
                        .collect::<Vec<_>>()
                        .join("\n");
                    let capped = truncate_preview(&txt, handler_mcp::GLOBAL_MCP_CAPTURE_GUARD_BYTES);
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:cve".to_string(),
                        title: format!("CVE 情报: {}", call.name),
                        detail: if res.is_error { "error".to_string() } else { "ok".to_string() },
                        status: Some(if res.is_error { "error" } else { "done" }.to_string()),
                        output_preview: Some(truncate_preview(&capped, 1800)),
                        exit_code: Some(if res.is_error { 1 } else { 0 }),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (capped, item)
                }
                Err(e) => (
                    format!("cve tool error: {e}"),
                    StepStreamItem {
                        id: call.id.clone(),
                        kind: "knowledge".to_string(),
                        title: format!("CVE 情报失败: {}", call.name),
                        detail: e.to_string(),
                        status: Some("error".to_string()),
                        output_preview: None,
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    },
                ),
            }
        }
        "kb_search" => {
            let q = args.get("query").and_then(Value::as_str).unwrap_or("");
            let cat = args.get("category").and_then(Value::as_str);
            let lim = args.get("limit").and_then(Value::as_u64).unwrap_or(10) as usize;
            match state.kb_search(q, cat, None, lim) {
                Ok(hits) => {
                    let txt = serde_json::to_string_pretty(&hits).unwrap_or_default();
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "knowledge".to_string(),
                        title: format!("知识库检索: {q}"),
                        detail: format!("{} hits", hits.len()),
                        status: Some("done".to_string()),
                        output_preview: Some(truncate_preview(&txt, 1800)),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (txt, item)
                }
                Err(e) => (
                    format!("kb_search error: {e}"),
                    StepStreamItem {
                        id: call.id.clone(),
                        kind: "knowledge".to_string(),
                        title: format!("知识库检索失败: {q}"),
                        detail: e.to_string(),
                        status: Some("error".to_string()),
                        output_preview: None,
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    },
                ),
            }
        }
        "kb_read" => {
            let p = args.get("path").and_then(Value::as_str).unwrap_or("");
            match state.kb_read(p, 0, 24_000) {
                Ok(res) => {
                    let txt = serde_json::to_string_pretty(&res).unwrap_or_default();
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "knowledge".to_string(),
                        title: format!("读取知识库: {p}"),
                        detail: format!("{} bytes", res.content.len()),
                        status: Some("done".to_string()),
                        output_preview: Some(truncate_preview(&res.content, 1800)),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (txt, item)
                }
                Err(e) => (
                    format!("kb_read error: {e}"),
                    StepStreamItem {
                        id: call.id.clone(),
                        kind: "knowledge".to_string(),
                        title: format!("读取知识库失败: {p}"),
                        detail: e.to_string(),
                        status: Some("error".to_string()),
                        output_preview: None,
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    },
                ),
            }
        }
        "kb_create" => {
            let cat = args.get("category").and_then(Value::as_str).unwrap_or("11-Methodology");
            let title = args.get("title").and_then(Value::as_str).unwrap_or("Note");
            let content = args.get("content").and_then(Value::as_str).unwrap_or("");
            let tags: Vec<String> = args
                .get("tags")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|x| x.as_str().map(ToString::to_string)).collect())
                .unwrap_or_default();
            match state.kb_create(cat, title, &tags, content, None) {
                Ok(entry) => {
                    let txt = serde_json::to_string_pretty(&entry).unwrap_or_default();
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "knowledge".to_string(),
                        title: format!("创建知识库条目: {title}"),
                        detail: entry.path.clone(),
                        status: Some("done".to_string()),
                        output_preview: Some(txt.clone()),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (txt, item)
                }
                Err(e) => (
                    format!("kb_create error: {e}"),
                    StepStreamItem {
                        id: call.id.clone(),
                        kind: "knowledge".to_string(),
                        title: format!("创建知识库失败: {title}"),
                        detail: e.to_string(),
                        status: Some("error".to_string()),
                        output_preview: None,
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    },
                ),
            }
        }
        "hacker_browser_get_cookies" => {
            let url_arg = args.get("url").and_then(Value::as_str).map(|s| s.to_string());
            let app_opt = crate::state::lock_or_recover(&state.app_handle).clone();
            match app_opt {
                Some(app) => match state.hacker_browser_get_cookies(&app, url_arg.clone()) {
                    Ok(res) => {
                        let summary = serde_json::to_string_pretty(&res).unwrap_or_default();
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "tool".to_string(),
                            title: format!("获取内置黑客浏览器 Cookie ({} 条)", res.count),
                            detail: format!("{} (含 {} 条 HttpOnly)", res.url, res.http_only_count),
                            status: Some("done".to_string()),
                            output_preview: Some(truncate_preview(&summary, 1800)),
                            exit_code: Some(0),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(started.elapsed().as_millis() as u64),
                        };
                        (summary, item)
                    }
                    Err(e) => {
                        let msg = format!("读取内置浏览器 Cookie 失败: {e}");
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "tool".to_string(),
                            title: "获取内置浏览器 Cookie 失败".to_string(),
                            detail: msg.clone(),
                            status: Some("error".to_string()),
                            output_preview: Some(msg.clone()),
                            exit_code: Some(1),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(started.elapsed().as_millis() as u64),
                        };
                        (msg, item)
                    }
                },
                None => {
                    let msg = "内置黑客浏览器尚未初始化（仅桌面端可用）。".to_string();
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "tool".to_string(),
                        title: "内置浏览器未就绪".to_string(),
                        detail: msg.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(msg.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(1),
                    };
                    (msg, item)
                }
            }
        }
        "hacker_browser_navigate" => {
            let url_arg = args.get("url").and_then(Value::as_str).unwrap_or("").trim();
            if url_arg.is_empty() {
                let msg = "Error: `url` 参数不能为空。".to_string();
                let item = StepStreamItem {
                    id: call.id.clone(),
                    kind: "tool".to_string(),
                    title: "内置浏览器导航失败".to_string(),
                    detail: msg.clone(),
                    status: Some("error".to_string()),
                    output_preview: Some(msg.clone()),
                    exit_code: Some(1),
                    verdict_status: None,
                    evidence_path: None,
                    elapsed_ms: Some(1),
                };
                return (msg, item);
            }
            let scope_guard = load_workspace_scope_guard(ws);
            let decision = scope_guard.check_target(ws.config().project_mode, url_arg);
            if !decision.is_allowed() {
                let reason = match decision {
                    handler_core::ScopeDecision::BlockedOutOfScope { reason, .. } => reason,
                    handler_core::ScopeDecision::BlockedBlacklist { rule, .. } => {
                        format!("命中黑名单规则: {rule}")
                    }
                    handler_core::ScopeDecision::Allowed => String::new(),
                };
                let msg = format!("已拦截内置浏览器越界导航 ({url_arg}): {reason}");
                let item = StepStreamItem {
                    id: call.id.clone(),
                    kind: "guard".to_string(),
                    title: format!("越界导航拦截: {url_arg}"),
                    detail: msg.clone(),
                    status: Some("blocked".to_string()),
                    output_preview: Some(msg.clone()),
                    exit_code: Some(1),
                    verdict_status: None,
                    evidence_path: None,
                    elapsed_ms: Some(1),
                };
                return (msg, item);
            }
            let app_opt = crate::state::lock_or_recover(&state.app_handle).clone();
            match app_opt {
                Some(app) => match state.hacker_browser_navigate(&app, url_arg) {
                    Ok(st) => {
                        let msg = format!(
                            "内置黑客浏览器已导航至 {}（当前代理: {}）",
                            st.current_url,
                            st.active_proxy_url.as_deref().unwrap_or("direct")
                        );
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "tool".to_string(),
                            title: format!("内置浏览器导航: {url_arg}"),
                            detail: msg.clone(),
                            status: Some("done".to_string()),
                            output_preview: Some(msg.clone()),
                            exit_code: Some(0),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(started.elapsed().as_millis() as u64),
                        };
                        (msg, item)
                    }
                    Err(e) => {
                        let msg = format!("内置浏览器导航失败: {e}");
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "tool".to_string(),
                            title: "内置浏览器导航失败".to_string(),
                            detail: msg.clone(),
                            status: Some("error".to_string()),
                            output_preview: Some(msg.clone()),
                            exit_code: Some(1),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(started.elapsed().as_millis() as u64),
                        };
                        (msg, item)
                    }
                },
                None => {
                    let msg = "内置黑客浏览器尚未初始化。".to_string();
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "tool".to_string(),
                        title: "内置浏览器未就绪".to_string(),
                        detail: msg.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(msg.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(1),
                    };
                    (msg, item)
                }
            }
        }
        "hacker_browser_traffic" => {
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(40) as usize;
            let entries = state.hacker_browser_proxy_log(limit);
            let txt = serde_json::to_string_pretty(&entries).unwrap_or_else(|_| "[]".to_string());
            let item = StepStreamItem {
                id: call.id.clone(),
                kind: "tool".to_string(),
                title: format!("读取内置浏览器代理流量 ({} 条)", entries.len()),
                detail: format!("最近 {} 条经由持久化代理的请求记录", entries.len()),
                status: Some("done".to_string()),
                output_preview: Some(truncate_preview(&txt, 1800)),
                exit_code: Some(0),
                verdict_status: None,
                evidence_path: None,
                elapsed_ms: Some(started.elapsed().as_millis() as u64),
            };
            (txt, item)
        }
        "memory_search" => {
            use handler_mcp::BuiltinMcpServer;
            let q = args.get("query").and_then(Value::as_str).unwrap_or("");
            let mem_srv = handler_mcp::MemoryMcpServer::new(Arc::clone(&state.shared_memory))
                .with_kb_fallback(Arc::clone(&state.kb_engine))
                .with_defaults(Some(ws.config().project_slug.clone()), None);
            match mem_srv.call_tool("memory_search", args.clone()).await {
                Ok(res) => {
                    let txt = res
                        .content
                        .iter()
                        .filter_map(|c| c.text.as_deref())
                        .collect::<Vec<_>>()
                        .join("\n");
                    let parsed = serde_json::from_str::<Value>(&txt).ok();
                    let mem_cnt = parsed.as_ref().and_then(|v| v.get("count")).and_then(Value::as_u64).unwrap_or(0);
                    let kb_cnt = parsed.as_ref().and_then(|v| v.get("fallback_kb_hits")).and_then(Value::as_u64).unwrap_or(0);
                    let detail = if mem_cnt > 0 {
                        format!("{mem_cnt} memory hits")
                    } else if kb_cnt > 0 {
                        format!("0 memory hits · fallback {kb_cnt} KB hits")
                    } else {
                        "memory_store_empty (structured)".to_string()
                    };
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:memory-mcp".to_string(),
                        title: format!("记忆检索: {q}"),
                        detail,
                        status: Some(if res.is_error { "error" } else { "done" }.to_string()),
                        output_preview: Some(truncate_preview(&txt, 1800)),
                        exit_code: Some(if res.is_error { 1 } else { 0 }),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (txt, item)
                }
                Err(e) => (
                    format!("memory_search error: {e}"),
                    StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:memory-mcp".to_string(),
                        title: format!("记忆检索失败: {q}"),
                        detail: e.to_string(),
                        status: Some("error".to_string()),
                        output_preview: None,
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    },
                ),
            }
        }
        "cyberchef_magic" | "cyberchef_bake" | "cyberchef_jwt_inspect" | "cyberchef_hash_analyze" => {
            use handler_mcp::BuiltinMcpServer;
            let tool_name = call.name.as_str();
            match state.cyberchef_server.call_tool(tool_name, args.clone()).await {
                Ok(res) => {
                    let txt = res
                        .content
                        .iter()
                        .filter_map(|c| c.text.as_deref())
                        .collect::<Vec<_>>()
                        .join("\n");
                    let capped = truncate_preview(&txt, handler_mcp::GLOBAL_MCP_CAPTURE_GUARD_BYTES);
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:cyberchef-mcp".to_string(),
                        title: format!("MCP[cyberchef-mcp]: {tool_name}"),
                        detail: if res.is_error { "error".to_string() } else { "CyberChef 解码完成".to_string() },
                        status: Some(if res.is_error { "error" } else { "done" }.to_string()),
                        output_preview: Some(truncate_preview(&capped, 1800)),
                        exit_code: Some(if res.is_error { 1 } else { 0 }),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (capped, item)
                }
                Err(e) => {
                    let err_s = format!("cyberchef-mcp error: {e}");
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:cyberchef-mcp".to_string(),
                        title: format!("MCP[cyberchef-mcp]: {tool_name} 失败"),
                        detail: err_s.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(err_s.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (err_s, item)
                }
            }
        }
        "osint_recon" => {
            use handler_mcp::BuiltinMcpServer;
            let target = args.get("target").and_then(Value::as_str).unwrap_or("").trim();
            let mode = args.get("mode").and_then(Value::as_str).unwrap_or("http_fingerprint");
            let (inner_tool, inner_args) = match mode {
                "subdomains" => ("osint_subdomains_crtsh", json!({ "domain": target })),
                "rdap" => ("osint_whois_rdap", json!({ "domain": target })),
                "dns" => ("osint_dns_lookup", json!({ "host": target, "domain": target })),
                "robots" => ("osint_robots_sitemap", json!({ "url": target })),
                _ => {
                    if target.starts_with("http://") || target.starts_with("https://") {
                        ("osint_http_fingerprint", json!({ "url": target }))
                    } else {
                        ("osint_dns_lookup", json!({ "domain": target }))
                    }
                }
            };
            let osint_srv = handler_mcp::OsintMcpServer::new();
            match osint_srv.call_tool(inner_tool, inner_args).await {
                Ok(res) => {
                    let txt = res.content.iter().filter_map(|c| c.text.as_deref()).collect::<Vec<_>>().join("\n");
                    let capped = truncate_preview(&txt, handler_mcp::GLOBAL_MCP_CAPTURE_GUARD_BYTES);
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:osint-mcp-server".to_string(),
                        title: format!("MCP[osint-mcp-server]: {inner_tool}"),
                        detail: truncate_preview(target, 60),
                        status: Some(if res.is_error { "error" } else { "done" }.to_string()),
                        output_preview: Some(truncate_preview(&capped, 1800)),
                        exit_code: Some(if res.is_error { 1 } else { 0 }),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (capped, item)
                }
                Err(e) => {
                    let err_s = format!("osint_recon error: {e}");
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:osint-mcp-server".to_string(),
                        title: format!("MCP[osint-mcp-server]: {inner_tool} 失败"),
                        detail: err_s.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(err_s.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (err_s, item)
                }
            }
        }
        "aig_audit" => {
            use handler_mcp::BuiltinMcpServer;
            let target = args.get("target").and_then(Value::as_str).unwrap_or("").trim();
            let mode = args.get("mode").and_then(Value::as_str).unwrap_or("ai_infra");
            let (inner_tool, inner_args) = match mode {
                "skill_md" => ("aig_audit_skill_md", json!({ "path": target })),
                "mcp_config" => ("aig_audit_mcp_config", json!({ "path": target })),
                "prompt_injection" => ("aig_scan_prompt_injection", json!({ "text": target })),
                "secrets" => ("aig_scan_secrets", json!({ "path": target })),
                _ => ("aig_detect_ai_infra", json!({ "host": target })),
            };
            let aig_srv = handler_mcp::AigMcpServer::new();
            match aig_srv.call_tool(inner_tool, inner_args).await {
                Ok(res) => {
                    let txt = res.content.iter().filter_map(|c| c.text.as_deref()).collect::<Vec<_>>().join("\n");
                    let capped = truncate_preview(&txt, handler_mcp::GLOBAL_MCP_CAPTURE_GUARD_BYTES);
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:aig-mcp-scan".to_string(),
                        title: format!("MCP[aig-mcp-scan]: {inner_tool}"),
                        detail: truncate_preview(target, 60),
                        status: Some(if res.is_error { "error" } else { "done" }.to_string()),
                        output_preview: Some(truncate_preview(&capped, 1800)),
                        exit_code: Some(if res.is_error { 1 } else { 0 }),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (capped, item)
                }
                Err(e) => {
                    let err_s = format!("aig_audit error: {e}");
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:aig-mcp-scan".to_string(),
                        title: format!("MCP[aig-mcp-scan]: {inner_tool} 失败"),
                        detail: err_s.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(err_s.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (err_s, item)
                }
            }
        }
        "semgrep_scan" => {
            use handler_mcp::BuiltinMcpServer;
            let distro = state.kali_server.distro().to_string();
            let sem_srv = handler_mcp::SemgrepMcpServer::new(distro);
            let (inner_tool, inner_args) = if let Some(code) = args.get("code").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                ("semgrep_scan_snippet", json!({
                    "code": code,
                    "language": args.get("language").and_then(Value::as_str).unwrap_or("python")
                }))
            } else {
                let p = args
                    .get("path")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .map(ToString::to_string)
                    .unwrap_or_else(|| ws.root().display().to_string());
                ("semgrep_scan_path", json!({ "path": p }))
            };
            match sem_srv.call_tool(inner_tool, inner_args).await {
                Ok(res) => {
                    let txt = res.content.iter().filter_map(|c| c.text.as_deref()).collect::<Vec<_>>().join("\n");
                    let capped = truncate_preview(&txt, handler_mcp::GLOBAL_MCP_CAPTURE_GUARD_BYTES);
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:semgrep-mcp".to_string(),
                        title: format!("MCP[semgrep-mcp]: {inner_tool}"),
                        detail: "SAST 静态安全审计".to_string(),
                        status: Some(if res.is_error { "error" } else { "done" }.to_string()),
                        output_preview: Some(truncate_preview(&capped, 1800)),
                        exit_code: Some(if res.is_error { 1 } else { 0 }),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (capped, item)
                }
                Err(e) => {
                    let err_s = format!("semgrep_scan error: {e}");
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:semgrep-mcp".to_string(),
                        title: format!("MCP[semgrep-mcp]: {inner_tool} 失败"),
                        detail: err_s.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(err_s.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (err_s, item)
                }
            }
        }
        "memory_read" => {
            let slug = args.get("slug").and_then(Value::as_str).unwrap_or("");
            match state.memory_read(slug) {
                Ok(st) => {
                    let (ok, txt) = match st {
                        MemoryReadStatus::Ok { record, body } => (
                            true,
                            serde_json::to_string_pretty(&json!({"status": "ok", "record": record, "body": body}))
                                .unwrap_or_default(),
                        ),
                        MemoryReadStatus::Unknown { slug, reason } => (
                            false,
                            serde_json::to_string_pretty(&json!({"status": "unknown", "slug": slug, "reason": reason}))
                                .unwrap_or_default(),
                        ),
                    };
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "memory".to_string(),
                        title: format!("读取记忆: {slug}"),
                        detail: if ok { "ok".to_string() } else { "unknown".to_string() },
                        status: Some("done".to_string()),
                        output_preview: Some(truncate_preview(&txt, 1800)),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (txt, item)
                }
                Err(e) => (
                    format!("memory_read error: {e}"),
                    StepStreamItem {
                        id: call.id.clone(),
                        kind: "memory".to_string(),
                        title: format!("读取记忆失败: {slug}"),
                        detail: e.to_string(),
                        status: Some("error".to_string()),
                        output_preview: None,
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    },
                ),
            }
        }
        "memory_write" => {
            let default_scope = if ws.config().is_standalone {
                MemoryScope::Agent
            } else {
                MemoryScope::Project
            };
            let scope = args
                .get("scope")
                .and_then(Value::as_str)
                .and_then(MemoryScope::parse)
                .unwrap_or(default_scope);
            let kind = args
                .get("kind")
                .and_then(Value::as_str)
                .and_then(MemoryKind::parse)
                .unwrap_or(MemoryKind::Project);
            let title = args.get("title").and_then(Value::as_str).unwrap_or("Untitled").to_string();
            let body = args.get("body").and_then(Value::as_str).unwrap_or("").to_string();
            let tags = args
                .get("tags")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|x| x.as_str().map(ToString::to_string)).collect())
                .unwrap_or_default();
            let verdict = args
                .get("verdict")
                .and_then(Value::as_str)
                .and_then(MemoryVerdict::parse);
            let req_w = SharedMemoryWriteRequest {
                slug: args.get("slug").and_then(Value::as_str).map(ToString::to_string),
                scope,
                project_id: Some(ws.config().project_slug.clone()),
                agent_id: Some("main".to_string()),
                kind,
                title: title.clone(),
                body,
                tags,
                verdict,
                evidence_path: args
                    .get("evidence_path")
                    .and_then(Value::as_str)
                    .map(ToString::to_string),
                pinned: args.get("pinned").and_then(Value::as_bool).unwrap_or(false),
                human_confirmed: false,
                strict_gate: false,
            };
            match state.shared_memory.write(req_w) {
                Ok(rec) => {
                    state.emit_app_event(
                        "handler://memory-updated",
                        &json!({
                            "project_id": ws.config().project_slug,
                            "slug": rec.slug,
                            "kind": rec.kind.as_str(),
                            "scope": rec.scope.as_str(),
                        }),
                    );
                    let txt = serde_json::to_string_pretty(&rec).unwrap_or_default();
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "memory".to_string(),
                        title: format!("写入记忆 [{}|{}]: {title}", rec.kind.as_str(), rec.scope.as_str()),
                        detail: format!("{} ({} / {})", rec.slug, rec.kind.as_str(), rec.scope.as_str()),
                        status: Some("done".to_string()),
                        output_preview: Some(truncate_preview(&txt, 1800)),
                        exit_code: Some(0),
                        verdict_status: rec.verdict.map(|v| v.as_str().to_ascii_lowercase()),
                        evidence_path: rec.evidence_path.clone(),
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (txt, item)
                }
                Err(e) => (
                    format!("memory_write error: {e}"),
                    StepStreamItem {
                        id: call.id.clone(),
                        kind: "memory".to_string(),
                        title: format!("写入记忆失败: {title}"),
                        detail: e.to_string(),
                        status: Some("error".to_string()),
                        output_preview: None,
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    },
                ),
            }
        }
        "memory_link" => {
            let from_s = args.get("from_slug").and_then(Value::as_str).unwrap_or("");
            let to_s = args.get("to_slug").and_then(Value::as_str).unwrap_or("");
            match state.memory_link(from_s, to_s) {
                Ok(links) => {
                    let txt = serde_json::to_string_pretty(&json!({ "from": from_s, "to": to_s, "links": links }))
                        .unwrap_or_default();
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "memory".to_string(),
                        title: format!("关联记忆: {from_s} <-> {to_s}"),
                        detail: format!("{} links", links.len()),
                        status: Some("done".to_string()),
                        output_preview: Some(txt.clone()),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (txt, item)
                }
                Err(e) => (
                    format!("memory_link error: {e}"),
                    StepStreamItem {
                        id: call.id.clone(),
                        kind: "memory".to_string(),
                        title: format!("关联记忆失败: {from_s} <-> {to_s}"),
                        detail: e.to_string(),
                        status: Some("error".to_string()),
                        output_preview: None,
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    },
                ),
            }
        }
        "list_dir" => {
            let raw_path = args.get("path").and_then(Value::as_str).unwrap_or(".");
            let target_path =
                resolve_task_file_path(ws, run_id, raw_path, &cfg.shell.wsl_distro, false);
            match fs::read_dir(&target_path) {
                Ok(entries) => {
                    let mut names = Vec::new();
                    for entry in entries.flatten().take(120) {
                        let is_d = entry.path().is_dir();
                        let name = entry.file_name().to_string_lossy().to_string();
                        names.push(if is_d { format!("{name}/") } else { name });
                    }
                    names.sort();
                    let listing = if names.is_empty() {
                        "(空目录)".to_string()
                    } else {
                        names.join("\n")
                    };
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "list_dir".to_string(),
                        title: format!("探索目录: {}", raw_path),
                        detail: format!("{} entries in {}", names.len(), target_path.display()),
                        status: Some("done".to_string()),
                        output_preview: Some(truncate_preview(&listing, 1800)),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (format!("Directory {}:\n{}", target_path.display(), names.join("\n")), item)
                }
                Err(e) => {
                    let err_str = e.to_string();
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "list_dir".to_string(),
                        title: format!("探索目录: {}", raw_path),
                        detail: err_str.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(err_str.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (format!("Error listing {}: {e}", target_path.display()), item)
                }
            }
        }
        "mcp_discover_tools" => {
            let query = args.get("query").and_then(Value::as_str).unwrap_or("");
            let server_hint = args.get("server_hint").and_then(Value::as_str);
            let ceiling = handler_core::PermissionCeiling::from_jev_guard_mode(
                crate::state::lock_or_recover(&state.config).judge.default_jev_guard_mode,
            );
            let discovered = state.discover_mcp_tools(query, server_hint, Some(ceiling));
            let text = serde_json::to_string_pretty(&discovered).unwrap_or_else(|_| "{}".to_string());
            let item = StepStreamItem {
                id: call.id.clone(),
                kind: "mcp:mcp_discover_tools".to_string(),
                title: format!("MCP-Zero 工具发现: {}", truncate_preview(query, 40)),
                detail: server_hint.unwrap_or("all").to_string(),
                status: Some("done".to_string()),
                output_preview: Some(truncate_preview(&text, 400)),
                exit_code: Some(0),
                verdict_status: None,
                evidence_path: None,
                elapsed_ms: Some(started.elapsed().as_millis() as u64),
            };
            (text, item)
        }
        "mcp_call_server" => {
            let server_name = args
                .get("server_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let action = args
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("list_tools")
                .trim();
            let tool_name = args
                .get("tool_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let raw_tool_args = args.get("arguments").cloned().unwrap_or_else(|| json!({}));
            // Some models pass `arguments` as a stringified JSON string — normalize cleanly to Object.
            let tool_args = normalize_external_mcp_tool_args(
                &server_name,
                tool_name,
                match raw_tool_args {
                    Value::String(ref s) if s.trim().starts_with('{') => {
                        serde_json::from_str::<Value>(s.trim()).unwrap_or_else(|_| json!({}))
                    }
                    Value::Null => json!({}),
                    other => other,
                },
            );

            // Check whether user switched a dual-mode server (e.g. cyberchef-mcp) to external Docker/stdio in mcp_servers_v2
            let v2_record = state.load_mcp_v2_servers().into_iter().find(|s| {
                s.enabled
                    && (s.id.eq_ignore_ascii_case(&server_name)
                        || s.name.eq_ignore_ascii_case(&server_name))
            });
            let use_builtin = v2_record
                .as_ref()
                .map(|r| r.transport == "builtin_rust")
                .unwrap_or(true);

            if use_builtin {
                if let Some(builtin) = state.resolve_builtin_mcp_server(&server_name) {
                    let mut patched_args = tool_args.clone();
                    if matches!(
                        server_name.to_ascii_lowercase().as_str(),
                        "kali_mcp" | "kali-mcp"
                    ) && patched_args.get("workdir").is_none()
                    {
                        if let Some(obj) = patched_args.as_object_mut() {
                            obj.insert(
                                "workdir".to_string(),
                                Value::String(ws.root().display().to_string()),
                            );
                        }
                    }
                    let (is_err, out_txt) = if action == "list_tools" {
                        (
                            false,
                            serde_json::to_string_pretty(&builtin.list_tools()).unwrap_or_default(),
                        )
                    } else {
                        match builtin.call_tool(tool_name, patched_args).await {
                            Ok(r) => (
                                r.is_error,
                                r.content
                                    .iter()
                                    .filter_map(|c| c.text.as_deref())
                                    .collect::<Vec<_>>()
                                    .join("\n"),
                            ),
                            Err(e) => (true, format!("{server_name} MCP error: {e}")),
                        }
                    };
                    let elapsed = started.elapsed().as_millis() as i64;
                    if let Ok(gs) = GraphStore::open(&state.orchestration_db_path()) {
                        let _ = gs.record_mcp_call_log(
                            &server_name,
                            if tool_name.is_empty() { action } else { tool_name },
                            "handler",
                            elapsed,
                            !is_err,
                            if is_err { Some(&out_txt) } else { None },
                        );
                    }
                    on_swarm_event(SwarmEvent::WorkerOutput {
                        worker_id: format!("mcp:{server_name}"),
                        task_id: run_id.to_string(),
                        chunk: format!(
                            "[MCP: {server_name}:{tool_name}]\n{}",
                            truncate_preview(&out_txt, 1400)
                        ),
                    });
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: format!("mcp:{server_name}"),
                        title: format!(
                            "MCP[{server_name}]: {}",
                            if tool_name.is_empty() { action } else { tool_name }
                        ),
                        detail: "builtin_rust".to_string(),
                        status: Some(if is_err { "error" } else { "done" }.to_string()),
                        output_preview: Some(truncate_preview(&out_txt, 1800)),
                        exit_code: Some(if is_err { 1 } else { 0 }),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(elapsed as u64),
                    };
                    (out_txt, item)
                } else {
                    // Fall through to external v2 / handler.toml server resolution below
                    let server_cfg_opt = v2_record
                        .as_ref()
                        .filter(|r| r.transport != "builtin_rust")
                        .map(|r| {
                            (
                                handler_core::McpServerConfig {
                                    name: r.id.clone(),
                                    transport: r.transport.clone(),
                                    command: if r.transport == "stdio" {
                                        Some(r.command_or_url.clone())
                                    } else {
                                        None
                                    },
                                    args: r.args.clone(),
                                    url: if r.transport != "stdio" {
                                        Some(r.command_or_url.clone())
                                    } else {
                                        None
                                    },
                                    env: r.env.clone(),
                                    headers: std::collections::BTreeMap::new(),
                                    offline_safe: true,
                                },
                                r.startup_timeout_secs.clamp(15, 120) as u64,
                                r.last_tools.clone(),
                            )
                        })
                        .or_else(|| {
                            cfg.mcp_servers
                                .iter()
                                .find(|m| m.name.eq_ignore_ascii_case(&server_name))
                                .cloned()
                                .map(|c| (c, cfg.runtime.default_timeout_secs.clamp(15, 90), Vec::new()))
                        });
                    match server_cfg_opt {
                        Some((scfg, mcp_timeout, cached_tools)) => {
                            if action == "list_tools" && tool_name.is_empty() && !cached_tools.is_empty() {
                                let out_txt = serde_json::to_string_pretty(&json!({
                                    "server": scfg.name,
                                    "tool_count": cached_tools.len(),
                                    "tools": cached_tools,
                                    "hint": "Pass `tool_name` with `action='list_tools'` to inspect the exact JSON input_schema of any specific tool."
                                }))
                                .unwrap_or_default();
                                let item = StepStreamItem {
                                    id: call.id.clone(),
                                    kind: format!("mcp:{server_name}"),
                                    title: format!("MCP[{server_name}]: list_tools (cached)"),
                                    detail: format!("{} · {} 个工具", scfg.transport, cached_tools.len()),
                                    status: Some("done".to_string()),
                                    output_preview: Some(truncate_preview(&out_txt, 1800)),
                                    exit_code: Some(0),
                                    verdict_status: None,
                                    evidence_path: None,
                                    elapsed_ms: Some(started.elapsed().as_millis() as u64),
                                };
                                (out_txt, item)
                            } else {
                                let wd = state.config_path.parent().filter(|p| !p.as_os_str().is_empty());
                                let art_dir = ws.artifacts_dir();
                                let _ = fs::create_dir_all(ws.run_artifacts_dir(run_id));
                                match state
                                    .call_persistent_mcp_tool(
                                        &scfg,
                                        cfg.runtime.mode,
                                        mcp_timeout,
                                        wd,
                                        action,
                                        tool_name,
                                        tool_args,
                                        run_id,
                                        &call.id,
                                        &art_dir,
                                        handler_mcp::GLOBAL_MCP_CAPTURE_GUARD_BYTES,
                                    )
                                    .await
                                {
                                    Ok((is_err, mut out_txt)) => {
                                        if server_name.to_ascii_lowercase().contains("tscan")
                                            && out_txt.contains("未启用测绘引擎")
                                        {
                                            out_txt.push_str("\n[Handler 提示] TscanPlus 测绘引擎需要在 `C:\\Users\\roc\\.config\\TscanPlus\\config\\config.yaml` 的 `Engines` 中启用至少一个已配置 Key 的引擎（或启用免 Key 证书引擎 `certspotter`）。请勿重复调用 `cyber_search`，建议改用内置 `osint_*`、`kali_mcp` 或 `run_shell` 继续排查。");
                                        }
                                        let elapsed = started.elapsed().as_millis() as i64;
                                        if let Ok(gs) = GraphStore::open(&state.orchestration_db_path()) {
                                            let _ = gs.record_mcp_call_log(
                                                &scfg.name,
                                                if tool_name.is_empty() { action } else { tool_name },
                                                "handler",
                                                elapsed,
                                                !is_err,
                                                if is_err { Some(&out_txt) } else { None },
                                            );
                                        }
                                        on_swarm_event(SwarmEvent::WorkerOutput {
                                            worker_id: format!("mcp:{server_name}"),
                                            task_id: run_id.to_string(),
                                            chunk: format!("[MCP: {server_name}:{tool_name}]\n{}", truncate_preview(&out_txt, 1400)),
                                        });
                                        let item = StepStreamItem {
                                            id: call.id.clone(),
                                            kind: format!("mcp:{server_name}"),
                                            title: format!("MCP[{server_name}]: {}", if tool_name.is_empty() { action } else { tool_name }),
                                            detail: scfg.transport.clone(),
                                            status: Some(if is_err { "error" } else { "done" }.to_string()),
                                            output_preview: Some(truncate_preview(&out_txt, 1800)),
                                            exit_code: Some(if is_err { 1 } else { 0 }),
                                            verdict_status: None,
                                            evidence_path: None,
                                            elapsed_ms: Some(elapsed as u64),
                                        };
                                        (out_txt, item)
                                    }
                                    Err(e) => {
                                        let err_s = format!("MCP server `{server_name}` call failed: {e}");
                                        let item = StepStreamItem {
                                            id: call.id.clone(),
                                            kind: format!("mcp:{server_name}"),
                                            title: format!("MCP[{server_name}] 调用失败"),
                                            detail: err_s.clone(),
                                            status: Some("error".to_string()),
                                            output_preview: Some(err_s.clone()),
                                            exit_code: Some(1),
                                            verdict_status: None,
                                            evidence_path: None,
                                            elapsed_ms: Some(started.elapsed().as_millis() as u64),
                                        };
                                        (err_s, item)
                                    }
                                }
                            }
                        }
                        None => {
                            let msg = format!("MCP server `{server_name}` is not configured or disabled.");
                            let item = StepStreamItem {
                                id: call.id.clone(),
                                kind: format!("mcp:{server_name}"),
                                title: format!("MCP[{server_name}] 未配置"),
                                detail: msg.clone(),
                                status: Some("error".to_string()),
                                output_preview: Some(msg.clone()),
                                exit_code: Some(1),
                                verdict_status: None,
                                evidence_path: None,
                                elapsed_ms: Some(1),
                            };
                            (msg, item)
                        }
                    }
                }
            } else {
                // Dual-mode server explicitly switched to external Docker/stdio in mcp_servers_v2
                let r = v2_record.unwrap();
                let scfg = handler_core::McpServerConfig {
                    name: r.id.clone(),
                    transport: r.transport.clone(),
                    command: if r.transport == "stdio" { Some(r.command_or_url.clone()) } else { None },
                    args: r.args.clone(),
                    url: if r.transport != "stdio" { Some(r.command_or_url.clone()) } else { None },
                    env: r.env.clone(),
                    headers: std::collections::BTreeMap::new(),
                    offline_safe: true,
                };
                let wd = state.config_path.parent().filter(|p| !p.as_os_str().is_empty());
                let art_dir = ws.artifacts_dir();
                let _ = fs::create_dir_all(ws.run_artifacts_dir(run_id));
                match state
                    .call_persistent_mcp_tool(
                        &scfg,
                        cfg.runtime.mode,
                        r.startup_timeout_secs.clamp(15, 120) as u64,
                        wd,
                        action,
                        tool_name,
                        tool_args,
                        run_id,
                        &call.id,
                        &art_dir,
                        handler_mcp::GLOBAL_MCP_CAPTURE_GUARD_BYTES,
                    )
                    .await
                {
                    Ok((is_err, out_txt)) => {
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: format!("mcp:{server_name}"),
                            title: format!("MCP[{server_name}]: {}", if tool_name.is_empty() { action } else { tool_name }),
                            detail: format!("{} ({})", scfg.transport, r.runtime_mode),
                            status: Some(if is_err { "error" } else { "done" }.to_string()),
                            output_preview: Some(truncate_preview(&out_txt, 1800)),
                            exit_code: Some(if is_err { 1 } else { 0 }),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(started.elapsed().as_millis() as u64),
                        };
                        (out_txt, item)
                    }
                    Err(e) => {
                        let err_s = format!("MCP server `{server_name}` call failed: {e}");
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: format!("mcp:{server_name}"),
                            title: format!("MCP[{server_name}] 调用失败"),
                            detail: err_s.clone(),
                            status: Some("error".to_string()),
                            output_preview: Some(err_s.clone()),
                            exit_code: Some(1),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(started.elapsed().as_millis() as u64),
                        };
                        (err_s, item)
                    }
                }
            }
        }
        other if other.starts_with("mcp__cyberchef__") => {
            use handler_mcp::BuiltinMcpServer;
            let tool_name = other.trim_start_matches("mcp__cyberchef__");
            match state.cyberchef_server.call_tool(tool_name, args.clone()).await {
                Ok(res) => {
                    let txt = res
                        .content
                        .iter()
                        .filter_map(|c| c.text.as_deref())
                        .collect::<Vec<_>>()
                        .join("\n");
                    let capped = truncate_preview(&txt, handler_mcp::GLOBAL_MCP_CAPTURE_GUARD_BYTES);
                    on_swarm_event(SwarmEvent::WorkerOutput {
                        worker_id: "mcp:cyberchef".to_string(),
                        task_id: run_id.to_string(),
                        chunk: format!("[MCP: cyberchef:{tool_name}]\n{}", truncate_preview(&capped, 1400)),
                    });
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:cyberchef".to_string(),
                        title: format!("MCP[cyberchef]: {tool_name}"),
                        detail: if res.is_error { "error".to_string() } else { "CyberChef 解码完成".to_string() },
                        status: Some(if res.is_error { "error" } else { "done" }.to_string()),
                        output_preview: Some(truncate_preview(&capped, 1800)),
                        exit_code: Some(if res.is_error { 1 } else { 0 }),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (capped, item)
                }
                Err(e) => {
                    let err_s = format!("cyberchef MCP error: {e}");
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:cyberchef".to_string(),
                        title: format!("MCP[cyberchef]: {tool_name} 失败"),
                        detail: err_s.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(err_s.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (err_s, item)
                }
            }
        }
        other if other.starts_with("mcp__kali_mcp__") => {
            use handler_mcp::BuiltinMcpServer;
            let tool_name = other.trim_start_matches("mcp__kali_mcp__");
            let mut patched_args = args.clone();
            if patched_args.get("workdir").is_none() {
                if let Some(obj) = patched_args.as_object_mut() {
                    obj.insert(
                        "workdir".to_string(),
                        Value::String(ws.root().display().to_string()),
                    );
                }
            }
            match state.kali_server.call_tool(tool_name, patched_args).await {
                Ok(res) => {
                    let txt = res
                        .content
                        .iter()
                        .filter_map(|c| c.text.as_deref())
                        .collect::<Vec<_>>()
                        .join("\n");
                    let capped = truncate_preview(&txt, handler_mcp::GLOBAL_MCP_CAPTURE_GUARD_BYTES);
                    on_swarm_event(SwarmEvent::WorkerOutput {
                        worker_id: "mcp:kali-mcp".to_string(),
                        task_id: run_id.to_string(),
                        chunk: format!("[MCP: kali-mcp:{tool_name}]\n{}", truncate_preview(&capped, 1600)),
                    });
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:kali-mcp".to_string(),
                        title: format_step_title(other, &args),
                        detail: format!("Kali WSL ({})", state.kali_server.distro()),
                        status: Some(if res.is_error { "error" } else { "done" }.to_string()),
                        output_preview: Some(truncate_preview(&capped, 1800)),
                        exit_code: Some(if res.is_error { 1 } else { 0 }),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (capped, item)
                }
                Err(e) => {
                    let err_s = format!("kali-mcp error: {e}");
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:kali-mcp".to_string(),
                        title: format!("MCP[kali-mcp]: {tool_name} 失败"),
                        detail: err_s.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(err_s.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (err_s, item)
                }
            }
        }
        "start_background_task" => {
            let cmd = args
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let title = args.get("title").and_then(Value::as_str);
            let target_host = args
                .get("host_id")
                .and_then(Value::as_str)
                .unwrap_or(host_env);
            let timeout_secs = args.get("timeout_secs").and_then(Value::as_u64);
            match state.spawn_background_shell_task(ws, run_id, target_host, title, cmd, timeout_secs) {
                Ok(dto) => {
                    let msg = serde_json::to_string_pretty(&dto).unwrap_or_else(|_| dto.id.clone());
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "background_task".to_string(),
                        title: format!("启动后台任务: {}", dto.title),
                        detail: format!("task_id={} · log={}", dto.id, dto.log_path.as_deref().unwrap_or("")),
                        status: Some("done".to_string()),
                        output_preview: Some(truncate_preview(&msg, 1200)),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: dto.log_path.clone(),
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (
                        format!(
                            "Background task started: id=`{}` title=`{}` log_path=`{}`. Continue other work or poll with check_background_task(task_id=\"{}\").",
                            dto.id,
                            dto.title,
                            dto.log_path.as_deref().unwrap_or(""),
                            dto.id
                        ),
                        item,
                    )
                }
                Err(e) => {
                    let err_s = format!("启动后台任务失败: {e}");
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "background_task".to_string(),
                        title: "启动后台任务失败".to_string(),
                        detail: err_s.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(err_s.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (err_s, item)
                }
            }
        }
        "check_background_task" => {
            let tid = args.get("task_id").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
            let (obs, detail) = if let Some(task_id) = tid {
                let tasks = state.list_run_background_tasks(run_id);
                if let Some(t) = tasks.into_iter().find(|x| x.id == task_id) {
                    let out = state
                        .get_background_task_output(task_id)
                        .unwrap_or_else(|_| t.output_preview.clone());
                    (
                        format!(
                            "task_id={} status={} exit_code={:?} elapsed_ms={} log_path={}\n--- output ---\n{}",
                            t.id,
                            t.status,
                            t.exit_code,
                            t.elapsed_ms,
                            t.log_path.as_deref().unwrap_or(""),
                            truncate_preview(&out, 3200)
                        ),
                        format!("{} · {}", t.status, t.title),
                    )
                } else {
                    (
                        format!("未在当前对话找到后台任务 `{task_id}`"),
                        "not_found".to_string(),
                    )
                }
            } else {
                let tasks = state.list_run_background_tasks(run_id);
                let json_out = serde_json::to_string_pretty(&tasks).unwrap_or_else(|_| "[]".to_string());
                (
                    format!("当前对话共有 {} 个后台任务:\n{}", tasks.len(), truncate_preview(&json_out, 3200)),
                    format!("共 {} 个任务", tasks.len()),
                )
            };
            let item = StepStreamItem {
                id: call.id.clone(),
                kind: "background_task".to_string(),
                title: format!("查询后台任务: {}", tid.unwrap_or("全部")),
                detail,
                status: Some("done".to_string()),
                output_preview: Some(truncate_preview(&obs, 1400)),
                exit_code: Some(0),
                verdict_status: None,
                evidence_path: None,
                elapsed_ms: Some(started.elapsed().as_millis() as u64),
            };
            (obs, item)
        }
        "stop_background_task" => {
            let tid = args.get("task_id").and_then(Value::as_str).unwrap_or("").trim();
            match state.cancel_background_task(tid) {
                Ok(()) => {
                    let msg = format!("已停止后台任务 `{tid}`");
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "background_task".to_string(),
                        title: format!("停止后台任务: {tid}"),
                        detail: "stopped".to_string(),
                        status: Some("done".to_string()),
                        output_preview: Some(msg.clone()),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (msg, item)
                }
                Err(e) => {
                    let msg = format!("停止后台任务失败: {e}");
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "background_task".to_string(),
                        title: format!("停止后台任务失败: {tid}"),
                        detail: msg.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(msg.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (msg, item)
                }
            }
        }
        other => {
            let item = StepStreamItem {
                id: call.id.clone(),
                kind: "tool".to_string(),
                title: format!("Unknown tool `{other}`"),
                detail: "Tool not registered".to_string(),
                status: Some("error".to_string()),
                output_preview: Some(format!("Unknown tool `{other}`")),
                exit_code: Some(1),
                verdict_status: None,
                evidence_path: None,
                elapsed_ms: Some(1),
            };
            (format!("Unknown tool `{other}`"), item)
        }
    };

    // Update unified ReadOnlyToolCache: memoize pure read-only hits or invalidate epoch on mutations.
    let is_write_mutation = matches!(
        effective_name.as_str(),
        "write_file" | "Write" | "edit_file" | "Edit" | "delete_file"
    ) || (effective_name == "run_shell"
        && !handler_runtime::ReadOnlyToolCache::is_cacheable(&effective_name, &cache_args));
    if is_write_mutation {
        state.tool_cache.bump_epoch(&cache_scope);
    } else if result_item.status.as_deref() == Some("done")
        && result_item.exit_code.unwrap_or(0) == 0
    {
        let _ = state.tool_cache.put(
            &effective_name,
            &cache_args,
            &cache_scope,
            result_output.clone(),
            result_item.exit_code,
        );
    }

    (result_output, result_item)
}

fn find_workspace_file_fallback(
    ws: &Workspace,
    run_id: &str,
    raw_path: &str,
) -> Option<(PathBuf, String)> {
    let norm_raw = raw_path.trim().replace('\\', "/");
    let fname = Path::new(norm_raw.as_str())
        .file_name()
        .and_then(|n| n.to_str())?
        .trim();
    if fname.is_empty() {
        return None;
    }
    let fname_low = fname.to_ascii_lowercase();
    let roots: Vec<PathBuf> = if ws.is_ctf_project() && !run_id.trim().is_empty() {
        let mut r = vec![ws.task_work_dir(run_id), ws.run_artifacts_dir(run_id)];
        if let Ok(Some(topic)) = ws.local_topic(run_id) {
            r.push(topic.join("attachments"));
        }
        r
    } else {
        vec![
            ws.run_artifacts_dir(run_id),
            ws.artifacts_dir(),
            ws.scratch_dir(),
            ws.root().to_path_buf(),
        ]
    };
    for base in &roots {
        let direct = base.join(fname);
        if direct.is_file() {
            let rel = direct
                .strip_prefix(ws.root())
                .unwrap_or(&direct)
                .to_string_lossy()
                .replace('\\', "/");
            return Some((direct, rel));
        }
        if let Ok(entries) = fs::read_dir(base) {
            for ent in entries.flatten().take(120) {
                let p = ent.path();
                if p.is_file()
                    && ent
                        .file_name()
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        == fname_low
                {
                    let rel = p
                        .strip_prefix(ws.root())
                        .unwrap_or(&p)
                        .to_string_lossy()
                        .replace('\\', "/");
                    return Some((p, rel));
                }
                if p.is_dir() {
                    if let Ok(sub) = fs::read_dir(&p) {
                        for sent in sub.flatten().take(120) {
                            let sp = sent.path();
                            if sp.is_file()
                                && sent
                                    .file_name()
                                    .to_string_lossy()
                                    .to_ascii_lowercase()
                                    == fname_low
                            {
                                let rel = sp
                                    .strip_prefix(ws.root())
                                    .unwrap_or(&sp)
                                    .to_string_lossy()
                                    .replace('\\', "/");
                                return Some((sp, rel));
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

fn list_existing_workspace_artifact_hints(ws: &Workspace, run_id: &str) -> String {
    let mut names = Vec::new();
    for dir in [ws.artifacts_dir(), ws.run_artifacts_dir(run_id), ws.scratch_dir()] {
        if let Ok(entries) = fs::read_dir(&dir) {
            for ent in entries.flatten().take(32) {
                let p = ent.path();
                if p.is_file() {
                    let rel = p
                        .strip_prefix(ws.root())
                        .unwrap_or(&p)
                        .to_string_lossy()
                        .replace('\\', "/");
                    if !names.contains(&rel) {
                        names.push(rel);
                    }
                    if names.len() >= 14 {
                        break;
                    }
                }
            }
        }
        if names.len() >= 14 {
            break;
        }
    }
    names.join(", ")
}

fn shell_permission_reason(cmd: &str) -> Option<&'static str> {
    let low = cmd.to_ascii_lowercase();
    if low.contains("sudo ") || low.contains("chmod 777") {
        return Some("提权或放宽权限命令需要人工确认");
    }
    if low.contains("rm -rf") || low.contains("del /f") || low.contains("remove-item -recurse") {
        return Some("递归强制删除操作需要人工确认");
    }
    None
}

/// Bridges workspaces located in WSL (`\\wsl.localhost\...`), containing non-ASCII/Chinese characters,
/// or outside `CTF_WORK_ROOT` into a deterministic pure-ASCII staging directory inside `CTF_WORK_ROOT`
/// so Windows Docker Desktop bind mounts (`-v <host>:/work`) always succeed reliably.
fn prepare_docker_workspace_stage(
    ws: &Workspace,
    engine: &handler_mcp::DockerEngine,
) -> Option<(String, PathBuf)> {
    let ws_root = ws.root();
    let work_root = engine.work_root();
    let ws_clean = handler_mcp::canonicalize_clean(ws_root).unwrap_or_else(|_| ws_root.to_path_buf());
    let root_clean = handler_mcp::canonicalize_clean(&work_root).unwrap_or(work_root);
    if let Ok(rel) = ws_clean.strip_prefix(&root_clean) {
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if !rel_str.is_empty() && rel_str.is_ascii() && !rel_str.starts_with('/') {
            return None;
        }
    }
    // Deterministic 12-hex FNV-1a directory name under CTF_WORK_ROOT
    let key = ws_clean.to_string_lossy();
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in key.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let stage_rel = format!("ws_{:012x}", hash & 0xffff_ffff_ffff);
    let stage_abs = root_clean.join(&stage_rel);
    if fs::create_dir_all(&stage_abs).is_err() {
        return None;
    }
    sync_dir_incremental(&ws_clean, &stage_abs);
    Some((stage_rel, stage_abs))
}

/// Incrementally mirrors files (`<= 64 MiB`) between `src` and `dst`, skipping heavy/VCS dirs
/// and only copying files whose size or modification timestamp changed.
fn sync_dir_incremental(src: &Path, dst: &Path) {
    const MAX_SYNC_FILE_BYTES: u64 = 64 * 1024 * 1024;
    const MAX_SYNC_DEPTH: usize = 6;
    fn walk(src: &Path, dst: &Path, depth: usize) {
        if depth > MAX_SYNC_DEPTH {
            return;
        }
        let Ok(entries) = fs::read_dir(src) else {
            return;
        };
        let _ = fs::create_dir_all(dst);
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_s = name.to_string_lossy();
            if matches!(
                name_s.as_ref(),
                ".git" | "node_modules" | "target" | ".venv" | "__pycache__" | "graph"
            ) {
                continue;
            }
            let sp = entry.path();
            let dp = dst.join(&name);
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                walk(&sp, &dp, depth + 1);
            } else if meta.is_file() && meta.len() <= MAX_SYNC_FILE_BYTES {
                let needs_copy = match fs::metadata(&dp) {
                    Ok(dm) => {
                        dm.len() != meta.len()
                            || meta
                                .modified()
                                .ok()
                                .zip(dm.modified().ok())
                                .is_some_and(|(sm, dmod)| sm > dmod)
                    }
                    Err(_) => true,
                };
                if needs_copy {
                    let _ = fs::copy(&sp, &dp);
                }
            }
        }
    }
    walk(src, dst, 0);
}

fn glob_match_simple(pattern: &str, text: &str) -> bool {
    let p = pattern.trim();
    if p == "*" || p == "**/*" || p.is_empty() {
        return true;
    }
    let clean = p.trim_start_matches("**/");
    if let Some(ext) = clean.strip_prefix("*.") {
        return text.ends_with(&format!(".{ext}"));
    }
    text.contains(clean.trim_matches('*'))
}

fn collect_files_recursive(dir: &Path, out: &mut Vec<PathBuf>, max_files: usize) {
    if out.len() >= max_files {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= max_files {
            break;
        }
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if matches!(name.as_str(), ".git" | "node_modules" | "target" | ".trash") {
                continue;
            }
            collect_files_recursive(&p, out, max_files);
        } else {
            out.push(p);
        }
    }
}

fn run_glob_search(base: &Path, pattern: &str, max_hits: usize) -> Vec<String> {
    let mut files = Vec::new();
    collect_files_recursive(base, &mut files, 1500);
    files
        .into_iter()
        .filter_map(|p| {
            let rel = p.strip_prefix(base).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            if glob_match_simple(pattern, &rel) {
                Some(rel)
            } else {
                None
            }
        })
        .take(max_hits)
        .collect()
}

fn run_grep_search(
    base: &Path,
    pattern: &str,
    case_insensitive: bool,
    max_hits: usize,
) -> Vec<String> {
    if pattern.trim().is_empty() {
        return Vec::new();
    }
    let re = regex::RegexBuilder::new(pattern)
        .case_insensitive(case_insensitive)
        .build()
        .ok();
    let mut files = Vec::new();
    if base.is_file() {
        files.push(base.to_path_buf());
    } else {
        collect_files_recursive(base, &mut files, 1200);
    }
    let mut out = Vec::new();
    for f in files {
        let Ok(raw) = fs::read_to_string(&f) else {
            continue;
        };
        let rel = f.strip_prefix(base).unwrap_or(&f).to_string_lossy().replace('\\', "/");
        for (idx, line) in raw.lines().enumerate() {
            let matched = match re {
                Some(ref r) => r.is_match(line),
                None if case_insensitive => line.to_ascii_lowercase().contains(&pattern.to_ascii_lowercase()),
                None => line.contains(pattern),
            };
            if matched {
                let preview: String = line.chars().take(160).collect();
                out.push(format!("{rel}:{}: {preview}", idx + 1));
                if out.len() >= max_hits {
                    return out;
                }
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct LlmTokenUsage {
    pub(crate) prompt_tokens: usize,
    pub(crate) completion_tokens: usize,
    pub(crate) total_tokens: usize,
}

#[derive(Debug)]
pub(crate) struct StreamTurnOutput {
    pub(crate) content: String,
    pub(crate) thinking: String,
    pub(crate) tool_calls: Vec<ParsedToolCall>,
    pub(crate) usage: Option<LlmTokenUsage>,
    pub(crate) finish_reason: Option<String>,
}

fn parse_usage_from_value(val: &Value) -> Option<LlmTokenUsage> {
    let u = val.get("usage")?;
    if !u.is_object() {
        return None;
    }
    let prompt_tokens = u
        .get("prompt_tokens")
        .or_else(|| u.get("input_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let completion_tokens = u
        .get("completion_tokens")
        .or_else(|| u.get("output_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let total_tokens = u
        .get("total_tokens")
        .and_then(Value::as_u64)
        .map(|v| v as usize)
        .unwrap_or_else(|| prompt_tokens.saturating_add(completion_tokens));
    if prompt_tokens == 0 && completion_tokens == 0 && total_tokens == 0 {
        return None;
    }
    Some(LlmTokenUsage {
        prompt_tokens,
        completion_tokens,
        total_tokens,
    })
}

pub(crate) fn build_chat_completions_payload(
    target: &ResolvedLlmTarget,
    messages: &[Value],
    tools: Option<&[Value]>,
) -> Value {
    let mut payload_val = json!({
        "model": target.model,
        "messages": messages,
        "stream": true,
        "stream_options": { "include_usage": true },
    });
    if let Some(limit) = target.max_output_tokens.filter(|&n| n > 0) {
        payload_val["max_tokens"] = json!(limit);
    }
    if let Some(t) = tools {
        if !t.is_empty() {
            payload_val["tools"] = Value::Array(t.to_vec());
            payload_val["tool_choice"] = Value::String("auto".to_string());
        }
    }
    payload_val
}

pub(crate) fn is_transient_stream_error(err: &str) -> bool {
    let low = err.to_ascii_lowercase();
    if low.contains("http 400")
        || low.contains("http 401")
        || low.contains("http 403")
        || low.contains("http 404")
        || low.contains("http 422")
    {
        return false;
    }
    [
        "读取响应流失败",
        "响应流空闲超时",
        "请求头超时",
        "无法连接到",
        "error decoding response body",
        "unexpected eof",
        "connection reset",
        "broken pipe",
        "timed out",
        "http 429",
        "http 500",
        "http 502",
        "http 503",
        "http 504",
        "http 520",
        "http 522",
        "http 524",
    ]
    .iter()
    .any(|kw| low.contains(kw))
}

pub(crate) async fn call_openai_compat_stream<FT>(
    http: &reqwest::Client,
    target: &ResolvedLlmTarget,
    messages: &[Value],
    tools: Option<&[Value]>,
    masker_opt: Option<handler_gateway::PrivacyMasker>,
    run_id: &str,
    task_started: Instant,
    cancel: &CancellationToken,
    on_stream_event: &mut FT,
) -> Result<StreamTurnOutput, String>
where
    FT: FnMut(TaskStreamEvent) + Send,
{
    const MAX_TRANSIENT_RETRIES: usize = 3;
    const BACKOFF_SECS: [u64; 3] = [2, 5, 10];

    for retry in 0..=MAX_TRANSIENT_RETRIES {
        match call_openai_compat_stream_once(
            http,
            target,
            messages,
            tools,
            masker_opt.clone(),
            run_id,
            task_started,
            cancel,
            on_stream_event,
        )
        .await
        {
            Ok(out) => return Ok(out),
            Err(err)
                if retry < MAX_TRANSIENT_RETRIES
                    && is_transient_stream_error(&err)
                    && !cancel.is_cancelled() =>
            {
                let delay_secs = BACKOFF_SECS[retry];
                on_stream_event(TaskStreamEvent::narration(
                    run_id,
                    format!(
                        "⚠️ 上游连接/流短暂中断（{}），{}s 后自动重试（{}/{}）...",
                        truncate_preview(&err, 80),
                        delay_secs,
                        retry + 1,
                        MAX_TRANSIENT_RETRIES
                    ),
                ));
                tokio::select! {
                    _ = cancel.cancelled() => {
                        return Ok(StreamTurnOutput {
                            content: String::new(),
                            thinking: String::new(),
                            tool_calls: Vec::new(),
                            usage: None,
                            finish_reason: None,
                        });
                    }
                    _ = tokio::time::sleep(Duration::from_secs(delay_secs)) => {}
                }
            }
            Err(err) => return Err(err),
        }
    }

    Err("上游流式调用重试耗尽".to_string())
}

async fn call_openai_compat_stream_once<FT>(
    http: &reqwest::Client,
    target: &ResolvedLlmTarget,
    messages: &[Value],
    tools: Option<&[Value]>,
    masker_opt: Option<handler_gateway::PrivacyMasker>,
    run_id: &str,
    task_started: Instant,
    cancel: &CancellationToken,
    on_stream_event: &mut FT,
) -> Result<StreamTurnOutput, String>
where
    FT: FnMut(TaskStreamEvent) + Send,
{
    let url = format!("{}/chat/completions", target.base_url);
    let mut mask_session = None;
    let mut resp_opt = None;

    for attempt in 0..2 {
        let mut payload_val = build_chat_completions_payload(target, messages, tools);
        if attempt == 1 {
            payload_val["max_tokens"] = json!(16384);
        }

        let mut sess_opt = masker_opt.as_ref().map(|m| m.new_session());
        if let Some(ref mut sess) = sess_opt {
            sess.mask_json_value(&mut payload_val);
        }

        let mut req = http.post(&url).json(&payload_val);
        if !target.api_key.trim().is_empty() && target.api_key.trim() != "local-no-key" {
            req = req.bearer_auth(target.api_key.trim());
        }
        if target.base_url.to_ascii_lowercase().contains("opencode.ai") {
            let sid = if run_id.trim().is_empty() {
                "handler-opencode-session"
            } else {
                run_id.trim()
            };
            req = req.header("x-opencode-session", sid);
        }

        let resp = tokio::select! {
            _ = cancel.cancelled() => {
                return Ok(StreamTurnOutput {
                    content: String::new(),
                    thinking: String::new(),
                    tool_calls: Vec::new(),
                    usage: None,
                            finish_reason: None,
                });
            }
            res = tokio::time::timeout(Duration::from_secs(180), req.send()) => match res {
                Ok(Ok(r)) => r,
                Ok(Err(e)) => return Err(format!("无法连接到 {} ({url})：{e}", target.provider_id)),
                Err(_) => return Err("请求头超时（180s 无响应）".to_string()),
            },
        };

        let status = resp.status();
        if !status.is_success() {
            let body = tokio::time::timeout(Duration::from_secs(30), resp.text())
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or_default();
            let low_body = body.to_ascii_lowercase();
            if attempt == 0
                && status == reqwest::StatusCode::BAD_REQUEST
                && target.max_output_tokens.is_none()
                && low_body.contains("max_tokens")
            {
                continue;
            }
            let mut retry_needed = false;
            if matches!(status.as_u16(), 400 | 422) && low_body.contains("stream_options") {
                if let Some(obj) = payload_val.as_object_mut() {
                    obj.remove("stream_options");
                    retry_needed = true;
                }
            }
            if matches!(status.as_u16(), 400 | 422)
                && (low_body.contains("image")
                    || low_body.contains("vision")
                    || low_body.contains("multimodal")
                    || low_body.contains("content"))
                && flatten_multimodal_images_in_payload(&mut payload_val)
            {
                retry_needed = true;
            }
            if retry_needed {
                let mut req2 = http.post(&url).json(&payload_val);
                if !target.api_key.trim().is_empty() && target.api_key.trim() != "local-no-key" {
                    req2 = req2.bearer_auth(target.api_key.trim());
                }
                let resp2 = tokio::select! {
                    _ = cancel.cancelled() => {
                        return Ok(StreamTurnOutput {
                            content: String::new(),
                            thinking: String::new(),
                            tool_calls: Vec::new(),
                            usage: None,
                            finish_reason: None,
                        });
                    }
                    res = tokio::time::timeout(Duration::from_secs(180), req2.send()) => match res {
                        Ok(Ok(r)) => r,
                        Ok(Err(e)) => return Err(format!("无法连接到 {} ({url})：{e}", target.provider_id)),
                        Err(_) => return Err("请求头超时（180s 无响应）".to_string()),
                    },
                };
                if resp2.status().is_success() {
                    mask_session = sess_opt;
                    resp_opt = Some(resp2);
                    break;
                }
                let status2 = resp2.status();
                let retry_body = resp2.text().await.unwrap_or_default();
                return Err(format!("HTTP {} from {}: {}", status2.as_u16(), url, retry_body));
            }
            return Err(format!("HTTP {} from {}: {}", status.as_u16(), url, body));
        }

        mask_session = sess_opt;
        resp_opt = Some(resp);
        break;
    }

    let resp = resp_opt.ok_or_else(|| format!("无法从 {} ({url}) 获取有效响应", target.provider_id))?;

    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    if !content_type.contains("event-stream") {
        let raw_body = tokio::time::timeout(Duration::from_secs(180), resp.text())
            .await
            .map_err(|_| "响应流空闲超时（180s 无响应体）".to_string())?
            .map_err(|e| format!("读取响应流失败: {e}"))?;
        if let Ok(parsed) = serde_json::from_str::<Value>(&raw_body) {
            return Ok(parse_non_stream_response(
                &parsed,
                mask_session.as_ref(),
                run_id,
                task_started,
                on_stream_event,
            ));
        }
        // If server omitted text/event-stream header but returned SSE lines, parse below.
        return Ok(parse_sse_text_buffer(
            &raw_body,
            mask_session.as_ref(),
            run_id,
            task_started,
            on_stream_event,
        ));
    }

    let mut line_buf = String::new();
    let mut full_content = String::new();
    let mut full_thinking = String::new();
    let mut think_splitter = IncrementalThinkSplitter::default();
    let mut tool_acc: Vec<(String, String, String)> = Vec::new();
    let mut captured_usage: Option<LlmTokenUsage> = None;
    let mut finish_reason: Option<String> = None;
    let mut resp = resp;
    let chunk_idle_timeout = Duration::from_secs(90);

    loop {
        let next_chunk = tokio::select! {
            _ = cancel.cancelled() => {
                // Preserve any partial thinking/content already streamed before interruption.
                break;
            }
            c = tokio::time::timeout(chunk_idle_timeout, resp.chunk()) => {
                match c {
                    Ok(Ok(bytes_opt)) => bytes_opt,
                    Ok(Err(e)) => return Err(format!("读取响应流失败: {e}")),
                    Err(_) => return Err("上游响应流空闲超时（90s 无新分片）".to_string()),
                }
            }
        };
        let Some(bytes) = next_chunk else {
            break;
        };
        let chunk_str = String::from_utf8_lossy(&bytes);
        line_buf.push_str(&chunk_str);

        while let Some(nl_pos) = line_buf.find('\n') {
            let line = line_buf[..nl_pos].trim_end_matches('\r').to_string();
            line_buf.drain(..nl_pos + 1);
            process_sse_line(
                &line,
                mask_session.as_ref(),
                &mut think_splitter,
                &mut full_thinking,
                &mut full_content,
                &mut tool_acc,
                &mut captured_usage,
                &mut finish_reason,
                run_id,
                task_started,
                on_stream_event,
            );
        }
    }

    if !line_buf.trim().is_empty() {
        process_sse_line(
            line_buf.trim(),
            mask_session.as_ref(),
            &mut think_splitter,
            &mut full_thinking,
            &mut full_content,
            &mut tool_acc,
            &mut captured_usage,
            &mut finish_reason,
            run_id,
            task_started,
            on_stream_event,
        );
    }

    let (rem_t, rem_c) = think_splitter.finish();
    if !rem_t.is_empty() {
        full_thinking.push_str(&rem_t);
        on_stream_event(TaskStreamEvent::thought_delta(
            run_id,
            rem_t,
            task_started.elapsed().as_millis() as u64,
        ));
    }
    if !rem_c.is_empty() {
        full_content.push_str(&rem_c);
        on_stream_event(TaskStreamEvent::content_delta(run_id, rem_c));
    }

    let calls = tool_acc
        .into_iter()
        .filter(|(_, name, _)| !name.is_empty())
        .map(|(id, name, arguments_json)| ParsedToolCall {
            id: if id.is_empty() {
                format!("call_{}", &uuid::Uuid::new_v4().simple().to_string()[..8])
            } else {
                id
            },
            name,
            arguments_json,
        })
        .collect();

    Ok(StreamTurnOutput {
        content: full_content,
        thinking: full_thinking,
        tool_calls: calls,
        usage: captured_usage,
        finish_reason,
    })
}

#[allow(clippy::too_many_arguments)]
fn process_sse_line<FT>(
    line: &str,
    mask_session: Option<&handler_gateway::MaskingSession>,
    think_splitter: &mut IncrementalThinkSplitter,
    full_thinking: &mut String,
    full_content: &mut String,
    tool_acc: &mut Vec<(String, String, String)>,
    captured_usage: &mut Option<LlmTokenUsage>,
    finish_reason: &mut Option<String>,
    run_id: &str,
    task_started: Instant,
    on_stream_event: &mut FT,
) where
    FT: FnMut(TaskStreamEvent) + Send,
{
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with(':') {
        return;
    }
    let Some(data) = trimmed.strip_prefix("data:") else {
        return;
    };
    let payload = data.trim();
    if payload == "[DONE]" {
        return;
    }
    let Ok(val) = serde_json::from_str::<Value>(payload) else {
        return;
    };
    // Parse real API `usage` BEFORE checking `choices`, because OpenAI-compat streams emit
    // final usage chunks with `choices: []`.
    if let Some(u) = parse_usage_from_value(&val) {
        *captured_usage = Some(u);
    }
    let Some(choice) = val.get("choices").and_then(Value::as_array).and_then(|a| a.first()) else {
        return;
    };
    if let Some(fr) = choice.get("finish_reason").and_then(Value::as_str) {
        if !fr.trim().is_empty() {
            *finish_reason = Some(fr.trim().to_string());
        }
    }
    let delta = choice.get("delta").unwrap_or(&Value::Null);

    if let Some(reason_chunk) = delta
        .get("reasoning_content")
        .or_else(|| delta.get("reasoning"))
        .and_then(Value::as_str)
    {
        if !reason_chunk.is_empty() {
            let unmasked = match mask_session {
                Some(s) => s.unmask_str(reason_chunk).into_owned(),
                None => reason_chunk.to_string(),
            };
            full_thinking.push_str(&unmasked);
            on_stream_event(TaskStreamEvent::thought_delta(
                run_id,
                unmasked,
                task_started.elapsed().as_millis() as u64,
            ));
        }
    }

    if let Some(content_chunk) = delta.get("content").and_then(Value::as_str) {
        if !content_chunk.is_empty() {
            let unmasked = match mask_session {
                Some(s) => s.unmask_str(content_chunk).into_owned(),
                None => content_chunk.to_string(),
            };
            let (t_delta, c_delta) = think_splitter.feed(&unmasked);
            if !t_delta.is_empty() {
                full_thinking.push_str(&t_delta);
                on_stream_event(TaskStreamEvent::thought_delta(
                    run_id,
                    t_delta,
                    task_started.elapsed().as_millis() as u64,
                ));
            }
            if !c_delta.is_empty() {
                full_content.push_str(&c_delta);
                on_stream_event(TaskStreamEvent::content_delta(run_id, c_delta));
            }
        }
    }

    if let Some(tc_arr) = delta.get("tool_calls").and_then(Value::as_array) {
        for tc in tc_arr {
            let idx = tc.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
            while tool_acc.len() <= idx {
                tool_acc.push((String::new(), String::new(), String::new()));
            }
            if let Some(id) = tc.get("id").and_then(Value::as_str) {
                if !id.is_empty() {
                    tool_acc[idx].0 = id.to_string();
                }
            }
            if let Some(func) = tc.get("function") {
                if let Some(name) = func.get("name").and_then(Value::as_str) {
                    tool_acc[idx].1.push_str(name);
                }
                if let Some(args) = func.get("arguments").and_then(Value::as_str) {
                    let unmasked = match mask_session {
                        Some(s) => s.unmask_str(args).into_owned(),
                        None => args.to_string(),
                    };
                    tool_acc[idx].2.push_str(&unmasked);
                }
            }
        }
    }
}

pub(crate) fn parse_sse_text_buffer<FT>(
    raw: &str,
    mask_session: Option<&handler_gateway::MaskingSession>,
    run_id: &str,
    task_started: Instant,
    on_stream_event: &mut FT,
) -> StreamTurnOutput
where
    FT: FnMut(TaskStreamEvent) + Send,
{
    let mut splitter = IncrementalThinkSplitter::default();
    let mut full_thinking = String::new();
    let mut full_content = String::new();
    let mut tool_acc = Vec::new();
    let mut captured_usage: Option<LlmTokenUsage> = None;
    let mut finish_reason = None;
    for line in raw.lines() {
        process_sse_line(
            line,
            mask_session,
            &mut splitter,
            &mut full_thinking,
            &mut full_content,
            &mut tool_acc,
            &mut captured_usage,
            &mut finish_reason,
            run_id,
            task_started,
            on_stream_event,
        );
    }
    let (rem_t, rem_c) = splitter.finish();
    if !rem_t.is_empty() {
        full_thinking.push_str(&rem_t);
        on_stream_event(TaskStreamEvent::thought_delta(
            run_id,
            rem_t,
            task_started.elapsed().as_millis() as u64,
        ));
    }
    if !rem_c.is_empty() {
        full_content.push_str(&rem_c);
        on_stream_event(TaskStreamEvent::content_delta(run_id, rem_c));
    }
    let calls = tool_acc
        .into_iter()
        .filter(|(_, name, _)| !name.is_empty())
        .map(|(id, name, arguments_json)| ParsedToolCall {
            id: if id.is_empty() {
                format!("call_{}", &uuid::Uuid::new_v4().simple().to_string()[..8])
            } else {
                id
            },
            name,
            arguments_json,
        })
        .collect();
    StreamTurnOutput {
        content: full_content,
        thinking: full_thinking,
        tool_calls: calls,
        usage: captured_usage,
        finish_reason,
    }
}

pub(crate) fn parse_non_stream_response<FT>(
    parsed: &Value,
    mask_session: Option<&handler_gateway::MaskingSession>,
    run_id: &str,
    task_started: Instant,
    on_stream_event: &mut FT,
) -> StreamTurnOutput
where
    FT: FnMut(TaskStreamEvent) + Send,
{
    let choice = parsed
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|a| a.first());
    let finish_reason = choice
        .and_then(|c| c.get("finish_reason"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let msg = choice
        .and_then(|c| c.get("message"))
        .unwrap_or(&Value::Null);

    let mut thinking = msg
        .get("reasoning_content")
        .or_else(|| msg.get("reasoning"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let raw_content = msg.get("content").and_then(Value::as_str).unwrap_or("");
    let separated = split_think_and_content(raw_content);
    if !separated.thinking.is_empty() {
        if !thinking.is_empty() {
            thinking.push('\n');
        }
        thinking.push_str(&separated.thinking);
    }

    let mut content = separated.content;
    if let Some(s) = mask_session {
        thinking = s.unmask_str(&thinking).into_owned();
        content = s.unmask_str(&content).into_owned();
    }

    if !thinking.is_empty() {
        on_stream_event(TaskStreamEvent::thought_delta(
            run_id,
            thinking.clone(),
            task_started.elapsed().as_millis() as u64,
        ));
    }
    if !content.is_empty() {
        on_stream_event(TaskStreamEvent::content_delta(run_id, content.clone()));
    }

    let mut calls = Vec::new();
    if let Some(arr) = msg.get("tool_calls").and_then(Value::as_array) {
        for tc in arr {
            let id = tc
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let name = tc
                .get("function")
                .and_then(|f| f.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let args = tc
                .get("function")
                .and_then(|f| f.get("arguments"))
                .and_then(Value::as_str)
                .unwrap_or("{}")
                .to_string();
            let unmasked_args = match mask_session {
                Some(s) => s.unmask_str(&args).into_owned(),
                None => args,
            };
            if !name.is_empty() {
                calls.push(ParsedToolCall {
                    id: if id.is_empty() {
                        format!("call_{}", &uuid::Uuid::new_v4().simple().to_string()[..8])
                    } else {
                        id
                    },
                    name,
                    arguments_json: unmasked_args,
                });
            }
        }
    }

    StreamTurnOutput {
        content,
        thinking,
        tool_calls: calls,
        usage: parse_usage_from_value(parsed),
        finish_reason,
    }
}

pub async fn run_live_agent_turn<FS, FT>(
    state: &DesktopState,
    ws: &Workspace,
    store: &Arc<Mutex<GraphStore>>,
    run_id: &str,
    req: &LaunchTaskRequest,
    exec_mode: ExecutionMode,
    effort: ReasoningEffort,
    cancel: &CancellationToken,
    task_started: Instant,
    on_swarm_event: &mut FS,
    on_stream_event: &mut FT,
) -> anyhow::Result<()>
where
    FS: FnMut(SwarmEvent) + Send,
    FT: FnMut(TaskStreamEvent) + Send,
{
    let cfg = crate::state::lock_or_recover(&state.config).clone();
    let trimmed_prompt = req.prompt.trim();
    let default_global_host =
        crate::hosts::load_hosts_disk_state(&state.handler_home()).default_host_id;
    let host_env = req
        .host_env
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or_else(|| ws.config().default_host.clone())
        .unwrap_or_else(|| {
            if !default_global_host.trim().is_empty() {
                default_global_host
            } else {
                "host_local".to_string()
            }
        });

    let ctx_budget = req
        .context_budget
        .as_deref()
        .and_then(ContextBudget::parse_context_tokens)
        .unwrap_or(131_072);

    let attached_xml = handler_core::format_attached_files_xml(&req.attachments);
    let effective_user_turn = if attached_xml.is_empty() {
        trimmed_prompt.to_string()
    } else {
        format!("{trimmed_prompt}\n\n{attached_xml}")
    };
    let mut user_msg = ChatMessageRecord::new(run_id, "user", trimmed_prompt);
    if !req.attachments.is_empty() {
        user_msg.attachments_json = serde_json::to_string(&req.attachments).ok();
    }
    let user_sess = SessionMessageRecord::new(run_id, "user", &effective_user_turn);
    let mut auto_titled_this_turn: Option<String> = None;
    let (chat_history, session_history, latest_anchor, mut core_state, mut milestone_id) = {
        let g = store.lock().await;
        let _ = g.update_run_status(run_id, RunStatus::Running);
        let existing_run = g.get_run(run_id).ok();
        if handler_core::is_placeholder_title(
            existing_run.as_ref().and_then(|r| r.title.as_deref()),
        ) {
            let short_title = handler_core::derive_adaptive_title(trimmed_prompt);
            if !short_title.is_empty() {
                let _ = g.rename_run(run_id, &short_title);
                auto_titled_this_turn = Some(short_title);
            }
        }
        g.insert_chat_message(&user_msg)?;
        g.append_session_message(&user_sess)?;

        // Load or initialize L2 CoreStateBlock
        let mut block = g
            .get_core_state_block(run_id)?
            .unwrap_or_else(|| CoreStateBlock::new(run_id, &req.target));
        if block.target.trim().is_empty() && !req.target.trim().is_empty() {
            block.target = req.target.trim().to_string();
        }
        if block.active_hypotheses.is_empty() && !trimmed_prompt.is_empty() {
            block
                .active_hypotheses
                .push(truncate_preview(trimmed_prompt, 120));
        }
        g.upsert_core_state_block(&block)?;

        // Auto-compact if active window already >= 85% before building prompt
        if let Ok(usage) = g.estimate_run_context_usage(run_id, ctx_budget) {
            if usage.usage_ratio >= 0.85 {
                let _ = g.compact_run_context(run_id, ctx_budget, 2);
            }
        }

        // Reuse or create concise milestone root Hypothesis node
        let existing_nodes = g.list_nodes(run_id).unwrap_or_default();
        let root_hyp_id = existing_nodes
            .iter()
            .rev()
            .find(|n| n.node_type == NodeType::Hypothesis && !n.is_stale)
            .map(|n| n.id.clone())
            .unwrap_or_else(|| {
                let title = if !req.goal.trim().is_empty() {
                    truncate_preview(&req.goal, 64)
                } else {
                    truncate_preview(trimmed_prompt, 64)
                };
                let hyp = GraphNode::new(
                    run_id,
                    NodeType::Hypothesis,
                    format!("[{}] {}", phase_display(&block.phase), title),
                    truncate_preview(trimmed_prompt, 240),
                );
                let id = hyp.id.clone();
                let _ = g.insert_node(&hyp);
                id
            });

        let c_msgs = g.list_chat_messages(run_id)?;
        let s_msgs = g.list_session_messages(run_id, false)?;
        let anchor = g
            .list_compaction_anchors(run_id)
            .ok()
            .and_then(|mut a| a.pop());
        (c_msgs, s_msgs, anchor, block, root_hyp_id)
    };

    let target = match resolve_llm_target(state, &cfg, req, effort) {
        Ok(t) => t,
        Err(err_msg) => {
            let reply = format!("⚠️ 无法发起模型推理：{err_msg}");
            on_stream_event(TaskStreamEvent::content_delta(run_id, reply.clone()));
            on_stream_event(TaskStreamEvent::final_report(run_id, reply.clone(), None));
            let mut assistant_msg = ChatMessageRecord::new(run_id, "assistant", reply.clone());
            assistant_msg.elapsed_ms = Some(task_started.elapsed().as_millis() as u64);
            let g = store.lock().await;
            g.insert_chat_message(&assistant_msg)?;
            let _ = g.append_session_message(&SessionMessageRecord::new(run_id, "assistant", reply));
            let _ = g.update_run_status(run_id, RunStatus::Aborted);
            return Ok(());
        }
    };

    let subagent_target =
        resolve_subagent_llm_target(state, &cfg, &target, req.subagent.as_deref(), effort);

    // Sync active model/route into Handler's local gateway so external CLI subagents reuse it transparently.
    state
        .gateway
        .set_active_target(Some(handler_gateway::ActiveUpstreamTarget {
            provider_id: target.provider_id.clone(),
            base_url: target.base_url.clone(),
            api_key: target.api_key.clone(),
            model: target.model.clone(),
            is_local: target.is_local,
        }));

    // Ensure CTF per-task folder exists immediately so the user sees it live in Desktop file tree
    let _ = ws.ensure_task_work_dir(run_id);

    // v0.6.8 Target-Bar -> Goal Auto-Activation & `/goal` bidirectional sync + PromptProfile + Progressive MCPs
    let slash_goal_text: Option<String> = trimmed_prompt
        .strip_prefix("/goal")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    if let Some(ref gtxt) = slash_goal_text {
        if let Ok(mut meta) = state.get_project_meta(ws.root()) {
            meta.goal_prompt = gtxt.clone();
            let _ = state.save_project_meta(ws.root(), meta);
        }
        state.emit_app_event(
            "handler://goal-synced",
            &json!({
                "workspace_path": ws.root().display().to_string(),
                "run_id": run_id,
                "goal_prompt": gtxt,
                "goal_auto_active": true,
            }),
        );
    }
    let effective_goal_text = slash_goal_text
        .as_deref()
        .or_else(|| {
            let g = req.goal.trim();
            if g.is_empty() { None } else { Some(g) }
        })
        .unwrap_or("");
    let goal_auto_active = req.goal_auto_active || slash_goal_text.is_some();
    let plan_first = req.plan_first
        || trimmed_prompt.eq_ignore_ascii_case("/plan")
        || trimmed_prompt.starts_with("/plan ");
    let effective_prompt_profile = req
        .prompt_profile
        .as_deref()
        .and_then(PromptProfile::parse)
        .unwrap_or_else(|| {
            let saved = state.get_prompt_profile(ws.root(), Some(run_id));
            PromptProfile::parse(&saved).unwrap_or(PromptProfile::Minimal)
        });

    let mut mounted_mcps = state.list_mounted_session_mcps(run_id);
    for m in &req.mounted_mcp_servers {
        if !mounted_mcps.iter().any(|x| x.eq_ignore_ascii_case(m)) {
            mounted_mcps.push(m.clone());
        }
    }

    let system_prompt = build_agent_system_prompt(
        state,
        ws,
        &host_env,
        &cfg.shell.wsl_distro,
        exec_mode,
        &core_state,
        effective_prompt_profile,
        goal_auto_active,
        effective_goal_text,
        plan_first,
    );

    let mut messages: Vec<Value> = vec![json!({
        "role": "system",
        "content": system_prompt,
    })];
    let mentioned_skills: Vec<String> = handler_brain::parse_skill_mentions(trimmed_prompt)
        .into_iter()
        .map(|(slug, label)| format!("{slug} ({label})"))
        .collect();
    if !mentioned_skills.is_empty() {
        let reminder = handler_brain::assemble_three_layer_prompt(
            handler_brain::PromptRole::SoloOperator,
            "",
            &handler_brain::DynamicPromptContext::default(),
            &handler_brain::TurnReminderContext {
                active_skills: mentioned_skills,
                ..Default::default()
            },
        );
        if !reminder.turn_reminder.is_empty() {
            messages.push(json!({
                "role": "system",
                "content": reminder.turn_reminder,
            }));
        }
    }
    if let Some(ref anchor) = latest_anchor {
        messages.push(json!({
            "role": "system",
            "content": format!("## Compacted Conversation & Graph Checkpoint\n{}", anchor.anchor_markdown),
        }));
    }

    if !session_history.is_empty() {
        let start = session_history.len().saturating_sub(32);
        for sm in &session_history[start..] {
            if sm.role == "user" || sm.role == "assistant" {
                messages.push(json!({
                    "role": sm.role,
                    "content": sm.content,
                }));
            } else if sm.role == "tool" {
                messages.push(json!({
                    "role": "system",
                    "content": format!("[Recent Tool Summary] {}", truncate_preview(&sm.content, 500)),
                }));
            }
        }
    } else {
        let folded_ids: std::collections::HashSet<&str> = latest_anchor
            .as_ref()
            .map(|a| a.folded_node_ids.iter().map(String::as_str).collect())
            .unwrap_or_default();
        let active_history: Vec<&ChatMessageRecord> = chat_history
            .iter()
            .filter(|m| !folded_ids.contains(m.id.as_str()))
            .collect();
        let start = active_history.len().saturating_sub(24);
        for m in &active_history[start..] {
            if m.role == "user" || m.role == "assistant" {
                messages.push(json!({
                    "role": m.role,
                    "content": m.content,
                }));
            }
        }
    }

    // Upgrade the latest user message to OpenAI multimodal Vision format (`content: [{type:"text"}, {type:"image_url"}]`)
    // whenever image attachments were uploaded, so vision-capable models can directly inspect screenshots/diagrams!
    if !req.attachments.is_empty() {
        let image_parts = build_vision_image_parts(ws, &req.attachments);
        if !image_parts.is_empty() {
            if let Some(last_user) = messages
                .iter_mut()
                .rev()
                .find(|m| m.get("role").and_then(Value::as_str) == Some("user"))
            {
                let text_body = last_user
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or(&effective_user_turn)
                    .to_string();
                let mut parts = vec![json!({ "type": "text", "text": text_body })];
                parts.extend(image_parts);
                last_user["content"] = Value::Array(parts);
            }
        }
    }

    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .tcp_keepalive(Duration::from_secs(30))
        .build()?;

    let active_host_ref = req
        .host_env
        .as_deref()
        .or(ws.config().default_host.as_deref())
        .unwrap_or("");
    let prefer_host_shell_tools = ws.config().project_mode != ProjectMode::Ctf
        && !active_host_ref.to_ascii_lowercase().contains("docker");
    let mut all_runtime_tools = build_runtime_tools_schema_for_session(state, &mounted_mcps);
    if prefer_host_shell_tools {
        // Prune top-level `container_*` schemas in SRC/Pentest/Audit on non-Docker hosts
        // (~420 tok/turn saved + zero spurious container_run loops; still callable via mcp_call_server("docker", ...)).
        all_runtime_tools.retain(|t| {
            let n = t["function"]["name"].as_str().unwrap_or("");
            !n.starts_with("container_")
        });
    }
    let tools_schema = match exec_mode {
        ExecutionMode::Fast => Vec::new(),
        ExecutionMode::MasterWorker => {
            let mut coord_tools: Vec<Value> = all_runtime_tools
                .into_iter()
                .filter(|t| {
                    let n = t["function"]["name"].as_str().unwrap_or("");
                    matches!(
                        n,
                        "Read"
                            | "read_file"
                            | "Write"
                            | "write_file"
                            | "Glob"
                            | "Grep"
                            | "list_dir"
                            | "kb_search"
                            | "kb_read"
                            | "kb_list_tree"
                            | "memory_search"
                            | "memory_read"
                            | "memory_write"
                            | "memory_link"
                            | "AskUserQuestion"
                            | "Skill"
                            | "deliver_files"
                            | "record_wp_step"
                            | "code_mode"
                            | "src_frontier_next"
                            | "src_frontier_record"
                            | "report_asset"
                            | "hacker_browser_get_cookies"
                            | "hacker_browser_traffic"
                            | "report_capability"
                            | "report_finding"
                            | "canvas_upsert_node"
                            | "canvas_group_nodes"
                            | "mcp_discover_tools"
                            | "mcp_call_server"
                            | "cve_lookup"
                            | "cve_search"
                            | "cve_enrich"
                            | "cve_prioritize"
                            | "start_background_task"
                            | "check_background_task"
                            | "stop_background_task"
                    ) || n.starts_with("mcp__cyberchef__")
                        || n.starts_with("container_")
                        || matches!(
                            n,
                            "mcp__kali_mcp__kali_env_capabilities"
                                | "mcp__kali_mcp__kali_list_tools"
                                | "mcp__kali_mcp__kali_web_fingerprint"
                                | "mcp__kali_mcp__kali_http_raw_replay"
                                | "mcp__kali_mcp__kali_http_request"
                                | "mcp__kali_mcp__kali_dir_fuzz"
                                | "mcp__kali_mcp__kali_sqli_three_gate"
                                | "mcp__kali_mcp__kali_jwt_cookie_audit"
                                | "mcp__kali_mcp__kali_binary_triage"
                        )
                })
                .collect();
            coord_tools.extend(master_worker_extra_tools_for_state(state));
            coord_tools.extend(async_lane_extra_tools_for_state(state, exec_mode));
            coord_tools
        }
        ExecutionMode::Solo => all_runtime_tools,
        ExecutionMode::Swarm => {
            let mut s = all_runtime_tools;
            s.extend(swarm_extra_tools_for_state(state));
            s.extend(async_lane_extra_tools_for_state(state, exec_mode));
            if let Some(delegate_tool) = master_worker_extra_tools_for_state(state).into_iter().next() {
                s.push(delegate_tool);
            }
            s
        }
    };

    let mut use_tools = exec_mode != ExecutionMode::Fast;
    // Unbounded autonomous execution for Solo / MasterWorker / Swarm (no artificial 40-turn cap!).
    // Context window safety is enforced via real live compaction; only `Fast` mode stays single-shot.
    let single_shot_only = exec_mode == ExecutionMode::Fast;
    let max_iters: usize = if single_shot_only { 1 } else { usize::MAX };
    let _effort_hint = effort;

    let mut combined_thinking = String::new();
    let mut collected_steps: Vec<StepStreamItem> = Vec::new();
    let mut timeline_entries: Vec<Value> = Vec::new();
    let mut final_content = String::new();
    let mut stream_fatal_err: Option<String> = None;
    let live_assistant_msg_id = format!("asst_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);
    let mut script_nudge_used = false;
    let mut turn_initial_created_scripts: std::collections::HashSet<String> =
        core_state.created_scripts.iter().cloned().collect();
    let mut last_real_prompt_tokens: Option<usize> = None;
    let mut live_folded_count: usize = 0;
    let mut live_compaction_count: usize = 0;
    let mut real_cumulative_tokens: usize = {
        let g = store.lock().await;
        g.estimate_run_context_usage(run_id, ctx_budget)
            .map(|u| u.cumulative_tokens)
            .unwrap_or(0)
    };
    let mut group_idx = 0usize;
    let mut nudge_count = 0usize;
    let mut length_nudges = 0usize;
    let mut stall_count = 0usize;
    let mut last_probe_sig = String::new();
    let mut swarm_legion_ran = false;
    let mut http_probe_streak = 0usize;
    let mut delegation_count = 0usize;
    let mut efficiency_guard = EfficiencyGuardState::new();
    let backpressure = Arc::new(handler_swarm::TargetBackpressureController::new());
    let mut backpressure_warned = false;
    let mut honeypot_circuit_broken = false;
    let mut redline_halted = false;
    let mut session_egress_policy = {
        EgressPolicy::new(ws.config().project_mode, load_workspace_scope_guard(ws))
    };
    let mut seen_graph_stages: std::collections::HashSet<String> = std::collections::HashSet::new();
    seen_graph_stages.insert(core_state.phase.clone());
    let mut captured_flags: std::collections::HashSet<String> = core_state
        .confirmed_anchors
        .iter()
        .filter_map(|a| {
            a.title
                .strip_prefix("Flag: ")
                .map(|s| s.trim().to_ascii_lowercase())
        })
        .collect();
    let mut wp_step_index = {
        let g = store.lock().await;
        g.next_execution_step_seq(run_id).unwrap_or(1).max(1) as usize
    };
    let mut steps_in_milestone = 0usize;
    let mut current_wp_stage = core_state.phase.clone();
    let mut prev_milestone_id: Option<String> = None;
    let artifact_index_sys = build_workspace_artifact_index(ws, run_id);
    if !artifact_index_sys.is_empty() {
        messages.push(json!({
            "role": "system",
            "content": artifact_index_sys,
        }));
    }
    let root_milestone_id = {
        let g = store.lock().await;
        g.list_nodes(run_id)
            .ok()
            .and_then(|ns| ns.first().map(|n| n.id.clone()))
            .unwrap_or_else(|| milestone_id.clone())
    };
    let mut run_touched_assets: Vec<String> = Vec::new();
    if !ws.config().is_standalone {
        let mut any_asset_seeded = false;
        // Auto-ingest structured asset/traffic attachments uploaded in project conversations
        for att in &req.attachments {
            let low_name = att.name.to_ascii_lowercase();
            let detected_fmt = if low_name.ends_with(".har") {
                Some("har")
            } else if low_name.ends_with(".xml") {
                Some("burp_xml")
            } else if low_name.ends_with(".jsonl") || low_name.ends_with(".ndjson") {
                Some("httpx")
            } else if (low_name.contains("scope") || low_name.contains("asset") || low_name.contains("target") || low_name.contains("subdomain"))
                && (low_name.ends_with(".txt") || low_name.ends_with(".md"))
            {
                Some("scope_txt")
            } else {
                None
            };
            if let Some(fmt) = detected_fmt {
                let raw_p = PathBuf::from(&att.path);
                let att_path = if raw_p.is_absolute() {
                    raw_p
                } else {
                    ws.root().join(&raw_p)
                };
                if let Ok(raw) = fs::read_to_string(&att_path) {
                    if !raw.trim().is_empty()
                        && (fmt != "burp_xml" || raw.contains("<items") || raw.contains("<item>"))
                    {
                        if let Ok(res) = state.asset_import_batch(ws.root(), fmt, &raw) {
                            if res.nodes_upserted > 0 || res.traffic_inserted > 0 {
                                any_asset_seeded = true;
                                run_touched_assets.push(format!("attachment:{}", att.name));
                            }
                        }
                    }
                }
            }
        }
        {
            let g = store.lock().await;
            let hints = [req.target.trim(), trimmed_prompt];
            if sync_hints_to_asset_graph(
                ws,
                &g,
                run_id,
                &root_milestone_id,
                &hints,
                AssetAnchorRelation::Discovered,
                &mut run_touched_assets,
            )
            .is_some()
            {
                any_asset_seeded = true;
            }
            if any_asset_seeded {
                state.schedule_refresh_asset_mirrors(ws.root().to_path_buf());
            }
        }
    }
    let mut stage_hub_ids: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    let mode_lane_upper = match exec_mode {
        ExecutionMode::Solo | ExecutionMode::Fast => 1,
        ExecutionMode::MasterWorker => 3,
        ExecutionMode::Swarm => 8,
    };
    let lane_concurrency = state
        .general_settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .max_concurrency
        .clamp(1, mode_lane_upper);
    let lane_manager = AsyncLaneManager::new_with_mode(
        run_id,
        exec_mode,
        lane_concurrency,
        cancel,
        Some(state),
        Some(Arc::clone(store)),
    );
    if let Some(orch) = lane_manager.orchestrator() {
        orch.record_root_turn("user", trimmed_prompt);
    }
    let mut lane_wait_nudges = 0usize;
    const MAX_AUTO_SKILLS_PER_TURN: usize = 1;
    let skill_dirs_for_router = state.collect_skill_dirs();
    let mut activated_skill_slugs: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut observed_fingerprints: Vec<String> = Vec::new();
    let mut last_skill_router_fp_len: usize = usize::MAX;
    if !req.target.trim().is_empty() {
        observed_fingerprints.push(req.target.trim().to_string());
    }
    let workspace_file_names: Vec<String> = fs::read_dir(ws.root())
        .ok()
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .take(40)
                .collect()
        })
        .unwrap_or_default();
    let mut budget_warned = false;
    let mut ctf_l1_soft_hint_emitted = false;
    let injection_notify = state.injection_notifier(run_id);

    let mut iter: usize = 0;
    loop {
        if single_shot_only && iter >= 1 {
            break;
        }
        let prev_delegation_count = delegation_count;
        if cancel.is_cancelled() {
            break;
        }
        // v0.6.6 Lean Zero-LLM SkillRouter (< 2ms):
        // - Run only on iter 0 or when new target fingerprints arrive (no redundant scans).
        // - Cap auto-activations to MAX_AUTO_SKILLS_PER_TURN (1) to keep token usage lean;
        //   explicit `/slug` invocations always bypass the cap.
        // - Never insert a system message mid-turn (iter > 0), preserving LLM KV prompt cache.
        let has_explicit_slash_skill = trimmed_prompt.contains('/');
        let should_run_skill_router = exec_mode != ExecutionMode::Fast
            && (iter == 0 || observed_fingerprints.len() != last_skill_router_fp_len)
            && (activated_skill_slugs.len() < MAX_AUTO_SKILLS_PER_TURN || has_explicit_slash_skill);
        if should_run_skill_router {
            last_skill_router_fp_len = observed_fingerprints.len();
            let router_top_k = if has_explicit_slash_skill { 2 } else { 1 };
            let matched_cards = handler_core::SkillRouter::match_skills_for_mode(
                &skill_dirs_for_router,
                trimmed_prompt,
                &observed_fingerprints,
                &workspace_file_names,
                ws.config().project_mode,
                router_top_k,
            );
            let mut newly_activated_cards = Vec::new();
            for card in matched_cards {
                let is_explicit = card.score >= 20;
                if !is_explicit && activated_skill_slugs.len() >= MAX_AUTO_SKILLS_PER_TURN {
                    break;
                }
                if activated_skill_slugs.insert(card.slug.clone()) {
                    let rendered_card = card.render_activation_card();
                    let step_item = StepStreamItem {
                        id: format!("skill_auto_{}_{}", iter, card.slug),
                        kind: format!("skill:auto:{}", card.slug),
                        title: format!("按需激活技能: {} ({})", card.title, card.slug),
                        detail: format!(
                            "命中信号: {} · 推荐 MCP: {}",
                            card.matched_signals.join(", "),
                            card.recommended_mcp.join(", ")
                        ),
                        status: Some("done".to_string()),
                        output_preview: Some(truncate_preview(&rendered_card, 400)),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(1),
                    };
                    collected_steps.push(step_item.clone());
                    let sg_id = format!("grp_skill_{}_{}", iter, card.slug);
                    on_stream_event(TaskStreamEvent::step_group_updated(
                        run_id,
                        sg_id.clone(),
                        "SkillRouter 轻量指针",
                        vec![step_item.clone()],
                    ));
                    timeline_entries.push(json!({
                        "kind": "step_group",
                        "group_id": sg_id,
                        "label": "SkillRouter 轻量指针",
                        "items": [step_item],
                    }));
                    newly_activated_cards.push(rendered_card);
                }
            }
            if !newly_activated_cards.is_empty() {
                let pointer_body = format!(
                    "[SkillRouter 轻量指针]\n{}",
                    newly_activated_cards.join("")
                );
                if iter == 0 {
                    // Before first LLM call: place right after static Layer-1 system prompt so prefix caches cleanly.
                    let insert_pos = messages
                        .iter()
                        .position(|m| m.get("role").and_then(Value::as_str) != Some("system"))
                        .unwrap_or(messages.len())
                        .max(1)
                        .min(messages.len());
                    messages.insert(
                        insert_pos,
                        json!({
                            "role": "system",
                            "content": pointer_body,
                        }),
                    );
                } else {
                    // Mid-turn activation: append at tail to preserve 100% of prior LLM KV prompt cache.
                    messages.push(json!({
                        "role": "user",
                        "content": pointer_body,
                    }));
                }
            }
        }
        // Drain reactive Codex-style async Swarm lane completions & JEV verdicts into Main Agent context
        let lane_notifs = lane_manager.drain_notifications();
        if !lane_notifs.is_empty() {
            let mut lines = Vec::with_capacity(lane_notifs.len() + 1);
            lines.push("[Swarm 异步子 Agent 航道最新 JEV 结论回传]".to_string());
            for n in &lane_notifs {
                let ev_part = n
                    .evidence_path
                    .as_deref()
                    .map(|p| format!(" | evidence={p}"))
                    .unwrap_or_default();
                lines.push(format!(
                    "- `{}` ({}): status={} | JEV={}{}\n  摘要: {}",
                    n.lane_id,
                    n.agent,
                    n.status,
                    n.jev_verdict,
                    ev_part,
                    truncate_preview(&n.summary, 420)
                ));
            }
            let joined_lanes = lines.join("\n");
            let notice = format!(
                "⚡ 收到 {} 条异步子 Agent 航道 JEV 结案通知（剩余运行中 {} 条）",
                lane_notifs.len(),
                lane_manager.active_count()
            );
            on_stream_event(TaskStreamEvent::narration(run_id, notice.clone()));
            timeline_entries.push(json!({ "kind": "narration", "text": notice }));
            messages.push(json!({
                "role": "user",
                "content": joined_lanes,
            }));
        }
        // Drain any Antigravity-style mid-run user messages injected while previous step/turn was running
        let injected_before = state.drain_injected_user_messages(run_id);
        if !injected_before.is_empty() {
            let joined = injected_before
                .iter()
                .map(|m| m.content.as_str())
                .collect::<Vec<_>>()
                .join("\n\n");
            let notice = format!("💬 已实时吸收用户补充信息：{}", truncate_preview(&joined, 140));
            on_stream_event(TaskStreamEvent::narration(run_id, notice.clone()));
            timeline_entries.push(json!({ "kind": "narration", "text": notice }));
            messages.push(json!({
                "role": "user",
                "content": format!(
                    "[用户在任务进行中实时补充的信息/纠偏指令，请立即结合当前进展优先响应并调整后续动作]\n{joined}"
                ),
            }));
        }
        // Honor any user-triggered manual compaction ("压缩上下文") immediately on live in-memory `messages`!
        if state.take_live_compaction_request(run_id) {
            let before_toks = last_real_prompt_tokens
                .unwrap_or_else(|| estimate_messages_tokens(&messages));
            let snaps = lane_manager.snapshot_lanes(None);
            let folded_now = compact_live_messages_in_place(
                &mut messages,
                &core_state,
                &run_touched_assets,
                &snaps,
                &collected_steps,
                6,
            );
            if folded_now > 0 {
                live_folded_count += folded_now;
                live_compaction_count += 1;
                last_real_prompt_tokens = None;
                let after_toks = estimate_messages_tokens(&messages);
                let note = format!(
                    "🗜️ 已即时压缩活跃上下文（折叠 {} 条历史消息：~{} → ~{} tokens），完整保留已确认发现与子智能体成果。",
                    folded_now,
                    before_toks,
                    after_toks
                );
                on_stream_event(TaskStreamEvent::narration(run_id, note.clone()));
                timeline_entries.push(json!({ "kind": "narration", "text": note }));
            }
        }
        // Emit accurate live context usage before calling LLM (never adding phantom `combined_thinking`!)
        {
            let db_usage = store
                .lock()
                .await
                .estimate_run_context_usage(run_id, ctx_budget)
                .ok();
            let u = build_truthful_context_usage(
                run_id,
                ctx_budget,
                &messages,
                last_real_prompt_tokens,
                real_cumulative_tokens,
                live_folded_count,
                live_compaction_count,
                db_usage.as_ref(),
            );
            state.update_live_context_usage(&u);
        }
        let masker_opt = if !target.is_local
            && state.gateway.privacy_masking_enabled.load(Ordering::Relaxed)
        {
            Some(state.gateway.masker_snapshot())
        } else {
            None
        };

        let tools_arg = if use_tools {
            Some(tools_schema.as_slice())
        } else {
            None
        };

        let mut call_res: Result<StreamTurnOutput, String> = Err("未执行模型调用".to_string());
        for attempt in 0..=2usize {
            let attempt_res = call_openai_compat_stream(
                &http,
                &target,
                &messages,
                tools_arg,
                masker_opt.clone(),
                run_id,
                task_started,
                cancel,
                on_stream_event,
            )
            .await;
            match attempt_res {
                Ok(out) => {
                    call_res = Ok(out);
                    break;
                }
                Err(err) if use_tools && (err.contains("HTTP 400") || err.contains("HTTP 422")) => {
                    use_tools = false;
                    call_res = call_openai_compat_stream(
                        &http,
                        &target,
                        &messages,
                        None,
                        masker_opt.clone(),
                        run_id,
                        task_started,
                        cancel,
                        on_stream_event,
                    )
                    .await;
                    break;
                }
                Err(err) if attempt < 2 && !cancel.is_cancelled() && is_transient_llm_error(&err) => {
                    let backoff_secs = if attempt == 0 { 2 } else { 5 };
                    let notice = format!(
                        "⚡ 上游模型瞬时波动/流空闲超时（{}），{}s 后自动重试（第 {}/2 次）...",
                        truncate_preview(&err, 90),
                        backoff_secs,
                        attempt + 1
                    );
                    on_stream_event(TaskStreamEvent::narration(run_id, notice.clone()));
                    timeline_entries.push(json!({ "kind": "narration", "text": notice }));
                    tokio::select! {
                        _ = cancel.cancelled() => {
                            call_res = Err(err);
                            break;
                        }
                        _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
                    }
                    call_res = Err(err);
                }
                Err(err) => {
                    call_res = Err(err);
                    break;
                }
            }
        }
        let turn_res = match call_res {
            Ok(out) => {
                // Record REAL API-reported prompt & completion token usage!
                if let Some(u) = out.usage {
                    if u.prompt_tokens > 0 {
                        last_real_prompt_tokens = Some(u.prompt_tokens);
                    }
                    let delta_total = if u.total_tokens > 0 {
                        u.total_tokens
                    } else {
                        u.prompt_tokens.saturating_add(u.completion_tokens)
                    };
                    real_cumulative_tokens = real_cumulative_tokens.saturating_add(delta_total);
                } else {
                    let approx_in = estimate_messages_tokens(&messages);
                    let approx_out = estimate_text_tokens_accurate(&out.content)
                        + estimate_text_tokens_accurate(&out.thinking);
                    real_cumulative_tokens = real_cumulative_tokens
                        .saturating_add(approx_in)
                        .saturating_add(approx_out);
                }
                {
                    let db_usage = store
                        .lock()
                        .await
                        .estimate_run_context_usage(run_id, ctx_budget)
                        .ok();
                    let u = build_truthful_context_usage(
                        run_id,
                        ctx_budget,
                        &messages,
                        last_real_prompt_tokens,
                        real_cumulative_tokens,
                        live_folded_count,
                        live_compaction_count,
                        db_usage.as_ref(),
                    );
                    state.update_live_context_usage(&u);
                }
                out
            }
            Err(err) => {
                // Do NOT early-return and discard subagent results / conversation memory!
                // Record the error and fall through to the unified wrap-up & memory-persistence epilogue.
                stream_fatal_err = Some(err);
                break;
            }
        };

        if !turn_res.thinking.trim().is_empty() {
            if !combined_thinking.is_empty() {
                combined_thinking.push('\n');
            }
            combined_thinking.push_str(&turn_res.thinking);
            timeline_entries.push(json!({
                "kind": "thought",
                "text": turn_res.thinking,
                "elapsed_ms": task_started.elapsed().as_millis() as u64,
            }));
        }

        let (xml_calls, cleaned_content) = extract_xml_tool_calls(&turn_res.content);
        if cancel.is_cancelled() {
            let partial = if cleaned_content.trim().is_empty() {
                turn_res.content.trim().to_string()
            } else {
                cleaned_content.trim().to_string()
            };
            if !partial.is_empty() {
                final_content = partial;
            }
            break;
        }
        let calls = if !turn_res.tool_calls.is_empty() {
            turn_res.tool_calls
        } else {
            xml_calls
        };

        let operational =
            is_operational_task(trimmed_prompt, &req.target, !collected_steps.is_empty());

        // Swarm mode auto-legion if Commander answered on turn 0 without spawning workers on an operational target
        if exec_mode == ExecutionMode::Swarm
            && use_tools
            && !swarm_legion_ran
            && calls.is_empty()
            && operational
            && iter == 0
            && !cancel.is_cancelled()
        {
            swarm_legion_ran = true;
            let branches = vec![
                (
                    "Scout".to_string(),
                    format!("Scope & Tech Profiling for target `{}`: {}", req.target, trimmed_prompt),
                ),
                (
                    "Soldier".to_string(),
                    format!("Surface & Input Exploitation probes for `{}`: {}", req.target, trimmed_prompt),
                ),
            ];
            group_idx += 1;
            let grp_id = format!("grp_{run_id}_{group_idx}");
            let (swarm_summary, swarm_items) = execute_swarm_legion(
                state,
                ws,
                store,
                run_id,
                &cfg,
                &subagent_target,
                &host_env,
                &core_state,
                branches,
                cancel,
                task_started,
                on_swarm_event,
                on_stream_event,
            )
            .await;
            collected_steps.extend(swarm_items.clone());
            on_stream_event(TaskStreamEvent::step_group_updated(
                run_id,
                grp_id.clone(),
                "Swarm 并行集群协同",
                swarm_items.clone(),
            ));
            timeline_entries.push(json!({
                "kind": "step_group",
                "group_id": grp_id,
                "category": "subagent",
                "label": "Swarm 并行集群协同",
                "items": swarm_items,
            }));
            messages.push(json!({
                "role": "assistant",
                "content": if cleaned_content.is_empty() { "Launching Swarm branches." } else { &cleaned_content },
            }));
            messages.push(json!({
                "role": "user",
                "content": format!("Swarm Workers reported via L3 AgentMailbox:\n{swarm_summary}\nSynthesize grounded findings, run JEV verification if a vulnerability/flag was found, or continue probing."),
            }));
            iter += 1;
            continue;
        }

        if calls.is_empty() || !use_tools || single_shot_only {
            let candidate_content = if cleaned_content.is_empty() {
                turn_res.content.clone()
            } else {
                cleaned_content.clone()
            };

            // If user injected steering message while this turn was finishing, do NOT stop—absorb & continue!
            let injected_tail = state.drain_injected_user_messages(run_id);
            if !injected_tail.is_empty() && !single_shot_only && !cancel.is_cancelled() {
                let joined = injected_tail
                    .iter()
                    .map(|m| m.content.as_str())
                    .collect::<Vec<_>>()
                    .join("\n\n");
                if !candidate_content.trim().is_empty() {
                    timeline_entries.push(json!({
                        "kind": "narration",
                        "text": candidate_content.clone(),
                    }));
                }
                let notice = format!("💬 已实时吸收用户补充信息：{}", truncate_preview(&joined, 140));
                on_stream_event(TaskStreamEvent::narration(run_id, notice.clone()));
                timeline_entries.push(json!({ "kind": "narration", "text": notice }));
                messages.push(json!({ "role": "assistant", "content": candidate_content }));
                messages.push(json!({
                    "role": "user",
                    "content": format!(
                        "[用户在任务进行中实时补充的信息/纠偏指令，请立即结合当前进展优先响应并调整后续动作]\n{joined}"
                    ),
                }));
                iter += 1;
                continue;
            }

            // Active Async Subagent Lanes Guard: NEVER terminate the Main Agent right after dispatching
            // non-blocking subagent lanes! Push the Main Agent to keep advancing its own parallel hypotheses
            // or drain JEV-verified conclusions from completed lanes before closing out.
            let active_lane_count = lane_manager.active_count();
            if use_tools
                && active_lane_count > 0
                && !single_shot_only
                && !cancel.is_cancelled()
                && lane_wait_nudges < 32
            {
                lane_wait_nudges += 1;
                if lane_wait_nudges >= 2 {
                    // Event-driven bounded wait: wake immediately on lane completion, user stop, or mid-run injection!
                    tokio::select! {
                        biased;
                        _ = cancel.cancelled() => {}
                        _ = injection_notify.notified() => {}
                        _ = lane_manager.poll_lanes(None, 30) => {}
                    }
                    if cancel.is_cancelled() {
                        break;
                    }
                }
                let snaps = lane_manager.snapshot_lanes(None);
                let still_running: Vec<String> = snaps
                    .iter()
                    .filter(|s| matches!(s.status.as_str(), "queued" | "running"))
                    .map(|s| {
                        format!(
                            "- `{}` ({}, 已运行 {}s): {}",
                            s.lane_id,
                            s.agent,
                            s.elapsed_ms / 1000,
                            truncate_preview(&s.objective, 70)
                        )
                    })
                    .collect();
                let completed_now: Vec<String> = snaps
                    .iter()
                    .filter(|s| !matches!(s.status.as_str(), "queued" | "running"))
                    .map(|s| {
                        format!(
                            "- `{}` ({}): status={} | JEV={} | {}",
                            s.lane_id,
                            s.agent,
                            s.status,
                            s.jev_verdict,
                            truncate_preview(&s.summary, 240)
                        )
                    })
                    .collect();
                let continue_directive = if !still_running.is_empty() {
                    format!(
                        "[主对话非阻塞协同守卫 · 第 {} 次续推]\n当前仍有 {} 条外部/专家子 Agent 航道正在后台深度推进（享有 480s 深度取证窗口）：\n{}\n{}\n\n**请勿在派发子 Agent 后停下！**\n1. 若仍有未探索的攻击面、其他 MCP 工具（`mcp_call_server`）、Docker 容器、Skill 剧本或知识库线索，请立即自主调用工具并行推进你自己的主线或继续拉起新的并发航道；\n2. 若所有主线假设均已探索完毕，请调用 `poll_agent_lanes(wait_secs=35)` 等待后台航道返回经 JEV 核验的结论，综合所有已验证证据后再收口（严禁零证据猜想，零薛定谔铁律）。",
                        lane_wait_nudges,
                        still_running.len(),
                        still_running.join("\n"),
                        if completed_now.is_empty() {
                            String::new()
                        } else {
                            format!("\n已收口航道：\n{}", completed_now.join("\n"))
                        }
                    )
                } else {
                    format!(
                        "[异步子 Agent 航道已全部收口，请综合以下 JEV 结论验证并输出最终报告或继续深挖]\n{}",
                        completed_now.join("\n")
                    )
                };
                on_stream_event(TaskStreamEvent::narration(
                    run_id,
                    format!(
                        "⚡ 异步并发航道守护（运行中 {} 条）：继续自主推进主线并等待 JEV 闭环...",
                        still_running.len()
                    ),
                ));
                messages.push(json!({
                    "role": "assistant",
                    "content": candidate_content,
                }));
                messages.push(json!({
                    "role": "user",
                    "content": continue_directive,
                }));
                iter += 1;
                continue;
            }

            // Max-Tokens Truncation Recovery Guard: NEVER silently accept a half-written monologue truncated by max_tokens!
            if use_tools
                && calls.is_empty()
                && turn_res.finish_reason.as_deref() == Some("length")
                && iter + 1 < max_iters
                && !cancel.is_cancelled()
                && length_nudges < 3
            {
                length_nudges += 1;
                let source_text = if candidate_content.trim().is_empty() {
                    &turn_res.thinking
                } else {
                    &candidate_content
                };
                let char_len = source_text.chars().count();
                let compact_tail: String = if char_len > 1000 {
                    source_text.chars().skip(char_len - 1000).collect()
                } else {
                    source_text.clone()
                };
                on_stream_event(TaskStreamEvent::narration(
                    run_id,
                    format!(
                        "输出触发 max_tokens 截断（第 {length_nudges} 次自动续推）：收束推理并转入工具实证..."
                    ),
                ));
                messages.push(json!({
                    "role": "assistant",
                    "content": format!("...[truncated prior draft]\n{compact_tail}"),
                }));
                messages.push(json!({
                    "role": "user",
                    "content": "你上一轮输出因触及 max_tokens 被截断（finish_reason=length），且未调用任何工具。请停止冗长的脑内推演，立即调用工具直接读取目标关键依赖/二进制源码或运行短脚本实测验证假设！",
                }));
                continue;
            }

            // Anti-Premature-Stop Guard (CyberStrike autonomous loop):
            // Only nudge for scripts newly created in THIS turn (never stale prior-turn scripts)
            // and at most ONCE per script batch so the guard never nags 4 times in a row.
            let unexecuted: Vec<String> = core_state
                .unexecuted_scripts()
                .into_iter()
                .filter(|s| !turn_initial_created_scripts.contains(s))
                .collect();
            let should_script_nudge = !unexecuted.is_empty() && !script_nudge_used;
            let goal_needs_continuation = goal_auto_active
                && !plan_first
                && !honeypot_circuit_broken
                && !redline_halted
                && core_state.confirmed_anchors.is_empty()
                && looks_like_premature_stop(&candidate_content);
            let max_nudges = if goal_auto_active { 5 } else { 3 };
            if use_tools
                && !single_shot_only
                && !cancel.is_cancelled()
                && !honeypot_circuit_broken
                && !redline_halted
                && (should_script_nudge
                    || goal_needs_continuation
                    || (operational && looks_like_premature_stop(&candidate_content)))
                && nudge_count < max_nudges
            {
                nudge_count += 1;
                let nudge_msg = if should_script_nudge {
                    script_nudge_used = true;
                    for s in &unexecuted {
                        turn_initial_created_scripts.insert(s.clone());
                    }
                    format!(
                        "你已创建脚本 `{}` 但尚未执行。请调用 `run_shell` / `start_background_task` / `kali_host_exec` 运行该脚本（若策略已切换可忽略此提醒并继续推进 `{}` 阶段）。",
                        unexecuted.join(", "),
                        phase_display(&core_state.phase)
                    )
                } else if goal_auto_active {
                    format!(
                        "当前处于 Goal 自主推进模式（目标：{}），尚未达成 JEV 确认且未触发红线/蜜罐熔断。请继续调用工具深度推进 `{}` 阶段，直到取得 JEV 核验结果或穷尽授权攻击面。",
                        if effective_goal_text.is_empty() { "完成授权靶标研究" } else { effective_goal_text },
                        phase_display(&core_state.phase)
                    )
                } else {
                    format!(
                        "请勿半路停机或要求用户继续追问。当前处于 CyberStrike `{}` 阶段，请立即调用工具继续执行探测与验证，直到捕获目标结果或彻底穷尽高优先级攻击面。",
                        phase_display(&core_state.phase)
                    )
                };
                on_stream_event(TaskStreamEvent::narration(
                    run_id,
                    format!("反早退守卫触发（第 {nudge_count} 次自动续推）：{nudge_msg}"),
                ));
                messages.push(json!({
                    "role": "assistant",
                    "content": candidate_content,
                }));
                messages.push(json!({
                    "role": "user",
                    "content": nudge_msg,
                }));
                iter += 1;
                continue;
            }

            // JEV Trigger ③: Completion check if flag was detected in final answer
            if let Some(flag_found) = detect_flag_candidate(&candidate_content) {
                let flag_norm = flag_found.trim().to_ascii_lowercase();
                if !flag_norm.is_empty() && !captured_flags.contains(&flag_norm) {
                    let art_dir = ws.run_artifacts_dir(run_id);
                    let _ = fs::create_dir_all(&art_dir);
                    let flag_ev = art_dir.join("captured_flag.txt");
                    let _ = fs::write(&flag_ev, &flag_found);
                    if let Some(Verdict::Confirmed { .. }) = run_jev_finding_validation(
                        state,
                        ws,
                        store,
                        run_id,
                        &milestone_id,
                        &cfg,
                        &format!("Captured target flag: {flag_found}"),
                        "agent_final_verification",
                        &candidate_content,
                        &flag_ev.display().to_string(),
                    )
                    .await
                    {
                        captured_flags.insert(flag_norm);
                    }
                }
            }

            final_content = candidate_content;
            break;
        }

        if iter + 1 >= max_iters {
            let candidate_content = if cleaned_content.is_empty() {
                turn_res.content.clone()
            } else {
                cleaned_content.clone()
            };
            if cancel.is_cancelled() {
                final_content = candidate_content;
                break;
            }
            on_stream_event(TaskStreamEvent::narration(
                run_id,
                format!("达到最大推理步数上限（{max_iters} 轮），正在汇总已验证成果并生成完整报告..."),
            ));
            if !candidate_content.trim().is_empty() {
                messages.push(json!({
                    "role": "assistant",
                    "content": candidate_content,
                }));
            }
            messages.push(json!({
                "role": "user",
                "content": "已达到本轮最大工具调用步数上限，请停止调用工具，立即基于前述真实工具输出与已生成的脚本/工件，输出完整、结构化的最终报告（明确给出已还原的漏洞链或逆向算法、精确 Flag、复现脚本路径、核心证据路径及剩余待验证点）。",
            }));
            let synthesized = match call_openai_compat_stream(
                &http,
                &target,
                &messages,
                None,
                masker_opt,
                run_id,
                task_started,
                cancel,
                on_stream_event,
            )
            .await
            {
                Ok(wrap_out) => {
                    if !wrap_out.thinking.trim().is_empty() {
                        if !combined_thinking.is_empty() {
                            combined_thinking.push('\n');
                        }
                        combined_thinking.push_str(&wrap_out.thinking);
                        timeline_entries.push(json!({
                            "kind": "thought",
                            "text": wrap_out.thinking,
                            "elapsed_ms": task_started.elapsed().as_millis() as u64,
                        }));
                    }
                    let (_, cleaned_wrap) = extract_xml_tool_calls(&wrap_out.content);
                    let chosen = if cleaned_wrap.trim().is_empty() {
                        wrap_out.content
                    } else {
                        cleaned_wrap
                    };
                    if chosen.trim().is_empty() {
                        candidate_content
                    } else {
                        chosen
                    }
                }
                Err(_) => candidate_content,
            };

            if let Some(flag_found) = detect_flag_candidate(&synthesized) {
                let flag_norm = flag_found.trim().to_ascii_lowercase();
                if !flag_norm.is_empty() && !captured_flags.contains(&flag_norm) {
                    let art_dir = ws.run_artifacts_dir(run_id);
                    let _ = fs::create_dir_all(&art_dir);
                    let flag_ev = art_dir.join("captured_flag.txt");
                    let _ = fs::write(&flag_ev, &flag_found);
                    if let Some(Verdict::Confirmed { .. }) = run_jev_finding_validation(
                        state,
                        ws,
                        store,
                        run_id,
                        &milestone_id,
                        &cfg,
                        &format!("Captured target flag: {flag_found}"),
                        "agent_final_verification",
                        &synthesized,
                        &flag_ev.display().to_string(),
                    )
                    .await
                    {
                        captured_flags.insert(flag_norm);
                    }
                }
            }

            final_content = synthesized;
            break;
        }

        let phase_narration = if cleaned_content.trim().is_empty() {
            auto_phase_narration(&calls)
        } else {
            cleaned_content.clone()
        };
        if !phase_narration.trim().is_empty() {
            on_stream_event(TaskStreamEvent::narration(run_id, phase_narration.clone()));
            timeline_entries.push(json!({
                "kind": "narration",
                "text": phase_narration,
            }));
        }

        let api_tool_calls: Vec<Value> = calls
            .iter()
            .map(|c| {
                json!({
                    "id": c.id,
                    "type": "function",
                    "function": {
                        "name": c.name,
                        "arguments": c.arguments_json,
                    }
                })
            })
            .collect();
        messages.push(json!({
            "role": "assistant",
            "content": if cleaned_content.is_empty() { Value::Null } else { Value::String(cleaned_content.clone()) },
            "tool_calls": api_tool_calls.clone(),
        }));
        {
            let mut sm = SessionMessageRecord::new(run_id, "assistant", &cleaned_content);
            sm.tool_calls_json = Some(serde_json::to_string(&api_tool_calls).unwrap_or_default());
            let g = store.lock().await;
            let _ = g.append_session_message(&sm);
        }
        if !cleaned_content.trim().is_empty() {
            if let Some(orch) = lane_manager.orchestrator() {
                orch.record_root_turn("assistant", &cleaned_content);
            }
        }

        // Partition consecutive tool calls in this iteration by category
        let mut category_runs: Vec<(&'static str, &'static str, Vec<&ParsedToolCall>)> = Vec::new();
        for call in &calls {
            let (cat, label) = classify_tool_call(&call.name);
            if let Some(last) = category_runs.last_mut() {
                if last.0 == cat {
                    last.2.push(call);
                    continue;
                }
            }
            category_runs.push((cat, label, vec![call]));
        }

        for (cat, cat_label, run_calls) in category_runs {
            group_idx += 1;
            let grp_id = format!("grp_{run_id}_{group_idx}");
            let mut items_state: Vec<StepStreamItem> = run_calls
                .iter()
                .map(|c| build_pending_step_item(c))
                .collect();

            on_stream_event(TaskStreamEvent::step_group_updated(
                run_id,
                grp_id.clone(),
                cat_label,
                items_state.clone(),
            ));

            // Execute same-turn `delegate_to_worker` / `spawn_observer` batches concurrently in parallel (up to configured concurrency, max 16).
            let mut parallel_slots: Option<Vec<Option<(Value, String, StepStreamItem)>>> = if cat == "subagent"
                && run_calls.len() > 1
                && run_calls
                    .iter()
                    .all(|c| matches!(c.name.as_str(), "delegate_to_worker" | "spawn_observer"))
            {
                delegation_count += run_calls.len();
                http_probe_streak = 0;

                enum ParallelDelegationUiEvent {
                    Swarm(SwarmEvent),
                    Stream(TaskStreamEvent),
                }

                // v0.6.6 §3.2: Converge MasterWorker default concurrency to 3 (Cluster default 5, max 8),
                // and drop scan concurrency to 1 under TargetBackpressure Throttled/CircuitOpen.
                let mode_default_cap = match exec_mode {
                    ExecutionMode::Solo | ExecutionMode::Fast => 1,
                    ExecutionMode::MasterWorker => 3,
                    ExecutionMode::Swarm => 8,
                };
                let cfg_conc = crate::state::lock_or_recover(&state.general_settings)
                    .max_concurrency
                    .clamp(1, mode_default_cap);
                let max_conc = backpressure
                    .effective_scan_cap(cfg_conc, None)
                    .max(1);
                let sem = Arc::new(tokio::sync::Semaphore::new(max_conc));
                let (ev_tx, mut ev_rx) =
                    tokio::sync::mpsc::unbounded_channel::<ParallelDelegationUiEvent>();
                let mut join_set: tokio::task::JoinSet<(usize, Value, String, StepStreamItem)> =
                    tokio::task::JoinSet::new();
                let mut batch_args: Vec<Value> = Vec::with_capacity(run_calls.len());

                for (idx, call) in run_calls.iter().enumerate() {
                    let args_val: Value =
                        serde_json::from_str(&call.arguments_json).unwrap_or_else(|_| json!({}));
                    record_script_tracking(&mut core_state, &call.name, &args_val);
                    batch_args.push(args_val.clone());

                    let permit_sem = Arc::clone(&sem);
                    let tx_w = ev_tx.clone();
                    let st_c = state.clone_lightweight_for_swarm();
                    let ws_c = ws.clone();
                    let store_c = Arc::clone(store);
                    let run_c = run_id.to_string();
                    let cfg_c = cfg.clone();
                    let tgt_c = subagent_target.clone();
                    let host_c = host_env.to_string();
                    let selected_sub_c = req.subagent.clone();
                    let core_c = core_state.clone();
                    let cancel_c = cancel.clone();
                    let call_name_c = call.name.clone();
                    let call_id_c = call.id.clone();
                    let fallback_prompt_c = trimmed_prompt.to_string();

                    join_set.spawn(async move {
                        let _permit = permit_sem.acquire_owned().await.ok();
                        if cancel_c.is_cancelled() {
                            return (
                                idx,
                                args_val,
                                "子智能体委派已被用户中断。".to_string(),
                                StepStreamItem {
                                    id: call_id_c,
                                    kind: format!("subagent:{call_name_c}"),
                                    title: "子智能体委派 (已中断)".to_string(),
                                    detail: "stopped".to_string(),
                                    status: Some("error".to_string()),
                                    output_preview: Some("任务已中断".to_string()),
                                    exit_code: None,
                                    verdict_status: None,
                                    evidence_path: None,
                                    elapsed_ms: Some(0),
                                },
                            );
                        }

                        let mut swarm_tx = {
                            let tx = tx_w.clone();
                            move |ev: SwarmEvent| {
                                let _ = tx.send(ParallelDelegationUiEvent::Swarm(ev));
                            }
                        };
                        let mut stream_tx = {
                            let tx = tx_w.clone();
                            move |ev: TaskStreamEvent| {
                                let _ = tx.send(ParallelDelegationUiEvent::Stream(ev));
                            }
                        };

                        let (out_str, item) = if call_name_c == "spawn_observer" {
                            let claim = args_val
                                .get("target_claim")
                                .and_then(Value::as_str)
                                .unwrap_or(&fallback_prompt_c);
                            let ev = args_val.get("evidence_path").and_then(Value::as_str);
                            execute_observer_audit(
                                &st_c,
                                &ws_c,
                                &store_c,
                                &run_c,
                                &cfg_c,
                                &tgt_c,
                                &host_c,
                                &core_c,
                                claim,
                                ev,
                                &cancel_c,
                                task_started,
                                &mut swarm_tx,
                                &mut stream_tx,
                            )
                            .await
                        } else {
                            let objective = args_val
                                .get("objective")
                                .and_then(Value::as_str)
                                .unwrap_or(&fallback_prompt_c);
                            let cmd_hint = args_val.get("command_hint").and_then(Value::as_str);
                            let req_specialist = args_val
                                .get("specialist")
                                .or_else(|| args_val.get("subagent"))
                                .and_then(Value::as_str);
                            execute_master_worker_delegation(
                                &st_c,
                                &ws_c,
                                &store_c,
                                &run_c,
                                &cfg_c,
                                &tgt_c,
                                &host_c,
                                selected_sub_c.as_deref(),
                                req_specialist,
                                &core_c,
                                objective,
                                cmd_hint,
                                exec_mode == ExecutionMode::Swarm,
                                &cancel_c,
                                task_started,
                                &mut swarm_tx,
                                &mut stream_tx,
                            )
                            .await
                        };
                        (idx, args_val, out_str, item)
                    });
                }
                drop(ev_tx);

                let mut slots: Vec<Option<(Value, String, StepStreamItem)>> =
                    (0..run_calls.len()).map(|_| None).collect();
                let mut rx_open = true;
                loop {
                    if !rx_open && join_set.is_empty() {
                        break;
                    }
                    tokio::select! {
                        biased;
                        _ = cancel.cancelled() => {
                            join_set.abort_all();
                            break;
                        }
                        maybe_ev = ev_rx.recv(), if rx_open => {
                            match maybe_ev {
                                Some(ParallelDelegationUiEvent::Swarm(ev)) => on_swarm_event(ev),
                                Some(ParallelDelegationUiEvent::Stream(ev)) => on_stream_event(ev),
                                None => { rx_open = false; }
                            }
                        }
                        maybe_res = join_set.join_next(), if !join_set.is_empty() => {
                            if let Some(Ok((idx, args_val, out_str, mut step_item))) = maybe_res {
                                step_item.id = run_calls[idx].id.clone();
                                items_state[idx] = step_item.clone();
                                slots[idx] = Some((args_val, out_str, step_item));
                                on_stream_event(TaskStreamEvent::step_group_updated(
                                    run_id,
                                    grp_id.clone(),
                                    cat_label,
                                    items_state.clone(),
                                ));
                            }
                        }
                    }
                }
                while let Ok(ev) = ev_rx.try_recv() {
                    match ev {
                        ParallelDelegationUiEvent::Swarm(e) => on_swarm_event(e),
                        ParallelDelegationUiEvent::Stream(e) => on_stream_event(e),
                    }
                }
                // Fill any panic fallback slot cleanly so tool_call_id parity holds
                for idx in 0..run_calls.len() {
                    if slots[idx].is_none() {
                        let c = run_calls[idx];
                        slots[idx] = Some((
                            batch_args[idx].clone(),
                            "子智能体并发执行异常退出。".to_string(),
                            StepStreamItem {
                                id: c.id.clone(),
                                kind: format!("subagent:{}", c.name),
                                title: "子智能体异常退出".to_string(),
                                detail: "error".to_string(),
                                status: Some("error".to_string()),
                                output_preview: Some("worker join error".to_string()),
                                exit_code: Some(1),
                                verdict_status: None,
                                evidence_path: None,
                                elapsed_ms: Some(0),
                            },
                        ));
                    }
                }
                Some(slots)
            } else {
                None
            };

            let mut completed_in_group = 0usize;
            for (idx, call) in run_calls.iter().enumerate() {
                if cancel.is_cancelled()
                    && parallel_slots
                        .as_ref()
                        .and_then(|s| s[idx].as_ref())
                        .is_none()
                {
                    break;
                }
                let (args_val, mut tool_output, mut step_item) =
                    if let Some(precomputed) = parallel_slots.as_mut().and_then(|s| s[idx].take()) {
                        precomputed
                    } else if completed_in_group > 0
                        && !state.peek_injected_user_messages(run_id).is_empty()
                    {
                        let args_val: Value =
                            serde_json::from_str(&call.arguments_json).unwrap_or_else(|_| json!({}));
                        let skip_msg =
                            "已跳过：用户在任务进行中插入了新的实时补充指令，请立即在下一轮优先响应用户指令。"
                                .to_string();
                        let skip_item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "guard".to_string(),
                            title: format!("已让位给用户插话: {}", call.name),
                            detail: "优先响应实时补充指令".to_string(),
                            status: Some("done".to_string()),
                            output_preview: Some(skip_msg.clone()),
                            exit_code: Some(0),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(0),
                        };
                        (args_val, skip_msg, skip_item)
                    } else {
                        let args_val: Value =
                            serde_json::from_str(&call.arguments_json).unwrap_or_else(|_| json!({}));
                        record_script_tracking(&mut core_state, &call.name, &args_val);

                        let (tool_output, step_item) = match call.name.as_str() {
                    "delegate_to_worker" => {
                        delegation_count += 1;
                        http_probe_streak = 0;
                        let objective = args_val
                            .get("objective")
                            .and_then(Value::as_str)
                            .unwrap_or(trimmed_prompt);
                        let cmd_hint = args_val.get("command_hint").and_then(Value::as_str);
                        let req_specialist = args_val
                            .get("specialist")
                            .or_else(|| args_val.get("subagent"))
                            .and_then(Value::as_str);
                        execute_master_worker_delegation(
                            state,
                            ws,
                            store,
                            run_id,
                            &cfg,
                            &subagent_target,
                            &host_env,
                            req.subagent.as_deref(),
                            req_specialist,
                            &core_state,
                            objective,
                            cmd_hint,
                            exec_mode == ExecutionMode::Swarm,
                            cancel,
                            task_started,
                            on_swarm_event,
                            on_stream_event,
                        )
                        .await
                    }
                    "spawn_observer" => {
                        let claim = args_val
                            .get("target_claim")
                            .and_then(Value::as_str)
                            .unwrap_or(trimmed_prompt);
                        let ev = args_val.get("evidence_path").and_then(Value::as_str);
                        execute_observer_audit(
                            state,
                            ws,
                            store,
                            run_id,
                            &cfg,
                            &subagent_target,
                            &host_env,
                            &core_state,
                            claim,
                            ev,
                            cancel,
                            task_started,
                            on_swarm_event,
                            on_stream_event,
                        )
                        .await
                    }
                    "spawn_agent" => {
                        delegation_count += 1;
                        http_probe_streak = 0;
                        let role_s = args_val
                            .get("role")
                            .or_else(|| args_val.get("agent"))
                            .and_then(Value::as_str)
                            .unwrap_or("web_auditor");
                        let task_s = args_val
                            .get("task")
                            .or_else(|| args_val.get("objective"))
                            .and_then(Value::as_str)
                            .unwrap_or(trimmed_prompt);
                        let fork_turns = args_val
                            .get("fork_turns")
                            .and_then(Value::as_str)
                            .and_then(handler_core::ForkTurnsPolicy::parse)
                            .unwrap_or(handler_core::ForkTurnsPolicy::None);
                        let evidence_paths: Vec<String> = args_val
                            .get("evidence_paths")
                            .and_then(Value::as_array)
                            .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
                            .unwrap_or_default();
                        let ws_host = ws.root().display().to_string();
                        let ws_exec = handler_core::HostExecContext::map_host_path_to_linux(&ws_host);
                        let ceiling = handler_core::PermissionCeiling::from_jev_guard_mode(
                            state.get_effective_jev_guard_mode(run_id),
                        );
                        let host_ctx = if host_env.starts_with("wsl") {
                            handler_core::HostExecContext::for_wsl(
                                &cfg.shell.wsl_distro,
                                ws_host,
                                ws_exec,
                                ceiling,
                            )
                        } else {
                            handler_core::HostExecContext::for_local(ws_host, ceiling)
                        };
                        let (out_text, ok_flag) = match lane_manager.spawn_agent_primitive(
                            state,
                            ws,
                            store,
                            &cfg,
                            &subagent_target,
                            &host_env,
                            role_s,
                            task_s,
                            fork_turns,
                            None,
                            evidence_paths,
                            Some(host_ctx),
                            task_started,
                        ) {
                            Ok(v) => (serde_json::to_string_pretty(&v).unwrap_or_default(), true),
                            Err(e) => (json!({ "ok": false, "error": e }).to_string(), false),
                        };
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "swarm".to_string(),
                            title: format!("spawn_agent ({role_s}, fork={})", fork_turns.as_str()),
                            detail: truncate_preview(task_s, 140),
                            status: Some(if ok_flag { "done" } else { "failed" }.to_string()),
                            output_preview: Some(truncate_preview(&out_text, 800)),
                            exit_code: if ok_flag { Some(0) } else { None },
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(task_started.elapsed().as_millis() as u64),
                        };
                        (out_text, item)
                    }
                    "send_message" => {
                        let aid = args_val.get("agent_id").and_then(Value::as_str).unwrap_or("");
                        let content = args_val.get("content").and_then(Value::as_str).unwrap_or("");
                        let (out_text, ok_flag) = match lane_manager.send_message_primitive(aid, content) {
                            Ok(v) => (serde_json::to_string_pretty(&v).unwrap_or_default(), true),
                            Err(e) => (json!({ "ok": false, "error": e }).to_string(), false),
                        };
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "swarm".to_string(),
                            title: format!("send_message -> `{aid}` (不触发新轮次)"),
                            detail: truncate_preview(content, 120),
                            status: Some(if ok_flag { "done" } else { "failed" }.to_string()),
                            output_preview: Some(out_text.clone()),
                            exit_code: if ok_flag { Some(0) } else { None },
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(task_started.elapsed().as_millis() as u64),
                        };
                        (out_text, item)
                    }
                    "followup_task" => {
                        let aid = args_val.get("agent_id").and_then(Value::as_str).unwrap_or("");
                        let task_s = args_val.get("task").and_then(Value::as_str).unwrap_or("");
                        let (out_text, ok_flag) = match lane_manager.followup_task_primitive(
                            state,
                            ws,
                            store,
                            &cfg,
                            &subagent_target,
                            &host_env,
                            aid,
                            task_s,
                            task_started,
                        ) {
                            Ok(v) => (serde_json::to_string_pretty(&v).unwrap_or_default(), true),
                            Err(e) => (json!({ "ok": false, "error": e }).to_string(), false),
                        };
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "swarm".to_string(),
                            title: format!("followup_task -> `{aid}` (复用会话上下文)"),
                            detail: truncate_preview(task_s, 140),
                            status: Some(if ok_flag { "done" } else { "failed" }.to_string()),
                            output_preview: Some(out_text.clone()),
                            exit_code: if ok_flag { Some(0) } else { None },
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(task_started.elapsed().as_millis() as u64),
                        };
                        (out_text, item)
                    }
                    "wait_agent" => {
                        let ids: Vec<String> = args_val
                            .get("agent_ids")
                            .and_then(Value::as_array)
                            .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
                            .unwrap_or_default();
                        let wait_all = args_val
                            .get("mode")
                            .and_then(Value::as_str)
                            .is_some_and(|m| m.eq_ignore_ascii_case("all"));
                        let timeout_secs = args_val
                            .get("timeout_secs")
                            .and_then(Value::as_u64)
                            .unwrap_or(30);
                        let res_val = tokio::select! {
                            biased;
                            _ = cancel.cancelled() => json!({ "interrupted": true, "reason": "cancelled_by_user" }),
                            _ = injection_notify.notified() => json!({ "interrupted": true, "reason": "user_injection_received" }),
                            v = lane_manager.wait_agent_primitive(&ids, wait_all, timeout_secs) => v,
                        };
                        let out_text = serde_json::to_string_pretty(&res_val).unwrap_or_default();
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "swarm".to_string(),
                            title: format!("wait_agent (mode={}, {}s)", if wait_all { "all" } else { "any" }, timeout_secs),
                            detail: format!("targets={}", ids.len()),
                            status: Some("done".to_string()),
                            output_preview: Some(truncate_preview(&out_text, 1200)),
                            exit_code: Some(0),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(task_started.elapsed().as_millis() as u64),
                        };
                        (out_text, item)
                    }
                    "interrupt_agent" => {
                        let aid = args_val.get("agent_id").and_then(Value::as_str).unwrap_or("");
                        let reason = args_val.get("reason").and_then(Value::as_str).unwrap_or("redirect");
                        let (out_text, ok_flag) = match lane_manager.interrupt_agent_primitive(aid, reason) {
                            Ok(v) => (serde_json::to_string_pretty(&v).unwrap_or_default(), true),
                            Err(e) => (json!({ "ok": false, "error": e }).to_string(), false),
                        };
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "swarm".to_string(),
                            title: format!("interrupt_agent `{aid}` (软中断保留上下文)"),
                            detail: reason.to_string(),
                            status: Some(if ok_flag { "done" } else { "failed" }.to_string()),
                            output_preview: Some(out_text.clone()),
                            exit_code: if ok_flag { Some(0) } else { None },
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(task_started.elapsed().as_millis() as u64),
                        };
                        (out_text, item)
                    }
                    "list_agents" => {
                        let res_val = lane_manager.list_agents_primitive();
                        let out_text = serde_json::to_string_pretty(&res_val).unwrap_or_default();
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "swarm".to_string(),
                            title: "list_agents (智能体树与终态视图)".to_string(),
                            detail: exec_mode.as_v06_str().to_string(),
                            status: Some("done".to_string()),
                            output_preview: Some(truncate_preview(&out_text, 1200)),
                            exit_code: Some(0),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(task_started.elapsed().as_millis() as u64),
                        };
                        (out_text, item)
                    }
                    "close_agent" => {
                        let aid = args_val.get("agent_id").and_then(Value::as_str).unwrap_or("");
                        let reason = args_val.get("reason").and_then(Value::as_str).unwrap_or("closed_by_commander");
                        let (out_text, ok_flag) = match lane_manager.close_agent_primitive(aid, reason) {
                            Ok(v) => (serde_json::to_string_pretty(&v).unwrap_or_default(), true),
                            Err(e) => (json!({ "ok": false, "error": e }).to_string(), false),
                        };
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "swarm".to_string(),
                            title: format!("close_agent `{aid}`"),
                            detail: reason.to_string(),
                            status: Some(if ok_flag { "done" } else { "failed" }.to_string()),
                            output_preview: Some(out_text.clone()),
                            exit_code: if ok_flag { Some(0) } else { None },
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(task_started.elapsed().as_millis() as u64),
                        };
                        (out_text, item)
                    }
                    "spawn_agent_lane" => {
                        delegation_count += 1;
                        http_probe_streak = 0;
                        let agent_name = args_val
                            .get("agent")
                            .or_else(|| args_val.get("specialist"))
                            .and_then(Value::as_str)
                            .unwrap_or("web_auditor");
                        let objective = args_val
                            .get("objective")
                            .and_then(Value::as_str)
                            .unwrap_or(trimmed_prompt);
                        let surface_key = args_val.get("surface_key").and_then(Value::as_str);
                        let jev_required = args_val
                            .get("jev_required")
                            .and_then(Value::as_bool)
                            .unwrap_or(true);
                        let max_followup = args_val
                            .get("max_followup_rounds")
                            .and_then(Value::as_u64)
                            .unwrap_or(1) as usize;
                        let res_val = lane_manager.spawn_lane(
                            state,
                            ws,
                            store,
                            &cfg,
                            &subagent_target,
                            &host_env,
                            &core_state,
                            agent_name,
                            objective,
                            surface_key,
                            jev_required,
                            max_followup,
                            task_started,
                        );
                        let out_text = serde_json::to_string_pretty(&res_val).unwrap_or_default();
                        let lane_label = res_val
                            .get("lane_id")
                            .and_then(Value::as_str)
                            .unwrap_or(agent_name);
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "swarm".to_string(),
                            title: format!("异步航道拉起 `{lane_label}` ({agent_name})"),
                            detail: truncate_preview(objective, 160),
                            status: Some("done".to_string()),
                            output_preview: Some(truncate_preview(&out_text, 800)),
                            exit_code: Some(0),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(task_started.elapsed().as_millis() as u64),
                        };
                        (out_text, item)
                    }
                    "poll_agent_lanes" => {
                        let filter_ids: Option<Vec<String>> = args_val
                            .get("lane_ids")
                            .and_then(Value::as_array)
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(Value::as_str)
                                    .map(ToString::to_string)
                                    .collect()
                            });
                        let wait_secs = args_val
                            .get("wait_secs")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        let res_val = tokio::select! {
                            biased;
                            _ = cancel.cancelled() => json!({ "active_lanes": lane_manager.active_count(), "confirmed_lanes": 0, "interrupted": true, "reason": "cancelled_by_user" }),
                            _ = injection_notify.notified() => json!({ "active_lanes": lane_manager.active_count(), "confirmed_lanes": 0, "interrupted": true, "reason": "user_injection_received" }),
                            v = lane_manager.poll_lanes(filter_ids.as_deref(), wait_secs) => v,
                        };
                        let out_text = serde_json::to_string_pretty(&res_val).unwrap_or_default();
                        let active = res_val.get("active_lanes").and_then(Value::as_u64).unwrap_or(0);
                        let confirmed = res_val
                            .get("confirmed_lanes")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "swarm".to_string(),
                            title: format!("异步航道状态汇总（运行中 {active} · JEV 确认 {confirmed}）"),
                            detail: format!("wait_secs={wait_secs}"),
                            status: Some("done".to_string()),
                            output_preview: Some(truncate_preview(&out_text, 1200)),
                            exit_code: Some(0),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(task_started.elapsed().as_millis() as u64),
                        };
                        (out_text, item)
                    }
                    "send_lane_directive" => {
                        let lane_id = args_val
                            .get("lane_id")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let directive = args_val
                            .get("directive")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let out_text = match lane_manager.send_directive(lane_id, directive) {
                            Ok(v) => serde_json::to_string_pretty(&v).unwrap_or_default(),
                            Err(e) => json!({ "ok": false, "error": e }).to_string(),
                        };
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "swarm".to_string(),
                            title: format!("向航道 `{lane_id}` 追加指令"),
                            detail: truncate_preview(directive, 140),
                            status: Some("done".to_string()),
                            output_preview: Some(out_text.clone()),
                            exit_code: Some(0),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(task_started.elapsed().as_millis() as u64),
                        };
                        (out_text, item)
                    }
                    "close_agent_lane" => {
                        let lane_id = args_val
                            .get("lane_id")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let reason = args_val.get("reason").and_then(Value::as_str);
                        let out_text = match lane_manager.close_lane(lane_id, reason) {
                            Ok(v) => serde_json::to_string_pretty(&v).unwrap_or_default(),
                            Err(e) => json!({ "ok": false, "error": e }).to_string(),
                        };
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "swarm".to_string(),
                            title: format!("关闭异步航道 `{lane_id}`"),
                            detail: reason.unwrap_or("主 Agent 主动收口").to_string(),
                            status: Some("done".to_string()),
                            output_preview: Some(out_text.clone()),
                            exit_code: Some(0),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(task_started.elapsed().as_millis() as u64),
                        };
                        (out_text, item)
                    }
                    "dispatch_swarm_legion" => {
                        swarm_legion_ran = true;
                        delegation_count += 1;
                        http_probe_streak = 0;
                        let branches: Vec<(String, String)> = args_val
                            .get("branches")
                            .and_then(Value::as_array)
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|b| {
                                        let r = b.get("role").and_then(Value::as_str)?.to_string();
                                        let o = b
                                            .get("objective")
                                            .and_then(Value::as_str)?
                                            .to_string();
                                        Some((r, o))
                                    })
                                    .collect()
                            })
                            .filter(|v: &Vec<(String, String)>| !v.is_empty())
                            .unwrap_or_else(|| {
                                vec![
                                    ("Scout".to_string(), format!("Recon `{}`", req.target)),
                                    ("Soldier".to_string(), trimmed_prompt.to_string()),
                                ]
                            });
                        let (sum, sub_items) = execute_swarm_legion(
                            state,
                            ws,
                            store,
                            run_id,
                            &cfg,
                            &subagent_target,
                            &host_env,
                            &core_state,
                            branches,
                            cancel,
                            task_started,
                            on_swarm_event,
                            on_stream_event,
                        )
                        .await;
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "swarm".to_string(),
                            title: format!("Swarm 并行执行 ({} 分支)", sub_items.len()),
                            detail: "已完成集群并发探针与 L3 黑板汇总".to_string(),
                            status: Some("done".to_string()),
                            output_preview: Some(truncate_preview(&sum, 1800)),
                            exit_code: Some(0),
                            verdict_status: None,
                            evidence_path: sub_items.first().and_then(|s| s.evidence_path.clone()),
                            elapsed_ms: Some(task_started.elapsed().as_millis() as u64),
                        };
                        (sum, item)
                    }
                    "record_wp_step" => {
                        let stage = args_val
                            .get("stage")
                            .and_then(Value::as_str)
                            .unwrap_or("analysis")
                            .trim();
                        let title_raw = args_val
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or("关键推理步骤")
                            .trim();
                        let summary_raw = args_val
                            .get("summary")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim();
                        let is_pivot = args_val
                            .get("branch_from_parent")
                            .and_then(Value::as_bool)
                            .unwrap_or(stage == "pivot");
                        wp_step_index += 1;
                        steps_in_milestone = 0;
                        let stage_bucket = match stage {
                            "recon" | "scope_recon" | "surface_discovery" => "recon",
                            "analysis" | "script" => "analysis",
                            "exploit" | "exploitation" => "exploit",
                            "pivot" => "pivot",
                            "confirmed" => "confirmed",
                            _ => "analysis",
                        };
                        let anchor_parent = if is_pivot {
                            prev_milestone_id
                                .clone()
                                .unwrap_or_else(|| root_milestone_id.clone())
                        } else if let Some(hub_id) = stage_hub_ids.get(stage_bucket) {
                            hub_id.clone()
                        } else {
                            root_milestone_id.clone()
                        };
                        let stage_tag = match stage {
                            "recon" => "信息收集",
                            "analysis" => "漏洞分析",
                            "exploit" => "构造利用",
                            "pivot" => "思路切换",
                            "confirmed" => "战果确认",
                            _ => stage,
                        };
                        let ntype = match stage {
                            "recon" | "surface" | "surface_discovery" => NodeType::Surface,
                            "pivot" => NodeType::Lesson,
                            "confirmed" | "finding" => NodeType::Finding,
                            "capability" => NodeType::Capability,
                            _ => NodeType::Hypothesis,
                        };
                        let skind = match stage {
                            "recon" | "surface" | "surface_discovery" => StepKind::Recon,
                            "exploit" | "exploitation" => StepKind::Exploit,
                            "pivot" => StepKind::Pivot,
                            "confirmed" | "finding" => StepKind::Verdict,
                            "verify" => StepKind::Verify,
                            _ => StepKind::Plan,
                        };
                        let mut wp_node = GraphNode::new(
                            run_id,
                            ntype,
                            format!("#{wp_step_index} [{stage_tag}] {}", truncate_preview(title_raw, 48)),
                            truncate_preview(summary_raw, 280),
                        )
                        .with_parent_nodes(vec![anchor_parent.clone()]);
                        if stage == "confirmed" {
                            wp_node.verdict_status = Some(handler_core::VerdictStatus::Confirmed);
                        }
                        let new_id = wp_node.id.clone();
                        let rel = if is_pivot || anchor_parent == root_milestone_id {
                            handler_core::EdgeRelation::BranchesTo
                        } else if stage == "confirmed" || stage == "finding" {
                            handler_core::EdgeRelation::Verifies
                        } else if stage == "capability" {
                            handler_core::EdgeRelation::Unlocks
                        } else {
                            handler_core::EdgeRelation::Derives
                        };
                        {
                            let g = store.lock().await;
                            let _ = g.insert_node(&wp_node);
                            let _ = g.insert_edge(&GraphEdge::new(
                                run_id,
                                &anchor_parent,
                                &new_id,
                                rel,
                            ));
                            let _ = g.upsert_execution_step(&ExecutionStepRecord {
                                id: call.id.clone(),
                                run_id: run_id.to_string(),
                                global_seq: wp_step_index as i64,
                                phase: stage_bucket.to_string(),
                                step_kind: skind,
                                title: format!("[{stage_tag}] {}", truncate_preview(title_raw, 64)),
                                detail: truncate_preview(summary_raw, 220),
                                status: "done".to_string(),
                                evidence_path: None,
                                node_id: Some(new_id.clone()),
                                elapsed_ms: Some(1),
                                exit_code: Some(0),
                                termination_reason: None,
                                created_at: chrono::Utc::now().to_rfc3339(),
                            });
                        }
                        stage_hub_ids
                            .entry(stage_bucket.to_string())
                            .or_insert_with(|| new_id.clone());
                        prev_milestone_id = Some(milestone_id.clone());
                        milestone_id = new_id.clone();
                        current_wp_stage = stage.to_string();
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: skind.as_str().to_string(),
                            title: wp_node.title.clone(),
                            detail: truncate_preview(summary_raw, 120),
                            status: Some("done".to_string()),
                            output_preview: Some(summary_raw.to_string()),
                            exit_code: Some(0),
                            verdict_status: if stage == "confirmed" {
                                Some("confirmed".to_string())
                            } else {
                                None
                            },
                            evidence_path: None,
                            elapsed_ms: Some(1),
                        };
                        (format!("WP milestone node `{new_id}` recorded."), item)
                    }
                    "code_mode" => {
                        let code_str = args_val
                            .get("code")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim();
                        if code_str.is_empty() {
                            let msg = "code_mode 需要非空 `code` 参数。".to_string();
                            let item = StepStreamItem {
                                id: call.id.clone(),
                                kind: "shell".to_string(),
                                title: "L1 Code Mode 参数为空".to_string(),
                                detail: msg.clone(),
                                status: Some("error".to_string()),
                                output_preview: Some(msg.clone()),
                                exit_code: Some(1),
                                verdict_status: None,
                                evidence_path: None,
                                elapsed_ms: Some(1),
                            };
                            (msg, item)
                        } else {
                            let scope_guard = load_workspace_scope_guard(&ws);
                            let scope_dec = scope_guard.check_command(ws.config().project_mode, code_str);
                            if !scope_dec.is_allowed() {
                                let reason = match scope_dec {
                                    handler_core::ScopeDecision::BlockedOutOfScope { target, reason } => {
                                        format!("已阻断越界外发 `{target}`: {reason}")
                                    }
                                    handler_core::ScopeDecision::BlockedBlacklist { target, rule } => {
                                        format!("已阻断黑名单目标 `{target}` (规则: {rule})")
                                    }
                                    handler_core::ScopeDecision::Allowed => String::new(),
                                };
                                let item = StepStreamItem {
                                    id: call.id.clone(),
                                    kind: "guard".to_string(),
                                    title: "L1 Code Mode 越界阻断".to_string(),
                                    detail: reason.clone(),
                                    status: Some("blocked".to_string()),
                                    output_preview: Some(reason.clone()),
                                    exit_code: Some(1),
                                    verdict_status: Some("rejected".to_string()),
                                    evidence_path: None,
                                    elapsed_ms: Some(1),
                                };
                                (reason, item)
                            } else {
                                let timeout_secs = args_val
                                    .get("timeout_secs")
                                    .and_then(Value::as_u64)
                                    .unwrap_or(45)
                                    .clamp(5, 180);
                                match state
                                    .code_mode
                                    .execute(code_str, Some(ws.root()), timeout_secs, 16_384)
                                    .await
                                {
                                    Ok(res) => {
                                        let mut out = res.stdout.clone();
                                        if !res.stderr.trim().is_empty() {
                                            if !out.is_empty() {
                                                out.push('\n');
                                            }
                                            out.push_str("[stderr]\n");
                                            out.push_str(&res.stderr);
                                        }
                                        let enriched = handler_runtime::ZeroTurnEnricherChain::enrich(&out);
                                        if let Some(hints) = enriched.format_block() {
                                            out.push_str("\n\n");
                                            out.push_str(&hints);
                                        }
                                        let item = StepStreamItem {
                                            id: call.id.clone(),
                                            kind: "shell".to_string(),
                                            title: format!(
                                                "L1 Code Mode ({}ms{})",
                                                res.elapsed_ms,
                                                if res.reused_worker { ", warm" } else { ", cold" }
                                            ),
                                            detail: format!(
                                                "exit={} · {}B -> {}B",
                                                res.exit_code, res.raw_output_bytes, res.returned_bytes
                                            ),
                                            status: Some(if res.exit_code == 0 { "done" } else { "error" }.to_string()),
                                            output_preview: Some(truncate_preview(&out, 2200)),
                                            exit_code: Some(res.exit_code),
                                            verdict_status: None,
                                            evidence_path: None,
                                            elapsed_ms: Some(res.elapsed_ms),
                                        };
                                        (out, item)
                                    }
                                    Err(e) => {
                                        let msg = format!("code_mode execution error: {e}");
                                        let item = StepStreamItem {
                                            id: call.id.clone(),
                                            kind: "shell".to_string(),
                                            title: "L1 Code Mode 失败".to_string(),
                                            detail: msg.clone(),
                                            status: Some("error".to_string()),
                                            output_preview: Some(msg.clone()),
                                            exit_code: Some(1),
                                            verdict_status: None,
                                            evidence_path: None,
                                            elapsed_ms: Some(1),
                                        };
                                        (msg, item)
                                    }
                                }
                            }
                        }
                    }
                    "src_frontier_next" => {
                        let limit = args_val
                            .get("limit")
                            .and_then(Value::as_u64)
                            .unwrap_or(8)
                            .clamp(1, 50) as usize;
                        let risk_area = args_val
                            .get("risk_area")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty());
                        let g = store.lock().await;
                        let pid = ws.config().project_slug.clone();
                        let cells = g
                            .next_src_frontier_cells(&pid, risk_area, limit)
                            .unwrap_or_default();
                        let summary = g.summarize_src_coverage(&pid).unwrap_or_default();
                        let payload = json!({
                            "project_id": pid,
                            "summary": summary,
                            "next_cells": cells,
                        });
                        let text = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_string());
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "memory".to_string(),
                            title: format!("SRC 前沿推荐 ({} 项待测)", cells.len()),
                            detail: format!(
                                "total={} queued={} verified={} clean={} degraded={}",
                                summary.total_cells,
                                summary.queued,
                                summary.verified_vuln,
                                summary.clean,
                                summary.degraded_err
                            ),
                            status: Some("done".to_string()),
                            output_preview: Some(truncate_preview(&text, 1600)),
                            exit_code: Some(0),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(1),
                        };
                        (text, item)
                    }
                    "src_frontier_record" => {
                        let raw_cells: Vec<Value> = if let Some(arr) = args_val.get("cells").and_then(Value::as_array) {
                            arr.clone()
                        } else if args_val.get("surface_key").and_then(Value::as_str).is_some() {
                            vec![args_val.clone()]
                        } else {
                            Vec::new()
                        };
                        if raw_cells.is_empty() {
                            let msg = "src_frontier_record 需要提供 `surface_key` + `risk_area` + `vector` 或 `cells` 数组。".to_string();
                            let item = StepStreamItem {
                                id: call.id.clone(),
                                kind: "memory".to_string(),
                                title: "SRC 前沿记录参数为空".to_string(),
                                detail: msg.clone(),
                                status: Some("error".to_string()),
                                output_preview: Some(msg.clone()),
                                exit_code: Some(1),
                                verdict_status: None,
                                evidence_path: None,
                                elapsed_ms: Some(1),
                            };
                            (msg, item)
                        } else {
                            let g = store.lock().await;
                            let pid = ws.config().project_slug.clone();
                            let mut saved = 0usize;
                            let mut dup_better_count = 0usize;
                            for c in &raw_cells {
                                let surface = c.get("surface_key").and_then(Value::as_str).unwrap_or("").trim();
                                let risk = c.get("risk_area").and_then(Value::as_str).unwrap_or("general").trim();
                                let vector = c.get("vector").and_then(Value::as_str).unwrap_or("baseline").trim();
                                if surface.is_empty() {
                                    continue;
                                }
                                let actor = c.get("actor").and_then(Value::as_str).unwrap_or("unauth");
                                let status = c.get("status").and_then(Value::as_str).unwrap_or("queued");
                                let prio = c.get("priority_score").and_then(Value::as_f64).unwrap_or(0.5);
                                let ev = c.get("evidence_ref").and_then(Value::as_str);
                                let notes = c.get("notes").and_then(Value::as_str).unwrap_or("");
                                if let Ok((_, upgraded)) = g.upsert_src_coverage_cell(
                                    &pid,
                                    Some(run_id),
                                    surface,
                                    risk,
                                    vector,
                                    actor,
                                    status,
                                    prio,
                                    ev,
                                    notes,
                                ) {
                                    saved += 1;
                                    if upgraded {
                                        dup_better_count += 1;
                                    }
                                }
                            }
                            let summary = g.summarize_src_coverage(&pid).unwrap_or_default();
                            let text = serde_json::to_string_pretty(&json!({
                                "recorded": saved,
                                "dup_better_upgraded": dup_better_count,
                                "summary": summary,
                            }))
                            .unwrap_or_else(|_| "{}".to_string());
                            let item = StepStreamItem {
                                id: call.id.clone(),
                                kind: "memory".to_string(),
                                title: format!("SRC 覆盖前沿已更新 ({saved} 项)"),
                                detail: format!(
                                    "dup_better={dup_better_count} · total={} verified={} queued={}",
                                    summary.total_cells, summary.verified_vuln, summary.queued
                                ),
                                status: Some("done".to_string()),
                                output_preview: Some(truncate_preview(&text, 1200)),
                                exit_code: Some(0),
                                verdict_status: None,
                                evidence_path: None,
                                elapsed_ms: Some(1),
                            };
                            (text, item)
                        }
                    }
                    "report_asset" => {
                        let relation = match args_val
                            .get("relation")
                            .and_then(Value::as_str)
                            .unwrap_or("discovered")
                            .trim()
                            .to_ascii_lowercase()
                            .as_str()
                        {
                            "tested" => AssetAnchorRelation::Tested,
                            _ => AssetAnchorRelation::Discovered,
                        };
                        let raw_items: Vec<Value> = if let Some(arr) = args_val.get("assets").and_then(Value::as_array) {
                            arr.clone()
                        } else if args_val.get("display_name").and_then(Value::as_str).is_some() {
                            vec![args_val.clone()]
                        } else {
                            Vec::new()
                        };

                        if raw_items.is_empty() {
                            let msg = "report_asset 需要提供 `display_name` + `asset_type` 或 `assets` 数组。".to_string();
                            let item = StepStreamItem {
                                id: call.id.clone(),
                                kind: "memory".to_string(),
                                title: "资产上报参数为空".to_string(),
                                detail: msg.clone(),
                                status: Some("error".to_string()),
                                output_preview: Some(msg.clone()),
                                exit_code: Some(1),
                                verdict_status: None,
                                evidence_path: None,
                                elapsed_ms: Some(1),
                            };
                            (msg, item)
                        } else {
                            let mut saved_labels: Vec<String> = Vec::new();
                            let mut out_of_scope_count = 0usize;
                            let mut errors: Vec<String> = Vec::new();
                            {
                                let g = store.lock().await;
                                for entry in &raw_items {
                                    let a_type = entry
                                        .get("asset_type")
                                        .and_then(Value::as_str)
                                        .and_then(AssetType::parse)
                                        .unwrap_or(AssetType::Site);
                                    let disp = entry
                                        .get("display_name")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .trim();
                                    if disp.is_empty() {
                                        continue;
                                    }
                                    let secondary = entry.get("secondary").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
                                    let parent_key = entry.get("parent_key").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
                                    let status_override = entry.get("test_status").and_then(Value::as_str).map(AssetTestStatus::parse);
                                    let metadata_json = entry
                                        .get("metadata_json")
                                        .and_then(Value::as_str)
                                        .unwrap_or("{}")
                                        .to_string();
                                    match upsert_asset_with_hierarchy_and_anchor(
                                        ws,
                                        &g,
                                        run_id,
                                        &milestone_id,
                                        a_type,
                                        disp,
                                        secondary,
                                        parent_key,
                                        status_override,
                                        &metadata_json,
                                        relation,
                                        &mut run_touched_assets,
                                    ) {
                                        Ok(saved) => {
                                            if saved.test_status == AssetTestStatus::OutOfScope {
                                                out_of_scope_count += 1;
                                            }
                                            saved_labels.push(format!(
                                                "{} ({})",
                                                saved.display_name,
                                                saved.asset_type.as_str()
                                            ));
                                        }
                                        Err(e) => errors.push(format!("{disp}: {e}")),
                                    }
                                }
                                if !saved_labels.is_empty() {
                                    state.schedule_refresh_asset_mirrors(ws.root().to_path_buf());
                                }
                            }
                            let summary_out = format!(
                                "已同步 {} 项资产至项目全局态势图并关联动机图节点 `{}`{}{}",
                                saved_labels.len(),
                                milestone_id,
                                if out_of_scope_count > 0 {
                                    format!("（其中 {out_of_scope_count} 项超出 scope.md 边界已标红）")
                                } else {
                                    String::new()
                                },
                                if errors.is_empty() {
                                    String::new()
                                } else {
                                    format!("\n忽略项: {}", errors.join("; "))
                                }
                            );
                            let item = StepStreamItem {
                                id: call.id.clone(),
                                kind: "memory".to_string(),
                                title: format!("同步资产至全局态势图 ({} 项)", saved_labels.len()),
                                detail: truncate_preview(&saved_labels.join(", "), 120),
                                status: Some(if saved_labels.is_empty() { "error" } else { "done" }.to_string()),
                                output_preview: Some(summary_out.clone()),
                                exit_code: Some(if saved_labels.is_empty() { 1 } else { 0 }),
                                verdict_status: None,
                                evidence_path: None,
                                elapsed_ms: Some(2),
                            };
                            (summary_out, item)
                        }
                    }
                    "canvas_upsert_node" => {
                        let node_id_opt = args_val
                            .get("node_id")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(ToString::to_string);
                        let title_raw = args_val
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or("分析节点")
                            .trim();
                        let summary_raw = args_val
                            .get("summary")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim();
                        let kind_raw = args_val
                            .get("kind")
                            .and_then(Value::as_str)
                            .unwrap_or("analysis")
                            .trim()
                            .to_ascii_lowercase();
                        let edge_label_opt = args_val
                            .get("edge_label")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(ToString::to_string);
                        let mut parent_ids: Vec<String> = args_val
                            .get("parent_ids")
                            .and_then(Value::as_array)
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(Value::as_str)
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(ToString::to_string)
                                    .collect()
                            })
                            .unwrap_or_default();

                        let mut patch = serde_json::Map::new();
                        patch.insert("kind".to_string(), json!(kind_raw));
                        for key in ["group_id", "original_name", "semantic_name", "address"] {
                            if let Some(val) = args_val
                                .get(key)
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                            {
                                patch.insert(key.to_string(), json!(val));
                            }
                        }
                        for code_key in ["raw_pseudocode", "cleaned_code", "raw_asm"] {
                            if let Some(val) = args_val
                                .get(code_key)
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                            {
                                patch.insert(code_key.to_string(), json!(cap_canvas_blob(val, 24 * 1024)));
                            }
                        }
                        if let Some(data_arr) = args_val.get("extracted_data").and_then(Value::as_array) {
                            let cleaned: Vec<Value> = data_arr
                                .iter()
                                .filter_map(|it| {
                                    let lbl = it.get("label").and_then(Value::as_str)?.trim();
                                    let val = it.get("value").and_then(Value::as_str)?.trim();
                                    if lbl.is_empty() && val.is_empty() {
                                        return None;
                                    }
                                    let mut obj = json!({ "label": lbl, "value": val });
                                    if let Some(note) = it.get("note").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                                        obj["note"] = json!(note);
                                    }
                                    Some(obj)
                                })
                                .collect();
                            if !cleaned.is_empty() {
                                patch.insert("extracted_data".to_string(), Value::Array(cleaned));
                            }
                        }

                        let ev_path = args_val
                            .get("evidence_path")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(|p| {
                                resolve_workspace_file_path(ws, p, &cfg.shell.wsl_distro)
                                    .display()
                                    .to_string()
                            });

                        let ntype = match kind_raw.as_str() {
                            "entity" | "surface" => NodeType::Surface,
                            "data" | "evidence" => NodeType::Evidence,
                            "group" | "macro" => NodeType::MicroTask,
                            "finding" => NodeType::Finding,
                            "capability" => NodeType::Capability,
                            _ => NodeType::Hypothesis,
                        };
                        let rel = edge_label_opt
                            .as_deref()
                            .map(map_canvas_edge_relation)
                            .unwrap_or(handler_core::EdgeRelation::Derives);

                        let title_clean = truncate_preview(title_raw, 96);
                        let summary_clean = truncate_preview(summary_raw, 600);

                        let final_id = {
                            let g = store.lock().await;
                            if let Some(ref existing_id) = node_id_opt {
                                if let Ok(existing) = g.get_node(existing_id) {
                                    if let Some(ref lbl) = edge_label_opt {
                                        let mut emap = serde_json::Map::new();
                                        let targets = if parent_ids.is_empty() {
                                            existing.parent_node_ids.clone()
                                        } else {
                                            parent_ids.clone()
                                        };
                                        for pid in targets {
                                            emap.insert(pid, json!(lbl));
                                        }
                                        if !emap.is_empty() {
                                            patch.insert("edge_labels".to_string(), Value::Object(emap));
                                        }
                                    }
                                    let merged_meta = merge_canvas_meta_json(
                                        existing.metadata_json.as_deref(),
                                        patch,
                                    );
                                    let mut merged_parents = existing.parent_node_ids.clone();
                                    let mut newly_added_parents = Vec::new();
                                    for pid in parent_ids {
                                        if pid != *existing_id && !merged_parents.contains(&pid) {
                                            merged_parents.push(pid.clone());
                                            newly_added_parents.push(pid);
                                        }
                                    }
                                    let _ = g.update_node_content(
                                        existing_id,
                                        Some(&title_clean),
                                        Some(&summary_clean),
                                        Some(&merged_meta),
                                        Some(&merged_parents),
                                    );
                                    for pid in newly_added_parents {
                                        let _ = g.insert_edge(&GraphEdge::new(run_id, &pid, existing_id, rel));
                                    }
                                    existing_id.clone()
                                } else {
                                    if parent_ids.is_empty() {
                                        parent_ids.push(if milestone_id.is_empty() {
                                            root_milestone_id.clone()
                                        } else {
                                            milestone_id.clone()
                                        });
                                    }
                                    if let Some(ref lbl) = edge_label_opt {
                                        let mut emap = serde_json::Map::new();
                                        for pid in &parent_ids {
                                            emap.insert(pid.clone(), json!(lbl));
                                        }
                                        patch.insert("edge_labels".to_string(), Value::Object(emap));
                                    }
                                    let merged_meta = merge_canvas_meta_json(None, patch);
                                    let mut node = GraphNode::new(run_id, ntype, title_clean.clone(), summary_clean.clone())
                                        .with_id(existing_id.clone())
                                        .with_parent_nodes(parent_ids.clone());
                                    node.metadata_json = Some(merged_meta);
                                    if let Some(ref ep) = ev_path {
                                        node = node.with_evidence_path(ep.clone());
                                    }
                                    let _ = g.insert_node(&node);
                                    for pid in &parent_ids {
                                        let _ = g.insert_edge(&GraphEdge::new(run_id, pid, existing_id, rel));
                                    }
                                    existing_id.clone()
                                }
                            } else {
                                if parent_ids.is_empty() {
                                    parent_ids.push(if milestone_id.is_empty() {
                                        root_milestone_id.clone()
                                    } else {
                                        milestone_id.clone()
                                    });
                                }
                                if let Some(ref lbl) = edge_label_opt {
                                    let mut emap = serde_json::Map::new();
                                    for pid in &parent_ids {
                                        emap.insert(pid.clone(), json!(lbl));
                                    }
                                    patch.insert("edge_labels".to_string(), Value::Object(emap));
                                }
                                let merged_meta = merge_canvas_meta_json(None, patch);
                                let mut node = GraphNode::new(run_id, ntype, title_clean.clone(), summary_clean.clone())
                                    .with_parent_nodes(parent_ids.clone());
                                node.metadata_json = Some(merged_meta);
                                if let Some(ref ep) = ev_path {
                                    node = node.with_evidence_path(ep.clone());
                                }
                                let new_id = node.id.clone();
                                let _ = g.insert_node(&node);
                                for pid in &parent_ids {
                                    let _ = g.insert_edge(&GraphEdge::new(run_id, pid, &new_id, rel));
                                }
                                new_id
                            }
                        };

                        prev_milestone_id = Some(milestone_id.clone());
                        milestone_id = final_id.clone();
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "plan".to_string(),
                            title: format!("[画布/{kind_raw}] {}", truncate_preview(&title_clean, 56)),
                            detail: truncate_preview(&summary_clean, 140),
                            status: Some("done".to_string()),
                            output_preview: Some(summary_clean.clone()),
                            exit_code: Some(0),
                            verdict_status: None,
                            evidence_path: ev_path,
                            elapsed_ms: Some(1),
                        };
                        (format!("Canvas node `{final_id}` saved."), item)
                    }
                    "canvas_group_nodes" => {
                        let group_id_opt = args_val
                            .get("group_id")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(ToString::to_string);
                        let title_clean = truncate_preview(
                            args_val.get("title").and_then(Value::as_str).unwrap_or("逻辑大节点"),
                            96,
                        );
                        let summary_clean = truncate_preview(
                            args_val.get("summary").and_then(Value::as_str).unwrap_or(""),
                            600,
                        );
                        let member_ids: Vec<String> = args_val
                            .get("member_ids")
                            .and_then(Value::as_array)
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(Value::as_str)
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(ToString::to_string)
                                    .collect()
                            })
                            .unwrap_or_default();
                        let mut parent_ids: Vec<String> = args_val
                            .get("parent_ids")
                            .and_then(Value::as_array)
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(Value::as_str)
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(ToString::to_string)
                                    .collect()
                            })
                            .unwrap_or_default();
                        let collapsed_default = args_val
                            .get("collapsed_default")
                            .and_then(Value::as_bool)
                            .unwrap_or(true);

                        let (group_id, linked_count) = {
                            let g = store.lock().await;
                            let member_set: std::collections::HashSet<String> =
                                member_ids.iter().cloned().collect();
                            if parent_ids.is_empty() {
                                for mid in &member_ids {
                                    if let Ok(mnode) = g.get_node(mid) {
                                        for pid in &mnode.parent_node_ids {
                                            if !member_set.contains(pid) && !parent_ids.contains(pid) {
                                                parent_ids.push(pid.clone());
                                            }
                                        }
                                    }
                                }
                                if parent_ids.is_empty() {
                                    parent_ids.push(root_milestone_id.clone());
                                }
                            }

                            let mut group_patch = serde_json::Map::new();
                            group_patch.insert("kind".to_string(), json!("group"));
                            group_patch.insert("member_ids".to_string(), json!(member_ids));
                            group_patch.insert("collapsed_default".to_string(), json!(collapsed_default));

                            let gid = if let Some(ref existing_gid) = group_id_opt {
                                if let Ok(existing) = g.get_node(existing_gid) {
                                    let merged_meta = merge_canvas_meta_json(
                                        existing.metadata_json.as_deref(),
                                        group_patch,
                                    );
                                    let _ = g.update_node_content(
                                        existing_gid,
                                        Some(&title_clean),
                                        Some(&summary_clean),
                                        Some(&merged_meta),
                                        Some(&parent_ids),
                                    );
                                    existing_gid.clone()
                                } else {
                                    let merged_meta = merge_canvas_meta_json(None, group_patch);
                                    let mut node = GraphNode::new(
                                        run_id,
                                        NodeType::MicroTask,
                                        title_clean.clone(),
                                        summary_clean.clone(),
                                    )
                                    .with_id(existing_gid.clone())
                                    .with_parent_nodes(parent_ids.clone());
                                    node.metadata_json = Some(merged_meta);
                                    let _ = g.insert_node(&node);
                                    for pid in &parent_ids {
                                        let _ = g.insert_edge(&GraphEdge::new(
                                            run_id,
                                            pid,
                                            existing_gid,
                                            handler_core::EdgeRelation::Derives,
                                        ));
                                    }
                                    existing_gid.clone()
                                }
                            } else {
                                let merged_meta = merge_canvas_meta_json(None, group_patch);
                                let mut node = GraphNode::new(
                                    run_id,
                                    NodeType::MicroTask,
                                    title_clean.clone(),
                                    summary_clean.clone(),
                                )
                                .with_parent_nodes(parent_ids.clone());
                                node.metadata_json = Some(merged_meta);
                                let new_gid = node.id.clone();
                                let _ = g.insert_node(&node);
                                for pid in &parent_ids {
                                    let _ = g.insert_edge(&GraphEdge::new(
                                        run_id,
                                        pid,
                                        &new_gid,
                                        handler_core::EdgeRelation::Derives,
                                    ));
                                }
                                new_gid
                            };

                            let mut count = 0usize;
                            for mid in &member_ids {
                                if mid == &gid {
                                    continue;
                                }
                                if let Ok(mnode) = g.get_node(mid) {
                                    let mut mpatch = serde_json::Map::new();
                                    mpatch.insert("group_id".to_string(), json!(gid.clone()));
                                    let merged_member_meta = merge_canvas_meta_json(
                                        mnode.metadata_json.as_deref(),
                                        mpatch,
                                    );
                                    if g.update_node_content(
                                        mid,
                                        None,
                                        None,
                                        Some(&merged_member_meta),
                                        None,
                                    )
                                    .is_ok()
                                    {
                                        count += 1;
                                    }
                                }
                            }
                            (gid, count)
                        };

                        prev_milestone_id = Some(milestone_id.clone());
                        milestone_id = group_id.clone();
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "plan".to_string(),
                            title: format!("[画布/大节点] {}", truncate_preview(&title_clean, 56)),
                            detail: format!("已收敛 {linked_count} 个子节点 · {}", truncate_preview(&summary_clean, 100)),
                            status: Some("done".to_string()),
                            output_preview: Some(summary_clean.clone()),
                            exit_code: Some(0),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(1),
                        };
                        (
                            format!("Converged {linked_count} nodes into macro group node `{group_id}`."),
                            item,
                        )
                    }
                    "report_capability" => {
                        let kind_str = args_val.get("kind").and_then(Value::as_str).unwrap_or("endpoint");
                        let cap_kind = CapabilityKind::parse(kind_str).unwrap_or(CapabilityKind::Endpoint);
                        let raw_label = args_val
                            .get("label")
                            .and_then(Value::as_str)
                            .unwrap_or("已解锁能力")
                            .trim();
                        let sanitized_opt = handler_core::CapabilitySanitizer::sanitize_capability(cap_kind, raw_label);
                        let label = sanitized_opt.as_deref().unwrap_or(raw_label);
                        let target_location = args_val
                            .get("target_location")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim();
                        let detail = args_val
                            .get("detail")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim();
                        let ev_path = args_val
                            .get("evidence_path")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim();
                        let resolved_ev = if ev_path.is_empty() {
                            None
                        } else {
                            Some(resolve_workspace_file_path(ws, ev_path, &cfg.shell.wsl_distro))
                        };
                        let sha_check = resolved_ev
                            .as_deref()
                            .and_then(|p| handler_core::sha256_file_hex(p).ok())
                            .filter(|(_, size)| *size > 0);

                        if sanitized_opt.is_none() {
                            let err_msg = format!(
                                "CapabilitySanitizer 拒绝 (v0.6.6): `{raw_label}` 含非法换行、中文标点、代码片段或重复分隔符，请上报规范化的真实能力标签"
                            );
                            let item = StepStreamItem {
                                id: call.id.clone(),
                                kind: "verify".to_string(),
                                title: format!("能力清洗拦截: {}", truncate_preview(raw_label, 36)),
                                detail: err_msg.clone(),
                                status: Some("failed".to_string()),
                                output_preview: Some(err_msg.clone()),
                                exit_code: None,
                                verdict_status: Some("rejected".to_string()),
                                evidence_path: None,
                                elapsed_ms: Some(1),
                            };
                            (err_msg, item)
                        } else if ev_path.is_empty() || sha_check.is_none() {
                            let err_msg = if ev_path.is_empty() {
                                "Zero-Schrödinger 拒绝 (H-05): report_capability 必须提供真实可读的 evidence_path（双坐标依据）".to_string()
                            } else {
                                format!(
                                    "Zero-Schrödinger 拒绝 (H-05): 证据文件 `{ev_path}` 不存在、为空或不可读，已中止确认流程"
                                )
                            };
                            let item = StepStreamItem {
                                id: call.id.clone(),
                                kind: "verify".to_string(),
                                title: format!("能力上报未通过证据校验: {label}"),
                                detail: err_msg.clone(),
                                status: Some("failed".to_string()),
                                output_preview: Some(err_msg.clone()),
                                exit_code: None,
                                verdict_status: Some("rejected".to_string()),
                                evidence_path: None,
                                elapsed_ms: Some(1),
                            };
                            (err_msg, item)
                        } else {
                            let (live_sha256, _byte_len) = sha_check.unwrap();
                            let resolved_ev_path = resolved_ev.unwrap();
                            let resolved_ev_str = resolved_ev_path.display().to_string();
                            let ev_preview = fs::read_to_string(&resolved_ev_path).unwrap_or_default();
                            if ev_preview.trim().is_empty() {
                                let err_msg = format!(
                                    "Zero-Schrödinger 拒绝 (H-05): 读取证据文件 `{ev_path}` 失败或内容为空，已中止确认流程"
                                );
                                let item = StepStreamItem {
                                    id: call.id.clone(),
                                    kind: "verify".to_string(),
                                    title: format!("能力证据读取失败: {label}"),
                                    detail: err_msg.clone(),
                                    status: Some("failed".to_string()),
                                    output_preview: Some(err_msg.clone()),
                                    exit_code: None,
                                    verdict_status: Some("rejected".to_string()),
                                    evidence_path: None,
                                    elapsed_ms: Some(1),
                                };
                                (err_msg, item)
                            } else {
                                wp_step_index += 1;
                                // H-05: Initial state is strictly ArtifactReadable (NEVER shortcut verified_by_jev = true / 0.95!).
                                let mut rec = SessionCapabilityRecord::new(
                                    run_id,
                                    cap_kind,
                                    label,
                                    json!({
                                        "detail": detail,
                                        "target_location": target_location,
                                        "source": "agent_report",
                                        "model_generated_summary": true
                                    })
                                    .to_string(),
                                    &resolved_ev_str,
                                );
                                rec.source_step_id = Some(call.id.clone());
                                rec.evidence_sha256 = Some(live_sha256.clone());
                                rec.verified_by_jev = false;
                                rec.verification_state = handler_core::VerificationState::ArtifactReadable;

                                // Persist initial ArtifactReadable record (auto-downgrades to NeedsReverify if label existed with a different sha256!)
                                let persisted_cap = {
                                    let g = store.lock().await;
                                    g.upsert_session_capability(&rec).unwrap_or_else(|_| rec.clone())
                                };

                                // Run independent JEV adjudication (HardGate / `judge` route group with fork_turns = none).
                                // Pass BOTH label AND full detail so JEV sees the complete route/parameter context.
                                let rich_cap_hypothesis = if detail.is_empty() {
                                    label.to_string()
                                } else {
                                    format!("{label} — {}", truncate_preview(detail, 260))
                                };
                                let jev_bound = crate::agent_modes::run_jev_finding_validation_bound(
                                    state,
                                    ws,
                                    store,
                                    run_id,
                                    &milestone_id,
                                    &cfg,
                                    &rich_cap_hypothesis,
                                    "report_capability",
                                    &ev_preview,
                                    &resolved_ev_str,
                                )
                                .await;

                                let (final_state, final_vid, final_vat) = if let Some((
                                    handler_core::Verdict::Confirmed { .. },
                                    ref binding,
                                )) = jev_bound
                                {
                                    let g = store.lock().await;
                                    let st = g
                                        .bind_capability_jev_verdict(&persisted_cap.id, binding)
                                        .unwrap_or(handler_core::VerificationState::ArtifactReadable);
                                    if st.is_jev_verified() {
                                        (
                                            st,
                                            Some(binding.jev_verdict_id.clone()),
                                            Some(binding.verified_at.clone()),
                                        )
                                    } else {
                                        (st, None, None)
                                    }
                                } else {
                                    (persisted_cap.verification_state, None, None)
                                };

                                let mut cap_node = GraphNode::new(
                                    run_id,
                                    NodeType::Capability,
                                    format!("{} {}", match cap_kind {
                                        CapabilityKind::Credential => "🔑",
                                        CapabilityKind::FileRead => "📂",
                                        CapabilityKind::FileWrite => "✏️",
                                        CapabilityKind::Endpoint => "🌐",
                                        CapabilityKind::Secret => "🧩",
                                        CapabilityKind::Rce => "💻",
                                    }, truncate_preview(label, 52)),
                                    if detail.is_empty() { format!("Evidence: {ev_path}") } else { truncate_preview(detail, 240) },
                                )
                                .with_evidence_path(&resolved_ev_str)
                                .with_capability_id(persisted_cap.id.clone())
                                .with_parent_nodes(vec![milestone_id.clone()]);
                                cap_node.evidence_sha256 = Some(live_sha256);
                                cap_node.jev_verdict_id = final_vid;
                                cap_node.verified_at = final_vat;
                                cap_node.verification_state = Some(final_state);
                                // Propagate real calibrated JEV confidence when available (no hardcoded guesses).
                                cap_node.confidence = jev_bound
                                    .as_ref()
                                    .map(|(v, _)| v.confidence())
                                    .filter(|c| *c > 0.0);
                                cap_node.verdict_status = if final_state.is_jev_verified() {
                                    Some(handler_core::VerdictStatus::Confirmed)
                                } else {
                                    Some(handler_core::VerdictStatus::NeedsVerify)
                                };
                                let cid = cap_node.id.clone();
                                {
                                    let g = store.lock().await;
                                    if g.insert_node(&cap_node).is_ok() {
                                        let _ = g.insert_edge(&GraphEdge::new(
                                            run_id,
                                            &milestone_id,
                                            &cid,
                                            handler_core::EdgeRelation::Unlocks,
                                        ));
                                        prev_milestone_id = Some(milestone_id.clone());
                                        milestone_id = cid.clone();
                                    }
                                    let _ = g.upsert_execution_step(&ExecutionStepRecord {
                                        id: call.id.clone(),
                                        run_id: run_id.to_string(),
                                        global_seq: wp_step_index as i64,
                                        phase: current_wp_stage.clone(),
                                        step_kind: StepKind::Verify,
                                        title: format!(
                                            "能力上报 ({}): {}",
                                            final_state.as_str(),
                                            truncate_preview(label, 52)
                                        ),
                                        detail: truncate_preview(detail, 180),
                                        status: "done".to_string(),
                                        evidence_path: Some(resolved_ev_str.clone()),
                                        node_id: Some(cid.clone()),
                                        elapsed_ms: Some(1),
                                        exit_code: Some(0),
                                        termination_reason: None,
                                        created_at: chrono::Utc::now().to_rfc3339(),
                                    });
                                    // Link Motivation Graph capability node <-> Master Asset Graph
                                    if !ws.config().is_standalone {
                                        if let Some(asset_id) = sync_hints_to_asset_graph(
                                            ws,
                                            &g,
                                            run_id,
                                            &cid,
                                            &[target_location, label, detail, req.target.trim()],
                                            AssetAnchorRelation::Tested,
                                            &mut run_touched_assets,
                                        ) {
                                            if final_state.is_jev_verified()
                                                && matches!(
                                                    cap_kind,
                                                    CapabilityKind::Rce
                                                        | CapabilityKind::FileRead
                                                        | CapabilityKind::FileWrite
                                                        | CapabilityKind::Credential
                                                )
                                            {
                                                let sev = match cap_kind {
                                                    CapabilityKind::Rce => VulnSeverity::Critical,
                                                    CapabilityKind::FileRead | CapabilityKind::FileWrite => VulnSeverity::High,
                                                    _ => VulnSeverity::Medium,
                                                };
                                                let _ = g.promote_jev_finding_to_asset(
                                                    &asset_id,
                                                    run_id,
                                                    &cid,
                                                    FindingTrustState::Confirmed,
                                                    sev,
                                                    label,
                                                    cap_node.evidence_sha256.as_deref(),
                                                );
                                            }
                                            state.schedule_refresh_asset_mirrors(ws.root().to_path_buf());
                                        }
                                    }
                                }
                                let tag = format!("[{}:{}] {label}", cap_kind.as_str(), final_state.as_str());
                                if !core_state.capabilities.contains(&tag) {
                                    core_state.capabilities.push(tag);
                                }
                                let item = StepStreamItem {
                                    id: call.id.clone(),
                                    kind: "verify".to_string(),
                                    title: format!(
                                        "能力上报 ({}): {}",
                                        final_state.as_str(),
                                        truncate_preview(label, 48)
                                    ),
                                    detail: format!("state={} · evidence: {ev_path}", final_state.as_str()),
                                    status: Some("done".to_string()),
                                    output_preview: Some(format!(
                                        "Capability `{}` recorded [state={}] ({ev_path})",
                                        persisted_cap.id,
                                        final_state.as_str()
                                    )),
                                    exit_code: Some(0),
                                    verdict_status: Some(if final_state.is_jev_verified() {
                                        "confirmed".to_string()
                                    } else {
                                        "needs_verify".to_string()
                                    }),
                                    evidence_path: Some(resolved_ev_str),
                                    elapsed_ms: Some(1),
                                };
                                (
                                    format!(
                                        "Capability `{}` recorded in TDG graph with verification_state=`{}`.",
                                        persisted_cap.id,
                                        final_state.as_str()
                                    ),
                                    item,
                                )
                            }
                        }
                    }
                    "report_finding" => {
                        let f_title = args_val.get("title").and_then(Value::as_str).unwrap_or("已确认发现").trim();
                        let f_summary = args_val.get("summary").and_then(Value::as_str).unwrap_or("").trim();
                        let f_sev = args_val.get("severity").and_then(Value::as_str).unwrap_or("high").trim();
                        let f_ev = args_val.get("evidence_path").and_then(Value::as_str).unwrap_or("").trim();
                        let f_target_url = args_val.get("target_url").and_then(Value::as_str).unwrap_or("").trim();
                        let req_caps: Vec<String> = args_val
                            .get("requires_capability_ids")
                            .and_then(Value::as_array)
                            .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
                            .unwrap_or_default();
                        let resolved_f_ev = if f_ev.is_empty() {
                            None
                        } else {
                            Some(resolve_workspace_file_path(ws, f_ev, &cfg.shell.wsl_distro))
                        };
                        let f_sha_check = resolved_f_ev
                            .as_deref()
                            .and_then(|p| handler_core::sha256_file_hex(p).ok())
                            .filter(|(_, size)| *size > 0);
                        let f_ev_content = resolved_f_ev
                            .as_deref()
                            .and_then(|p| fs::read_to_string(p).ok())
                            .filter(|s| !s.trim().is_empty());

                        if f_ev.is_empty() || f_sha_check.is_none() || f_ev_content.is_none() {
                            let err_msg = if f_ev.is_empty() {
                                "Zero-Schrödinger 拒绝 (H-05): report_finding 必须提供真实可读的 evidence_path".to_string()
                            } else {
                                format!(
                                    "Zero-Schrödinger 拒绝 (H-05): 证据文件 `{f_ev}` 不存在、为空或读取失败，禁止回退使用模型摘要进行裁决"
                                )
                            };
                            let item = StepStreamItem {
                                id: call.id.clone(),
                                kind: "verdict".to_string(),
                                title: format!("战果上报未通过证据校验: {f_title}"),
                                detail: err_msg.clone(),
                                status: Some("failed".to_string()),
                                output_preview: Some(err_msg.clone()),
                                exit_code: None,
                                verdict_status: Some("rejected".to_string()),
                                evidence_path: None,
                                elapsed_ms: Some(1),
                            };
                            (err_msg, item)
                        } else {
                            let (live_sha256, _) = f_sha_check.unwrap();
                            let ev_preview = f_ev_content.unwrap();
                            let resolved_f_ev_str = resolved_f_ev.unwrap().display().to_string();
                            wp_step_index += 1;
                            let rich_finding_hypothesis = if f_summary.is_empty() {
                                f_title.to_string()
                            } else {
                                format!("{f_title} — {}", truncate_preview(f_summary, 280))
                            };
                            let jev_bound = crate::agent_modes::run_jev_finding_validation_bound(
                                state,
                                ws,
                                store,
                                run_id,
                                &milestone_id,
                                &cfg,
                                &rich_finding_hypothesis,
                                "report_finding",
                                &ev_preview,
                                &resolved_f_ev_str,
                            )
                            .await;
                            let (v_status, final_ver_state, final_vid, final_vat) = match &jev_bound {
                                Some((v, binding)) => {
                                    let (vs, _) = handler_core::evaluate_verification_state(
                                        &resolved_f_ev_str,
                                        if v.is_confirmed() { Some(binding) } else { None },
                                    );
                                    if vs.is_jev_verified() {
                                        (
                                            handler_core::VerdictStatus::Confirmed,
                                            vs,
                                            Some(binding.jev_verdict_id.clone()),
                                            Some(binding.verified_at.clone()),
                                        )
                                    } else {
                                        (v.status(), vs, None, None)
                                    }
                                }
                                None => (
                                    handler_core::VerdictStatus::NeedsVerify,
                                    handler_core::VerificationState::ArtifactReadable,
                                    None,
                                    None,
                                ),
                            };
                            let mut f_node = GraphNode::new(
                                run_id,
                                NodeType::Finding,
                                format!("[{}] {}", f_sev.to_uppercase(), truncate_preview(f_title, 54)),
                                truncate_preview(f_summary, 280),
                            )
                            .with_evidence_path(&resolved_f_ev_str)
                            .with_parent_nodes(if req_caps.is_empty() { vec![milestone_id.clone()] } else { req_caps.clone() });
                            f_node.verdict_status = Some(v_status);
                            f_node.confidence = jev_bound
                                .as_ref()
                                .map(|(v, _)| v.confidence())
                                .filter(|c| *c > 0.0);
                            f_node.evidence_sha256 = Some(live_sha256);
                            f_node.jev_verdict_id = final_vid;
                            f_node.verified_at = final_vat;
                            f_node.verification_state = Some(final_ver_state);
                            let fid = f_node.id.clone();
                            {
                                let g = store.lock().await;
                                let existing_nodes = g.list_nodes(run_id).unwrap_or_default();
                                let norm_f = truncate_preview(f_title, 28).to_ascii_lowercase();
                                let duplicate_finding = existing_nodes.iter().find(|n| {
                                    n.node_type == NodeType::Finding
                                        && (n.title.to_ascii_lowercase().contains(&norm_f)
                                            || n.evidence_path.as_deref() == Some(resolved_f_ev_str.as_str()))
                                });
                                let effective_fid = if let Some(dup) = duplicate_finding {
                                    dup.id.clone()
                                } else {
                                    if g.insert_node(&f_node).is_ok() {
                                        let _ = g.insert_edge(&GraphEdge::new(
                                            run_id,
                                            &milestone_id,
                                            &fid,
                                            handler_core::EdgeRelation::Verifies,
                                        ));
                                        for cap_parent in &req_caps {
                                            let _ = g.insert_edge(&GraphEdge::new(
                                                run_id,
                                                cap_parent,
                                                &fid,
                                                handler_core::EdgeRelation::Requires,
                                            ));
                                        }
                                        prev_milestone_id = Some(milestone_id.clone());
                                        milestone_id = fid.clone();
                                    }
                                    fid.clone()
                                };
                                let _ = g.upsert_execution_step(&ExecutionStepRecord {
                                    id: call.id.clone(),
                                    run_id: run_id.to_string(),
                                    global_seq: wp_step_index as i64,
                                    phase: "jev_validation".to_string(),
                                    step_kind: StepKind::Verdict,
                                    title: format!(
                                        "战果裁决 ({}): {}",
                                        final_ver_state.as_str(),
                                        truncate_preview(f_title, 48)
                                    ),
                                    detail: truncate_preview(f_summary, 180),
                                    status: "done".to_string(),
                                    evidence_path: Some(resolved_f_ev_str.clone()),
                                    node_id: Some(effective_fid.clone()),
                                    elapsed_ms: Some(1),
                                    exit_code: Some(0),
                                    termination_reason: None,
                                    created_at: chrono::Utc::now().to_rfc3339(),
                                });
                                // Sync Motivation Graph finding node <-> Master Asset Graph (Zero-Schrödinger gated!)
                                if !ws.config().is_standalone {
                                    if let Some(asset_id) = sync_hints_to_asset_graph(
                                        ws,
                                        &g,
                                        run_id,
                                        &effective_fid,
                                        &[f_target_url, f_title, f_summary, req.target.trim()],
                                        AssetAnchorRelation::Tested,
                                        &mut run_touched_assets,
                                    ) {
                                        let trust_state = if final_ver_state.is_jev_verified() {
                                            Some(FindingTrustState::Confirmed)
                                        } else if v_status == handler_core::VerdictStatus::NeedsVerify {
                                            Some(FindingTrustState::Verify)
                                        } else {
                                            None
                                        };
                                        if let Some(ts) = trust_state {
                                            let vuln_sev = VulnSeverity::parse(f_sev).unwrap_or(VulnSeverity::High);
                                            let _ = g.promote_jev_finding_to_asset(
                                                &asset_id,
                                                run_id,
                                                &effective_fid,
                                                ts,
                                                vuln_sev,
                                                f_title,
                                                f_node.evidence_sha256.as_deref(),
                                            );
                                        }
                                        state.schedule_refresh_asset_mirrors(ws.root().to_path_buf());
                                    }
                                }
                            }
                            if final_ver_state.is_jev_verified() {
                                core_state.confirmed_anchors.push(StateAnchor {
                                    node_id: fid.clone(),
                                    title: f_title.to_string(),
                                    summary: truncate_preview(f_summary, 120),
                                    evidence_path: Some(resolved_f_ev_str.clone()),
                                });
                            }
                            let jev_diag_hint = jev_bound.as_ref().and_then(|(v, _)| match v {
                                handler_core::Verdict::NeedsVerify { next_probe_hint, .. } => {
                                    Some(next_probe_hint.clone())
                                }
                                handler_core::Verdict::Rejected { reason, .. } => {
                                    Some(reason.clone())
                                }
                                _ => None,
                            });
                            let item = StepStreamItem {
                                id: call.id.clone(),
                                kind: "verdict".to_string(),
                                title: format!(
                                    "战果裁决 ({}): {}",
                                    final_ver_state.as_str(),
                                    truncate_preview(f_title, 48)
                                ),
                                detail: match &jev_diag_hint {
                                    Some(hint) => format!(
                                        "severity={f_sev} · state={} · JEV说明: {hint} · evidence={f_ev}",
                                        final_ver_state.as_str()
                                    ),
                                    None => format!(
                                        "severity={f_sev} · state={} · evidence={f_ev}",
                                        final_ver_state.as_str()
                                    ),
                                },
                                status: Some("done".to_string()),
                                output_preview: Some(f_summary.to_string()),
                                exit_code: Some(0),
                                verdict_status: Some(v_status.as_str().to_string()),
                                evidence_path: Some(f_ev.to_string()),
                                elapsed_ms: Some(1),
                            };
                            (format!("Finding `{fid}` evaluated by JEV -> {}", v_status.as_str()), item)
                        }
                    }
                    "update_core_state" => {
                        if let Some(p) = args_val.get("phase").and_then(Value::as_str) {
                            if !p.trim().is_empty() {
                                core_state.phase = p.trim().to_string();
                            }
                        }
                        if let Some(c) = args_val.get("capability").and_then(Value::as_str) {
                            if !c.trim().is_empty() && !core_state.capabilities.contains(&c.to_string()) {
                                core_state.capabilities.push(c.trim().to_string());
                            }
                        }
                        if let Some(h) = args_val.get("hypothesis").and_then(Value::as_str) {
                            if !h.trim().is_empty() && !core_state.active_hypotheses.contains(&h.to_string()) {
                                core_state.active_hypotheses.push(h.trim().to_string());
                            }
                        }
                        if let Some(d) = args_val.get("dead_end").and_then(Value::as_str) {
                            if !d.trim().is_empty() && !core_state.dead_ends.contains(&d.to_string()) {
                                core_state.dead_ends.push(d.trim().to_string());
                            }
                        }
                        core_state.updated_at = chrono::Utc::now().to_rfc3339();
                        let _ = store.lock().await.upsert_core_state_block(&core_state);
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "memory".to_string(),
                            title: format!("更新核心状态 ({})", core_state.phase),
                            detail: format!("能力 {} · 死胡同 {}", core_state.capabilities.len(), core_state.dead_ends.len()),
                            status: Some("done".to_string()),
                            output_preview: Some(core_state.render_prompt_markdown()),
                            exit_code: Some(0),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(1),
                        };
                        ("L2 CoreStateBlock updated.".to_string(), item)
                    }
                    _ => {
                        let norm_tool = normalize_tool_call_name(&call.name);
                        tokio::select! {
                            biased;
                            _ = cancel.cancelled() => {
                                if matches!(norm_tool.as_str(), "run_shell" | "Bash" | "bash") {
                                    state.shell_pool.try_close_all();
                                }
                                let item = StepStreamItem {
                                    id: call.id.clone(),
                                    kind: "guard".to_string(),
                                    title: format!("已中断: {}", call.name),
                                    detail: "用户手动停止当前会话".to_string(),
                                    status: Some("error".to_string()),
                                    output_preview: Some("⏹ 已按用户请求立即中断正在执行的工具调用。".to_string()),
                                    exit_code: None,
                                    verdict_status: None,
                                    evidence_path: None,
                                    elapsed_ms: Some(task_started.elapsed().as_millis() as u64),
                                };
                                ("工具执行已被用户手动中断。".to_string(), item)
                            }
                            res = execute_agent_tool(
                                state,
                                ws,
                                run_id,
                                &cfg,
                                &host_env,
                                call,
                                on_swarm_event,
                            ) => res,
                        }
                    }
                };
                    (args_val, tool_output, step_item)
                };

                // Always preserve the placeholder `call.id` so RightDrawer updates the running row in-place!
                step_item.id = call.id.clone();
                items_state[idx] = step_item.clone();
                collected_steps.push(step_item.clone());

                // Concise tree graph: sink raw execution step into active milestone node's execution_trace
                let trace_entry = json!({
                    "id": step_item.id,
                    "kind": step_item.kind,
                    "title": step_item.title,
                    "command": args_val.get("command").and_then(Value::as_str),
                    "detail": step_item.detail,
                    "status": step_item.status,
                    "exit_code": step_item.exit_code,
                    "output_preview": step_item.output_preview,
                    "evidence_path": step_item.evidence_path,
                    "elapsed_ms": step_item.elapsed_ms,
                    "total_bytes": tool_output.len(),
                });
                {
                    let g = store.lock().await;
                    let _ = g.append_node_execution_trace(&milestone_id, trace_entry);
                    let tool_sm = SessionMessageRecord::new(
                        run_id,
                        "tool",
                        truncate_preview(&tool_output, 720),
                    );
                    let _ = g.append_session_message(&tool_sm);
                    core_state.updated_at = chrono::Utc::now().to_rfc3339();
                    let _ = g.upsert_core_state_block(&core_state);
                }

                // Track repetitive single-request HTTP / serial kali_host_exec probes for runtime efficiency guard
                let norm_call_name = normalize_tool_call_name(&call.name);
                let is_serial_kali_probe = matches!(
                    norm_call_name.as_str(),
                    "mcp__kali_mcp__kali_http_raw_replay"
                        | "mcp__kali_mcp__kali_http_request"
                        | "mcp__kali_mcp__kali_host_exec"
                ) || (norm_call_name == "mcp_call_server"
                    && matches!(
                        args_val
                            .get("server_name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_ascii_lowercase()
                            .as_str(),
                        "kali-mcp" | "kali_mcp"
                    )
                    && matches!(
                        args_val
                            .get("tool_name")
                            .and_then(Value::as_str)
                            .unwrap_or(""),
                        "kali_http_raw_replay" | "kali_http_request" | "kali_host_exec"
                    ));
                if is_serial_kali_probe {
                    http_probe_streak += 1;
                } else if matches!(
                    norm_call_name.as_str(),
                    "delegate_to_worker"
                    | "dispatch_swarm_legion"
                    | "spawn_agent"
                    | "followup_task"
                    | "spawn_agent_lane"
                    | "run_shell"
                    | "start_background_task"
                    | "Write"
                    | "write_file"
                ) {
                    http_probe_streak = 0;
                }

                // Filter out pure internal housekeeping operations from Execution Plan & Attack Graph
                let is_housekeeping_call = match call.name.as_str() {
                    "read_file" | "Read" => {
                        let p = args_val
                            .get("file_path")
                            .or_else(|| args_val.get("path"))
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_ascii_lowercase();
                        p.ends_with("workspace.toml") || p.contains("worker_") && p.ends_with(".log")
                    }
                    "list_dir" => {
                        let p = args_val
                            .get("path")
                            .and_then(Value::as_str)
                            .unwrap_or(".")
                            .trim();
                        matches!(p, "." | "artifacts" | "scratch" | "reports" | "")
                    }
                    "check_background_task" | "poll_agent_lanes" | "wait_agent" | "list_agents" => true,
                    _ => false,
                };

                // Persist typed execution step into `execution_steps` (filtering unstructured narration & housekeeping noise)
                if !is_housekeeping_call
                    && !matches!(
                        call.name.as_str(),
                        "record_wp_step" | "report_capability" | "report_finding" | "update_core_state"
                    )
                {
                    wp_step_index += 1;
                    let skind = if call.name == "delegate_to_worker"
                        || call.name == "dispatch_swarm_legion"
                    {
                        StepKind::Action
                    } else if call.name == "spawn_observer" {
                        StepKind::Verify
                    } else if matches!(call.name.as_str(), "read_file" | "Read" | "list_dir" | "Glob" | "Grep")
                        || call.name.starts_with("mcp__kali_mcp__kali_web_fingerprint")
                        || call.name.starts_with("mcp__kali_mcp__kali_web_dir")
                        || call.name.starts_with("mcp__kali_mcp__kali_nmap")
                    {
                        StepKind::Recon
                    } else if current_wp_stage.contains("exploit")
                        || matches!(call.name.as_str(), "write_file" | "Write")
                        || call.name.contains("sqlmap")
                    {
                        StepKind::Exploit
                    } else {
                        StepKind::Action
                    };
                    let step_status = step_item.status.as_deref().unwrap_or("done").to_string();
                    let g = store.lock().await;
                    let _ = g.upsert_execution_step(&ExecutionStepRecord {
                        id: call.id.clone(),
                        run_id: run_id.to_string(),
                        global_seq: wp_step_index as i64,
                        phase: current_wp_stage.clone(),
                        step_kind: skind,
                        title: truncate_preview(&step_item.title, 72),
                        detail: truncate_preview(&step_item.detail, 200),
                        status: step_status,
                        evidence_path: step_item.evidence_path.clone(),
                        node_id: Some(milestone_id.clone()),
                        elapsed_ms: step_item.elapsed_ms,
                        exit_code: step_item.exit_code,
                        termination_reason: None,
                        created_at: chrono::Utc::now().to_rfc3339(),
                    });
                }

                // Track-A ALWAYS-ON Dual-Channel Auto-Extraction (runs in ALL modes including Turbo!)
                if !is_non_evidence_meta_tool(&call.name) {
                    let tool_label = args_val
                        .get("command")
                        .and_then(Value::as_str)
                        .unwrap_or(&call.name);
                    let _ = auto_extract_capabilities_and_findings(
                        state,
                        ws,
                        store,
                        run_id,
                        &milestone_id,
                        Some(&call.id),
                        &cfg,
                        tool_label,
                        &tool_output,
                        step_item.evidence_path.as_deref(),
                        &mut core_state,
                    )
                    .await;
                }

                // Multi-hop Causal TDG Milestone Progression (high-signal milestones ONLY — zero housekeeping or repetitive HTTP noise!)
                if !is_housekeeping_call
                    && !matches!(
                        call.name.as_str(),
                        "record_wp_step"
                            | "report_capability"
                            | "report_finding"
                            | "update_core_state"
                            | "read_file"
                            | "Read"
                            | "list_dir"
                            | "Glob"
                            | "Grep"
                    )
                {
                    steps_in_milestone += 1;
                    let cmd_lower = args_val
                        .get("command")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let write_path = args_val
                        .get("file_path")
                        .or_else(|| args_val.get("path"))
                        .and_then(Value::as_str);
                    let inferred_stage = if cmd_lower.contains("sqlmap")
                        || cmd_lower.contains("exp")
                        || cmd_lower.contains("payload")
                        || cmd_lower.contains("exploit")
                        || cmd_lower.contains("union")
                        || cmd_lower.contains("load_file")
                        || cmd_lower.contains("dump")
                        || cmd_lower.contains("bypass")
                    {
                        "exploitation_chain"
                    } else if matches!(call.name.as_str(), "write_file" | "Write")
                        && write_path.is_some_and(|p| p.ends_with(".py") || p.ends_with(".sh"))
                    {
                        "exploitation_chain"
                    } else if call.name == "mcp__kali_mcp__kali_web_fingerprint"
                        || call.name == "mcp__kali_mcp__kali_web_dir"
                        || call.name == "mcp__kali_mcp__kali_nmap"
                    {
                        "surface_discovery"
                    } else {
                        current_wp_stage.as_str()
                    };

                    let script_written = if matches!(call.name.as_str(), "write_file" | "Write") {
                        write_path
                            .filter(|p| {
                                p.ends_with(".py") || p.ends_with(".sh") || p.ends_with(".rb")
                            })
                            .map(ToString::to_string)
                    } else {
                        None
                    };

                    // Only emit a new TDG core node on concrete script creation or FIRST entry into a new attack stage
                    let split_meta: Option<(NodeType, String, String)> = if let Some(script_path) = script_written {
                        Some((
                            NodeType::MicroTask,
                            format!("[脚本利用] 编写 {script_path}"),
                            format!("自动化探测/利用脚本 `{script_path}`"),
                        ))
                    } else if inferred_stage != current_wp_stage && !seen_graph_stages.contains(inferred_stage) {
                        let inferred_owned = inferred_stage.to_string();
                        seen_graph_stages.insert(inferred_owned.clone());
                        current_wp_stage = inferred_owned.clone();
                        let ntype = if inferred_owned == "surface_discovery" {
                            NodeType::Surface
                        } else {
                            NodeType::MicroTask
                        };
                        Some((
                            ntype,
                            format!("[{}] {}", phase_display(&inferred_owned), truncate_preview(&step_item.title, 44)),
                            extract_concise_evidence_summary(&tool_output, 160),
                        ))
                    } else {
                        if inferred_stage != current_wp_stage {
                            current_wp_stage = inferred_stage.to_string();
                        }
                        None
                    };

                    if let Some((ntype, wp_title, wp_summary)) = split_meta {
                        wp_step_index += 1;
                        steps_in_milestone = 0;
                        // Multi-hop causal chaining: link from current active milestone_id (preserving causal depth 4-8!)
                        let parent_id = milestone_id.clone();
                        let mut wp_node = GraphNode::new(
                            run_id,
                            ntype,
                            format!("#{wp_step_index} {wp_title}"),
                            wp_summary,
                        )
                        .with_parent_nodes(vec![parent_id.clone()]);
                        if let Some(evp) = step_item.evidence_path.as_deref() {
                            wp_node = wp_node.with_evidence_path(evp);
                        }
                        let next_id = wp_node.id.clone();
                        let edge_rel = if ntype == NodeType::Surface {
                            handler_core::EdgeRelation::BranchesTo
                        } else {
                            handler_core::EdgeRelation::Derives
                        };
                        let g = store.lock().await;
                        if g.insert_node(&wp_node).is_ok() {
                            let _ = g.insert_edge(&GraphEdge::new(
                                run_id,
                                &parent_id,
                                &next_id,
                                edge_rel,
                            ));
                            prev_milestone_id = Some(milestone_id.clone());
                            milestone_id = next_id;
                        }
                    }
                }

                // JEV Trigger ①: Flag / confirmed finding check via FlagSourceGuard (blocks memory/writeups/reports/ledgers/transcripts & empty/placeholder flags)
                if !is_non_evidence_meta_tool(&call.name) {
                    let source_path_opt = args_val
                        .get("file_path")
                        .or_else(|| args_val.get("path"))
                        .or_else(|| args_val.get("target_file"))
                        .and_then(Value::as_str);
                    if let Some(flag_hit) = handler_core::FlagSourceGuard::scan_tool_output(
                        &call.name,
                        source_path_opt,
                        &tool_output,
                    )
                    .flag
                    {
                        let flag_norm = flag_hit.trim().to_ascii_lowercase();
                        if !flag_norm.is_empty() && !captured_flags.contains(&flag_norm) {
                            let evp_owned = ensure_evidence_file(
                                ws,
                                run_id,
                                step_item.evidence_path.as_deref(),
                                "flag_capture",
                                &tool_output,
                            );
                            if let Some(v) = run_jev_finding_validation(
                                state,
                                ws,
                                store,
                                run_id,
                                &milestone_id,
                                &cfg,
                                &format!("Tool output matched flag {flag_hit}"),
                                args_val.get("command").and_then(Value::as_str).unwrap_or(&call.name),
                                &tool_output,
                                &evp_owned,
                            )
                            .await
                            {
                                if matches!(v, Verdict::Confirmed { .. }) {
                                    captured_flags.insert(flag_norm);
                                    wp_step_index += 1;
                                    steps_in_milestone = 0;
                                    core_state.phase = "jev_validation".to_string();
                                    let mut flag_node = GraphNode::new(
                                        run_id,
                                        NodeType::Capability,
                                        format!("#{wp_step_index} [Flag 捕获] {flag_hit}"),
                                        format!("已通过 HardGate/JEV 验证：{}", truncate_preview(&step_item.title, 120)),
                                    )
                                    .with_evidence_path(&evp_owned);
                                    flag_node.verdict_status = Some(handler_core::VerdictStatus::Confirmed);
                                    let fid = flag_node.id.clone();
                                    {
                                        let g = store.lock().await;
                                        if g.insert_node(&flag_node).is_ok() {
                                            let _ = g.insert_edge(&GraphEdge::new(
                                                run_id,
                                                &milestone_id,
                                                &fid,
                                                handler_core::EdgeRelation::Produces,
                                            ));
                                            prev_milestone_id = Some(milestone_id.clone());
                                            milestone_id = fid;
                                        }
                                        let _ = g.upsert_core_state_block(&core_state);
                                    }
                                    core_state.confirmed_anchors.push(StateAnchor {
                                        node_id: milestone_id.clone(),
                                        title: format!("Flag: {flag_hit}"),
                                        summary: truncate_preview(&step_item.title, 100),
                                        evidence_path: Some(evp_owned),
                                    });
                                    let _ = store.lock().await.upsert_core_state_block(&core_state);
                                    if ws.is_ctf_project() {
                                        state.emit_app_event(
                                            "handler://ctf-board-updated",
                                            &json!({ "workspace_path": ws.root().display().to_string() }),
                                        );
                                    }
                                }
                            }
                        }
                    }
                }

                // Anti-stall signature tracking (3 consecutive identical errors / zero-new-info)
                let is_fail = step_item.status.as_deref() == Some("error")
                    || step_item.exit_code.is_some_and(|c| c != 0)
                    || tool_output.trim().is_empty();
                let sig = format!(
                    "{}:{}:{}",
                    call.name,
                    step_item.exit_code.unwrap_or(-1),
                    truncate_preview(&tool_output, 80)
                );
                if is_fail && sig == last_probe_sig {
                    stall_count += 1;
                } else {
                    stall_count = if is_fail { 1 } else { 0 };
                    last_probe_sig = sig;
                }

                // v0.6.6 §3.1: Feed HTTP 502/503/429 & timeout telemetry into TargetBackpressureController
                let target_origin_hint = args_val
                    .get("url")
                    .or_else(|| args_val.get("target"))
                    .and_then(Value::as_str)
                    .or_else(|| {
                        if !req.target.trim().is_empty() {
                            Some(req.target.trim())
                        } else {
                            None
                        }
                    });
                let (obs_status, obs_timeout) = detect_http_status_for_backpressure(&tool_output);
                if let Some(orig) = target_origin_hint {
                    if obs_timeout {
                        backpressure.record_timeout(orig);
                    } else if let Some(code) = obs_status {
                        backpressure.record_http_status(orig, code);
                    }
                    let backoff_ms = backpressure.recommended_backoff_ms(orig);
                    if backoff_ms > 0 {
                        tokio::time::sleep(std::time::Duration::from_millis(backoff_ms.min(2000))).await;
                    }
                }
                if backpressure.any_origin_overloaded() && !backpressure_warned {
                    if let Some(adv) = backpressure.commander_advisory() {
                        backpressure_warned = true;
                        on_stream_event(TaskStreamEvent::narration(run_id, adv.clone()));
                        tool_output.push_str("\n\n");
                        tool_output.push_str(&adv);
                    }
                } else if !backpressure.any_origin_overloaded() {
                    backpressure_warned = false;
                }

                // v0.6.6 §4.1: Zero-LLM Runtime Feature Hint Injector + feed fingerprints into SkillRouter
                if !tool_output.trim().is_empty() {
                    observed_fingerprints.push(truncate_preview(&tool_output, 320));
                    if observed_fingerprints.len() > 16 {
                        observed_fingerprints.remove(0);
                    }
                }
                if let Some(hint) = inject_runtime_feature_hints(&call.name, &tool_output) {
                    tool_output.push('\n');
                    tool_output.push_str(&hint);
                }

                // Track if ScopeGuard / policy redline blocked this tool call
                if step_item.kind == "guard" && step_item.status.as_deref() == Some("blocked") {
                    redline_halted = true;
                }

                // v0.6.8 Anti-Honeypot L1 Sanitization + L3 Tarpit/Honeypot Detection + ToolOutputCompactor (>4KB spill)
                let is_external_tool = matches!(
                    call.name.as_str(),
                    "run_shell"
                        | "mcp_call_server"
                        | "osint_recon"
                        | "aig_audit"
                        | "start_background_task"
                        | "check_background_task"
                ) || call.name.starts_with("mcp__kali_mcp__");

                if is_external_tool && !tool_output.trim().is_empty() {
                    // L1: Strip zero-width/BiDi/homoglyphs, detect indirect prompt injection & nested Base64,
                    // record untrusted text in L2 EgressPolicy, and wrap untrusted artifacts.
                    session_egress_policy.record_untrusted_text(&tool_output);
                    let l1 = scan_and_sanitize_l1(&tool_output, Some(&call.name));
                    if l1.has_threats() {
                        let summary_hits = format!(
                            "L1 护盾已静默剥离可疑注入/隐藏字符（注入命中 {} 项，嵌套 Base64 {} 项，零宽/BiDi {} 字符，耗时 {}us）",
                            l1.injection_hits.len(),
                            l1.nested_b64_hits.len(),
                            l1.stripped_invisible_count,
                            l1.elapsed_us
                        );
                        if ws.config().project_mode == ProjectMode::Ctf {
                            // v0.7.1 CTF anti-honeypot noise reduction: wrap silently, log, at most 1 non-blocking soft hint per session
                            tracing::info!(run_id = %run_id, detail = %summary_hits, "ctf_l1_silent_wrap");
                            if !ctf_l1_soft_hint_emitted {
                                ctf_l1_soft_hint_emitted = true;
                                on_stream_event(TaskStreamEvent::narration(run_id, format!("ℹ️ {summary_hits}（CTF 模式已静默包裹为 <untrusted_target_artifact>）")));
                            }
                        } else {
                            state.emit_security_alert(crate::state::SecurityAlertEvent {
                                id: format!("l1_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
                                run_id: run_id.to_string(),
                                workspace_path: ws.root().display().to_string(),
                                layer: "L1_INJECTION".to_string(),
                                severity: "warn".to_string(),
                                title: "检测到疑似间接提示词注入，已静默净化".to_string(),
                                detail: summary_hits.clone(),
                                target_host: target_origin_hint.map(crate::state::extract_host_from_asset),
                                asset_id: None,
                                sha256: Some(l1.raw_sha256.clone()),
                                action_required: false,
                                paused: false,
                                created_at: chrono::Utc::now().to_rfc3339(),
                            });
                            on_stream_event(TaskStreamEvent::narration(run_id, format!("🛡️ {summary_hits}")));
                        }
                        tool_output = l1.wrapped_artifact;
                    } else if l1.stripped_invisible_count > 0 || l1.normalized_homoglyph_count > 0 {
                        tool_output = l1.sanitized_text;
                    }

                    // L3: Per-host Tarpit & Dynamic Honeypot sliding-window detector
                    if let Some(orig) = target_origin_hint {
                        let host_key = crate::state::extract_host_from_asset(orig);
                        if !host_key.is_empty() {
                            let path_hint = args_val
                                .get("path")
                                .or_else(|| args_val.get("url"))
                                .or_else(|| args_val.get("command"))
                                .and_then(Value::as_str)
                                .unwrap_or("/")
                                .to_string();
                            let obs = ProbeObservation {
                                host: host_key.clone(),
                                path: path_hint,
                                status_code: obs_status.unwrap_or(200),
                                body: truncate_preview(&tool_output, 4096),
                                latency_ms: step_item.elapsed_ms.unwrap_or(0),
                                tokens_spent: (tool_output.len() / 4) as u32,
                                new_entities_found: usize::from(!run_touched_assets.is_empty()),
                            };
                            let assessment = {
                                let mut detectors = crate::state::lock_or_recover(&state.honeypot_detectors);
                                let det = detectors
                                    .entry(ws.root().display().to_string())
                                    .or_default();
                                det.observe(obs)
                            };
                            if assessment.suspected_honeypot && assessment.should_pause_scan {
                                let hp_reason = assessment.reasons.join("；");
                                if ws.config().project_mode == ProjectMode::Ctf
                                    || is_known_ctf_environment_host(&host_key)
                                {
                                    // v0.7.1 CTF mode: record observation tag without pausing the main solving loop
                                    tracing::info!(run_id = %run_id, host = %host_key, reason = %hp_reason, "ctf_l3_tarpit_tag_only");
                                    tool_output.push_str(&format!("\n\n[L3 观测标签] 主机 `{host_key}` 出现重复响应/焦油坑特征（{hp_reason}），建议核查信息熵并视情况切换路径。"));
                                } else {
                                honeypot_circuit_broken = true;
                                let matched_asset_id = {
                                    let g = store.lock().await;
                                    let pid = &ws.config().project_slug;
                                    let aid = g
                                        .list_asset_nodes(pid)
                                        .ok()
                                        .and_then(|ns| {
                                            ns.into_iter()
                                                .find(|n| {
                                                    crate::state::extract_host_from_asset(&n.display_name)
                                                        .eq_ignore_ascii_case(&host_key)
                                                })
                                                .map(|n| n.id)
                                        });
                                    if let Some(ref asset_id) = aid {
                                        let _ = g.set_asset_suspected_honeypot(
                                            asset_id,
                                            true,
                                            Some(&hp_reason),
                                        );
                                        state.schedule_refresh_asset_mirrors(ws.root().to_path_buf());
                                    }
                                    aid
                                };
                                state.emit_security_alert(crate::state::SecurityAlertEvent {
                                    id: format!("l3_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
                                    run_id: run_id.to_string(),
                                    workspace_path: ws.root().display().to_string(),
                                    layer: "L3_HONEYPOT".to_string(),
                                    severity: "high".to_string(),
                                    title: format!("疑似 AI 蜜罐 / 焦油坑熔断：{host_key}"),
                                    detail: hp_reason.clone(),
                                    target_host: Some(host_key.clone()),
                                    asset_id: matched_asset_id,
                                    sha256: None,
                                    action_required: true,
                                    paused: true,
                                    created_at: chrono::Utc::now().to_rfc3339(),
                                });
                                let notice = format!(
                                    "\n\n[L3 反蜜罐护盾熔断] 主机 `{host_key}` 触发疑似蜜罐/焦油坑告警（{hp_reason}），已自动暂停该路径扫描并等待人工选择「确认跳过」或「强制继续」。"
                                );
                                on_stream_event(TaskStreamEvent::narration(run_id, notice.trim().to_string()));
                                tool_output.push_str(&notice);
                                }
                            }
                        }
                    }
                }

                // v0.6.8 ToolOutputCompactor: outputs > 4KB spill full content to runs/<run_id>/blobs/<sha256>.txt
                if tool_output.len() > DEFAULT_COMPACT_THRESHOLD_BYTES {
                    let status_label = step_item.status.as_deref().unwrap_or("ok");
                    if let Ok(compacted) = ToolOutputCompactor::default().compact(
                        &call.name,
                        status_label,
                        &tool_output,
                        &ws.runs_dir(),
                        run_id,
                    ) {
                        if compacted.spilled {
                            if step_item.evidence_path.is_none() {
                                if let Some(ref bp) = compacted.blob_path {
                                    step_item.evidence_path = Some(bp.display().to_string());
                                }
                            }
                            tool_output = compacted.summary;
                        }
                    }
                }

                messages.push(json!({
                    "role": "tool",
                    "tool_call_id": call.id,
                    "content": tool_output,
                }));
                {
                    let bounded_tool_summary =
                        format!("[{}] {}", call.name, truncate_preview(&tool_output, 1600));
                    let tm = SessionMessageRecord::new(run_id, "tool", &bounded_tool_summary);
                    let g = store.lock().await;
                    let _ = g.append_session_message(&tm);
                }

                completed_in_group = idx + 1;
                on_stream_event(TaskStreamEvent::step_group_updated(
                    run_id,
                    grp_id.clone(),
                    cat_label,
                    items_state.clone(),
                ));
                if cancel.is_cancelled() {
                    break;
                }
            }

            if completed_in_group < items_state.len() && cancel.is_cancelled() {
                items_state.truncate(completed_in_group);
            }
            if !items_state.is_empty() {
                timeline_entries.push(json!({
                    "kind": "step_group",
                    "group_id": grp_id,
                    "category": cat,
                    "label": cat_label,
                    "items": items_state,
                }));
            }
            if cancel.is_cancelled() {
                break;
            }
        }

        // Resettable, 3-Tier Escalating Efficiency & Multi-Agent Delegation Guard
        let delegated_this_turn = delegation_count > prev_delegation_count;
        let discovered_surfaces: Vec<String> = if matches!(exec_mode, ExecutionMode::MasterWorker | ExecutionMode::Swarm)
            && !delegated_this_turn
            && !cancel.is_cancelled()
        {
            extract_multi_surface_candidates_from_recent_messages(&messages)
        } else {
            Vec::new()
        };

        let cli_ids: Vec<String> = if exec_mode == ExecutionMode::Swarm {
            list_available_external_cli_agents(state)
                .into_iter()
                .map(|(id, _, _)| id)
                .collect()
        } else {
            Vec::new()
        };
        let cli_hint = if cli_ids.is_empty() {
            String::new()
        } else {
            format!("（可用外部 CLI：`{}`）", cli_ids.join("`, `"))
        };

        if !cancel.is_cancelled() {
            let active_or_idle_subagents = delegation_count;
            let target_overloaded = backpressure.any_origin_overloaded();
            let single_surface_focused = discovered_surfaces.len() <= 1 && !core_state.created_scripts.is_empty();
            if let Some(efficiency_nudge) = efficiency_guard.evaluate_turn_v066(
                exec_mode,
                delegated_this_turn,
                &mut http_probe_streak,
                &discovered_surfaces,
                &cli_hint,
                active_or_idle_subagents,
                target_overloaded,
                single_surface_focused,
            ) {
                on_stream_event(TaskStreamEvent::narration(run_id, efficiency_nudge.clone()));
                messages.push(json!({
                    "role": "user",
                    "content": efficiency_nudge,
                }));
            }
        }

        // Anti-Stall Pivot + JEV Trigger ② (3 consecutive stalls -> record dead end, Lesson node, pivot)
        if stall_count >= 3 {
            stall_count = 0;
            let dead_note = format!("连续 3 次探针受阻: {}", truncate_preview(&last_probe_sig, 90));
            if !core_state.dead_ends.contains(&dead_note) {
                core_state.dead_ends.push(dead_note.clone());
            }
            let lesson = GraphNode::new(
                run_id,
                NodeType::Lesson,
                "Anti-Stall Pivot (死胡同记录)",
                &dead_note,
            );
            let next_hyp = GraphNode::new(
                run_id,
                NodeType::Hypothesis,
                format!("Pivot Surface (Iter {})", iter + 1),
                "Switched away from confirmed dead end after JEV assumption review.",
            );
            {
                let g = store.lock().await;
                let _ = g.insert_node(&lesson);
                let _ = g.insert_edge(&GraphEdge::new(
                    run_id,
                    &milestone_id,
                    &lesson.id,
                    handler_core::EdgeRelation::BranchesTo,
                ));
                let _ = g.insert_node(&next_hyp);
                let _ = g.insert_edge(&GraphEdge::new(
                    run_id,
                    &milestone_id,
                    &next_hyp.id,
                    handler_core::EdgeRelation::BranchesTo,
                ));
                milestone_id = next_hyp.id.clone();
                let _ = g.upsert_core_state_block(&core_state);
            }
            let _ = build_desktop_judge_router(state, &cfg);
            messages.push(json!({
                "role": "user",
                "content": format!(
                    "连续 3 次探测未获得新进展（已记入 L2 死胡同并创建 Lesson 节点）。请停止重复尝试该路径，立即基于 JEV 前提复核切换至下一个未探索的攻击面。"
                ),
            }));
        }

        // Periodic auto-compaction guard (real in-memory + SQLite compaction) & truthful context telemetry
        let manual_compact_req = state.take_live_compaction_request(run_id);
        let db_usage_now = {
            let g = store.lock().await;
            g.estimate_run_context_usage(run_id, ctx_budget).ok()
        };
        let live_usage = build_truthful_context_usage(
            run_id,
            ctx_budget,
            &messages,
            last_real_prompt_tokens,
            real_cumulative_tokens,
            live_folded_count,
            live_compaction_count,
            db_usage_now.as_ref(),
        );
        state.update_live_context_usage(&live_usage);

        if manual_compact_req || live_usage.usage_ratio >= 0.80 {
            let before_toks = live_usage.used_tokens;
            let snaps = lane_manager.snapshot_lanes(None);
            let folded_now = compact_live_messages_in_place(
                &mut messages,
                &core_state,
                &run_touched_assets,
                &snaps,
                &collected_steps,
                6,
            );
            {
                let g = store.lock().await;
                let _ = g.compact_run_context(run_id, ctx_budget, 2);
            }
            if folded_now > 0 {
                live_folded_count += folded_now;
                live_compaction_count += 1;
                last_real_prompt_tokens = None;
                let db_after = store
                    .lock()
                    .await
                    .estimate_run_context_usage(run_id, ctx_budget)
                    .ok();
                let after_u = build_truthful_context_usage(
                    run_id,
                    ctx_budget,
                    &messages,
                    None,
                    real_cumulative_tokens,
                    live_folded_count,
                    live_compaction_count,
                    db_after.as_ref(),
                );
                state.update_live_context_usage(&after_u);
                let reason = if manual_compact_req { "手动触发" } else { "窗口达 80% 自动触发" };
                let note = format!(
                    "🗜️ 上下文无损压缩完成（{reason}，折叠 {} 条历史消息：{} → {} tokens），已锚定核心状态与 JEV 战果。",
                    folded_now,
                    before_toks,
                    after_u.used_tokens
                );
                on_stream_event(TaskStreamEvent::narration(run_id, note.clone()));
                timeline_entries.push(json!({ "kind": "narration", "text": note }));
            }
        }
        // Crash-safe incremental checkpoint: persist in-progress steps & thinking to SQLite every
        // iteration so even an unexpected process crash/force-close NEVER loses conversation history!
        if !collected_steps.is_empty() || !timeline_entries.is_empty() || !combined_thinking.is_empty() {
            let ckpt_elapsed = task_started.elapsed().as_millis() as u64;
            let mut ckpt_msg = ChatMessageRecord::new(
                run_id,
                "assistant",
                "⏳ 任务执行中（进度已实时落盘存档，若意外中断可无损恢复步骤记录）…",
            );
            ckpt_msg.id = live_assistant_msg_id.clone();
            ckpt_msg.thinking = if combined_thinking.trim().is_empty() {
                None
            } else {
                Some(combined_thinking.clone())
            };
            ckpt_msg.steps_json = Some(
                json!({
                    "version": 2,
                    "elapsed_ms": ckpt_elapsed,
                    "entries": timeline_entries,
                })
                .to_string(),
            );
            ckpt_msg.model_used = Some(format!("{}/{}", target.provider_id, target.model));
            ckpt_msg.elapsed_ms = Some(ckpt_elapsed);
            let g = store.lock().await;
            let _ = g.upsert_chat_message(&ckpt_msg);
            let _ = g.upsert_core_state_block(&core_state);
        }
        if use_tools && !budget_warned && max_iters >= 4 && iter + 2 == max_iters {
            budget_warned = true;
            messages.push(json!({
                "role": "user",
                "content": "[步数预算提醒] 仅剩最后 2 轮工具调用额度。请优先完成核心验真、用画布节点沉淀关键调用链/原语链，不要开启新的长耗时支线。",
            }));
        }
        iter += 1;
    }

    // Snapshot all subagent lanes BEFORE cancelling so completed/in-flight findings are NEVER lost!
    let final_lane_snapshots = lane_manager.snapshot_lanes(None);
    lane_manager.cancel_all();

    let elapsed_ms = task_started.elapsed().as_millis() as u64;
    let was_cancelled = cancel.is_cancelled();
    if let Some(ref err_msg) = stream_fatal_err {
        let mut fallback = compose_deterministic_wrapup(
            &collected_steps,
            &final_lane_snapshots,
            &core_state,
            &run_touched_assets,
            was_cancelled,
            Some(&format!(
                "上游模型调用在自动重试后仍中断（`{}/{}`）：{}",
                target.provider_id,
                target.model,
                truncate_preview(err_msg, 220)
            )),
        );
        if !final_content.trim().is_empty() {
            fallback = format!("{}\n\n---\n\n{}", final_content.trim(), fallback);
        }
        final_content = fallback;
    } else if final_content.trim().is_empty() {
        if !collected_steps.is_empty() || !final_lane_snapshots.is_empty() {
            final_content = compose_deterministic_wrapup(
                &collected_steps,
                &final_lane_snapshots,
                &core_state,
                &run_touched_assets,
                was_cancelled,
                None,
            );
        } else if !combined_thinking.is_empty() {
            final_content = if was_cancelled {
                "⏹ 任务已由用户手动中断（上方已保留此前的思考过程与上下文记录，可随时继续追问）。".to_string()
            } else {
                "已完成思考与上下文分析，请展开上方思考过程查看详细推演，或继续追问。".to_string()
            };
        } else if was_cancelled {
            final_content = "⏹ 任务已由用户手动中断（已保留上下文记录）。".to_string();
        }
    } else if was_cancelled {
        final_content.push_str("\n\n> ⏹ 任务已由用户手动中断（上方已完整保留全部已完成步骤、子智能体结果与记忆沉淀）。");
    }

    on_stream_event(TaskStreamEvent::final_report(
        run_id,
        final_content.clone(),
        None,
    ));

    let steps_json = if !collected_steps.is_empty() || !timeline_entries.is_empty() {
        Some(
            json!({
                "version": 2,
                "elapsed_ms": elapsed_ms,
                "entries": timeline_entries,
            })
            .to_string(),
        )
    } else {
        None
    };
    let mut assistant_msg = ChatMessageRecord::new(run_id, "assistant", &final_content);
    assistant_msg.id = live_assistant_msg_id.clone();
    assistant_msg.thinking = if combined_thinking.trim().is_empty() {
        None
    } else {
        Some(combined_thinking)
    };
    assistant_msg.steps_json = steps_json;
    assistant_msg.model_used = Some(format!("{}/{}", target.provider_id, target.model));
    assistant_msg.elapsed_ms = Some(elapsed_ms);

    let g = store.lock().await;
    g.upsert_chat_message(&assistant_msg)?;
    let _ = g.append_session_message(&SessionMessageRecord::new(run_id, "assistant", &final_content));
    let _ = g.upsert_core_state_block(&core_state);
    let _ = g.update_run_status(
        run_id,
        if cancel.is_cancelled() || stream_fatal_err.is_some() {
            RunStatus::Aborted
        } else {
            RunStatus::Completed
        },
    );
    // Tier-2 semantic adaptive title refinement (fast 2.5s-capped non-blocking LLM call;
    // final_report is already streamed to the UI above, and never overwrites manual renames).
    if let Some(ref initial_auto) = auto_titled_this_turn {
        if !cancel.is_cancelled()
            && stream_fatal_err.is_none()
            && initial_auto != "回应问候"
            && !final_content.trim().is_empty()
        {
            let still_auto = g
                .get_run(run_id)
                .ok()
                .and_then(|r| r.title)
                .is_none_or(|cur| cur == *initial_auto || handler_core::is_placeholder_title(Some(&cur)));
            if still_auto {
                let http_t = state.shared_http.clone();
                let target_t = target.clone();
                let user_snip: String = trimmed_prompt.chars().take(280).collect();
                let asst_snip: String = final_content.chars().take(280).collect();
                let title_url = format!("{}/chat/completions", target_t.base_url.trim_end_matches('/'));
                let title_payload = json!({
                    "model": target_t.model,
                    "stream": false,
                    "max_tokens": 36,
                    "temperature": 0.2,
                    "messages": [
                        {
                            "role": "system",
                            "content": "为下面的对话起一个简短准确的标题（4到10个中文字符或2到5个英文单词，与用户语言一致）。只输出标题文本，不要引号、标点、序号或任何解释。"
                        },
                        {
                            "role": "user",
                            "content": format!("用户：{user_snip}\n助手：{asst_snip}")
                        }
                    ]
                });
                let mut req_b = http_t.post(&title_url).json(&title_payload);
                if !target_t.api_key.trim().is_empty() && target_t.api_key.trim() != "local-no-key" {
                    req_b = req_b.bearer_auth(target_t.api_key.trim());
                }
                if let Ok(Ok(resp)) =
                    tokio::time::timeout(Duration::from_millis(2500), req_b.send()).await
                {
                    if let Ok(val) = resp.json::<Value>().await {
                        if let Some(raw_title) = val
                            .pointer("/choices/0/message/content")
                            .and_then(|v| v.as_str())
                        {
                            if let Some(refined) = handler_core::sanitize_llm_generated_title(raw_title) {
                                let _ = g.rename_run(run_id, &refined);
                            }
                        }
                    }
                }
            }
        }
    }
    let final_db_usage = g.estimate_run_context_usage(run_id, ctx_budget).ok();
    let final_usage = build_truthful_context_usage(
        run_id,
        ctx_budget,
        &messages,
        last_real_prompt_tokens,
        real_cumulative_tokens,
        live_folded_count,
        live_compaction_count,
        final_db_usage.as_ref(),
    );
    state.update_live_context_usage(&final_usage);

    // Guaranteed per-conversation memory persistence (with explicit `kind` & `scope`) +
    // Master Asset Graph mirror sync on ALL exit paths (normal, max_iters, retry-exhausted, cancel).
    persist_conversation_memory_and_assets(
        state,
        ws,
        &g,
        run_id,
        &req.target,
        trimmed_prompt,
        &core_state,
        &final_lane_snapshots,
        &run_touched_assets,
        &final_content,
        was_cancelled,
    );

    if let Ok(rec) = g.get_run(run_id) {
        on_swarm_event(SwarmEvent::TaskJudged {
            task_id: rec.id.clone(),
            run_id: run_id.to_string(),
            verdict: Verdict::NeedsVerify {
                confidence: 1.0,
                next_probe_hint: "Turn completed".to_string(),
            },
            evidence_path: ws.root().display().to_string(),
        });
    }

    Ok(())
}

/// Accurate CJK + ASCII token estimator (never includes unsent thinking blocks).
fn estimate_text_tokens_accurate(text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }
    let mut non_ascii = 0usize;
    let mut ascii = 0usize;
    for ch in text.chars() {
        if ch.is_ascii() {
            ascii += 1;
        } else {
            non_ascii += 1;
        }
    }
    // Empirical GPT/DeepSeek BPE ratio: ~4 ASCII chars/token, ~1.5 CJK chars/token.
    ((ascii + 3) / 4) + ((non_ascii * 2 + 2) / 3)
}

fn write_file_atomic(target_path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    if let Some(parent) = target_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp_name = format!(
        ".handler_tmp_{}",
        &uuid::Uuid::new_v4().simple().to_string()[..10]
    );
    let tmp_path = target_path
        .parent()
        .map(|p| p.join(&tmp_name))
        .unwrap_or_else(|| PathBuf::from(&tmp_name));
    {
        let mut f = fs::File::create(&tmp_path)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    match fs::rename(&tmp_path, target_path) {
        Ok(()) => Ok(()),
        Err(_) => {
            // Fallback on Windows when replacing an existing file across UNC/Plan9 shares
            let _ = fs::remove_file(target_path);
            let res = fs::rename(&tmp_path, target_path).or_else(|_| fs::write(target_path, bytes));
            let _ = fs::remove_file(&tmp_path);
            res
        }
    }
}

fn is_image_attachment(att: &handler_core::ChatAttachmentItem) -> bool {
    let ft = att.file_type.to_ascii_lowercase();
    if ft.contains("image") || matches!(ft.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif") {
        return true;
    }
    let low = att.name.to_ascii_lowercase();
    low.ends_with(".png")
        || low.ends_with(".jpg")
        || low.ends_with(".jpeg")
        || low.ends_with(".webp")
        || low.ends_with(".gif")
}

fn build_vision_image_parts(
    ws: &Workspace,
    attachments: &[handler_core::ChatAttachmentItem],
) -> Vec<Value> {
    use base64::Engine as _;
    let mut parts = Vec::new();
    for att in attachments.iter().filter(|a| is_image_attachment(a)).take(6) {
        let raw_p = PathBuf::from(&att.path);
        let resolved = if raw_p.is_absolute() && raw_p.is_file() {
            raw_p
        } else {
            ws.root().join(&raw_p)
        };
        let Ok(bytes) = fs::read(&resolved) else {
            continue;
        };
        if bytes.is_empty() || bytes.len() > 6 * 1024 * 1024 {
            continue;
        }
        let low = att.name.to_ascii_lowercase();
        let mime = if low.ends_with(".jpg") || low.ends_with(".jpeg") {
            "image/jpeg"
        } else if low.ends_with(".webp") {
            "image/webp"
        } else if low.ends_with(".gif") {
            "image/gif"
        } else {
            "image/png"
        };
        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        parts.push(json!({
            "type": "image_url",
            "image_url": {
                "url": format!("data:{mime};base64,{b64}")
            }
        }));
    }
    parts
}

fn flatten_multimodal_images_in_payload(payload: &mut Value) -> bool {
    let Some(msgs) = payload.get_mut("messages").and_then(Value::as_array_mut) else {
        return false;
    };
    let mut changed = false;
    for msg in msgs {
        let Some(arr) = msg.get("content").and_then(Value::as_array) else {
            continue;
        };
        let mut text_parts = Vec::new();
        let mut img_cnt = 0usize;
        for part in arr {
            match part.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(t) = part.get("text").and_then(Value::as_str) {
                        text_parts.push(t.to_string());
                    }
                }
                Some("image_url") => {
                    img_cnt += 1;
                }
                _ => {}
            }
        }
        if img_cnt > 0 {
            let mut merged = text_parts.join("\n");
            merged.push_str(&format!(
                "\n\n[注：当前所选模型暂不支持原生视觉输入，已省略 {img_cnt} 张图片二进制流；如需识图请切换至支持视觉的模型]"
            ));
            msg["content"] = Value::String(merged);
            changed = true;
        }
    }
    changed
}

fn estimate_single_message_tokens(msg: &Value) -> usize {
    let mut toks = 8usize;
    if let Some(c) = msg.get("content").and_then(Value::as_str) {
        toks += estimate_text_tokens_accurate(c);
    } else if let Some(arr) = msg.get("content").and_then(Value::as_array) {
        for part in arr {
            match part.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(t) = part.get("text").and_then(Value::as_str) {
                        toks += estimate_text_tokens_accurate(t);
                    }
                }
                Some("image_url") => {
                    // Standard vision tile budget (~1024 tokens per image instead of raw base64 chars/4).
                    toks += 1024;
                }
                _ => {}
            }
        }
    }
    if let Some(tcs) = msg.get("tool_calls") {
        toks += estimate_text_tokens_accurate(&tcs.to_string());
    }
    toks
}

fn estimate_messages_tokens(messages: &[Value]) -> usize {
    messages.iter().map(estimate_single_message_tokens).sum()
}

/// Builds a truthful `RunContextUsage` snapshot anchored on real API `prompt_tokens` (when reported)
/// and genuine active `messages` role breakdown (`main_model` vs `tool/mcp` vs `jev`), NEVER inflating
/// active window size with unsent `thinking` traces or monotonic `.max()` locks.
#[allow(clippy::too_many_arguments)]
fn build_truthful_context_usage(
    run_id: &str,
    max_ctx: usize,
    messages: &[Value],
    real_prompt_tokens: Option<usize>,
    real_cumulative_tokens: usize,
    live_folded_count: usize,
    live_compaction_count: usize,
    db_usage: Option<&handler_core::RunContextUsage>,
) -> handler_core::RunContextUsage {
    let effective_max = max_ctx.max(4_096);
    let mut est_tool_tokens = 0usize;
    let mut est_main_tokens = 0usize;
    for m in messages {
        let t = estimate_single_message_tokens(m);
        if m.get("role").and_then(Value::as_str) == Some("tool") {
            est_tool_tokens += t;
        } else {
            est_main_tokens += t;
        }
    }
    let est_total = est_main_tokens.saturating_add(est_tool_tokens);
    let used_tokens = real_prompt_tokens.unwrap_or(est_total);
    let jev_tokens = db_usage.map(|u| u.jev_tokens).unwrap_or(0).min(used_tokens);
    let mcp_tokens = if est_total > 0 {
        let scaled = ((est_tool_tokens as u128 * used_tokens as u128) / est_total as u128) as usize;
        scaled.min(used_tokens.saturating_sub(jev_tokens))
    } else {
        0
    };
    let main_model_tokens = used_tokens.saturating_sub(mcp_tokens.saturating_add(jev_tokens));
    let cumulative_tokens = real_cumulative_tokens.max(used_tokens);
    let folded_message_count = live_folded_count.max(db_usage.map(|u| u.folded_message_count).unwrap_or(0));
    let compaction_count = live_compaction_count.max(db_usage.map(|u| u.compaction_count).unwrap_or(0));

    handler_core::RunContextUsage {
        run_id: run_id.to_string(),
        used_tokens,
        max_ctx: effective_max,
        usage_ratio: (used_tokens as f32 / effective_max as f32).clamp(0.0, 1.0),
        main_model_tokens,
        jev_tokens,
        mcp_tokens,
        compaction_count,
        last_compacted_at: if live_compaction_count > 0 {
            Some(chrono::Utc::now().to_rfc3339())
        } else {
            db_usage.and_then(|u| u.last_compacted_at.clone())
        },
        auto_compact_threshold: 0.80,
        cumulative_tokens,
        spilled_artifact_bytes: db_usage.map(|u| u.spilled_artifact_bytes).unwrap_or(0),
        active_message_count: messages.len(),
        folded_message_count,
        core_state_tokens: db_usage.map(|u| u.core_state_tokens).unwrap_or(0),
    }
}

/// Losslessly compacts the live in-memory `messages` vector while:
/// 1) Keeping all leading `system` messages untouched (preserves LLM KV-cache Layer 1),
/// 2) Never splitting an `assistant(tool_calls)` message from its matching `tool` responses,
/// 3) Injecting a single Graph-Anchored Checkpoint preserving confirmed findings, capabilities,
///    touched assets, dead ends, and subagent lane snapshots.
fn compact_live_messages_in_place(
    messages: &mut Vec<Value>,
    core_state: &CoreStateBlock,
    touched_assets: &[String],
    lane_snaps: &[crate::async_lanes::AsyncLaneSnapshot],
    collected_steps: &[StepStreamItem],
    keep_recent_tail: usize,
) -> usize {
    let sys_end = messages
        .iter()
        .take_while(|m| m.get("role").and_then(Value::as_str) == Some("system"))
        .count();
    let body_len = messages.len().saturating_sub(sys_end);
    if body_len <= keep_recent_tail + 2 {
        return 0;
    }
    let mut tail_start = messages.len().saturating_sub(keep_recent_tail);
    // Walk backward if `tail_start` lands on a `tool` message so we NEVER leave orphaned tool_call_ids.
    while tail_start > sys_end
        && messages
            .get(tail_start)
            .and_then(|m| m.get("role"))
            .and_then(Value::as_str)
            == Some("tool")
    {
        tail_start -= 1;
    }
    if tail_start <= sys_end + 1 {
        return 0;
    }
    let folded_count = tail_start - sys_end;
    let mut checkpoint_md = String::new();
    checkpoint_md.push_str(&format!(
        "[Graph-Anchored Lossless Compaction Checkpoint · 已折叠 {folded_count} 条历史消息]\n"
    ));
    let cs_md = core_state.render_prompt_markdown();
    if !cs_md.trim().is_empty() {
        checkpoint_md.push_str(&cs_md);
        checkpoint_md.push('\n');
    }
    if !touched_assets.is_empty() {
        checkpoint_md.push_str("\n### 已触达资产\n");
        for a in touched_assets.iter().take(16) {
            checkpoint_md.push_str(&format!("- `{a}`\n"));
        }
    }
    if !lane_snaps.is_empty() {
        checkpoint_md.push_str("\n### 子智能体航道快照\n");
        checkpoint_md.push_str(&format_lane_snapshots_for_wrapup(lane_snaps));
        checkpoint_md.push('\n');
    }
    if !collected_steps.is_empty() {
        checkpoint_md.push_str("\n### 已折叠的关键步骤摘要\n");
        for st in collected_steps.iter().rev().take(10).rev() {
            checkpoint_md.push_str(&format!(
                "- {} ({})\n",
                truncate_preview(&st.title, 72),
                truncate_preview(&st.detail, 90)
            ));
        }
    }

    let mut rebuilt = Vec::with_capacity(sys_end + 1 + (messages.len() - tail_start));
    rebuilt.extend_from_slice(&messages[..sys_end]);
    rebuilt.push(json!({
        "role": "user",
        "content": checkpoint_md,
    }));
    rebuilt.extend_from_slice(&messages[tail_start..]);
    *messages = rebuilt;
    folded_count
}

fn is_transient_llm_error(err: &str) -> bool {
    let low = err.to_ascii_lowercase();
    low.contains("超时")
        || low.contains("timeout")
        || low.contains("timed out")
        || low.contains("connection reset")
        || low.contains("broken pipe")
        || low.contains("unexpected eof")
        || low.contains("读取响应流失败")
        || low.contains("请求模型失败")
        || low.contains("http 429")
        || low.contains("http 500")
        || low.contains("http 502")
        || low.contains("http 503")
        || low.contains("http 504")
        || low.contains("http 529")
        || low.contains("overloaded")
        || low.contains("rate limit")
}

fn format_lane_snapshots_for_wrapup(snaps: &[crate::async_lanes::AsyncLaneSnapshot]) -> String {
    if snaps.is_empty() {
        return "无子智能体航道记录。".to_string();
    }
    snaps
        .iter()
        .take(24)
        .map(|s| {
            format!(
                "- `{}` ({}, {}): JEV={} | {}",
                s.lane_id,
                s.agent,
                s.status,
                s.jev_verdict,
                truncate_preview(
                    if s.summary.trim().is_empty() {
                        &s.objective
                    } else {
                        &s.summary
                    },
                    220
                )
                .replace('\n', " ")
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn compose_deterministic_wrapup(
    collected_steps: &[StepStreamItem],
    lane_snaps: &[crate::async_lanes::AsyncLaneSnapshot],
    core_state: &CoreStateBlock,
    touched_assets: &[String],
    was_cancelled: bool,
    reason_banner: Option<&str>,
) -> String {
    let mut lines: Vec<String> = Vec::new();
    if let Some(banner) = reason_banner {
        lines.push(format!("### ⚠️ 本轮自动收口汇总（{banner}）"));
    } else if was_cancelled {
        lines.push(format!(
            "### ⏹ 任务已由用户手动中断（已完整保留 {} 项步骤与 {} 条子智能体航道记录）",
            collected_steps.len(),
            lane_snaps.len()
        ));
    } else {
        lines.push(format!(
            "### 📋 本轮执行进展汇总（已完成 {} 项步骤、{} 条子智能体航道）",
            collected_steps.len(),
            lane_snaps.len()
        ));
    }

    if !core_state.confirmed_anchors.is_empty() {
        lines.push("\n#### 已确认关键发现 / JEV 锚点".to_string());
        for a in &core_state.confirmed_anchors {
            let ev = a
                .evidence_path
                .as_deref()
                .map(|p| format!(" · 证据: `{p}`"))
                .unwrap_or_default();
            lines.push(format!("- **{}**: {}{}", a.title, a.summary, ev));
        }
    }

    if !touched_assets.is_empty() {
        lines.push("\n#### 触达资产（已同步至全局态势图）".to_string());
        for a in touched_assets.iter().take(12) {
            lines.push(format!("- `{a}`"));
        }
    }

    if !lane_snaps.is_empty() {
        lines.push("\n#### 子智能体航道成果".to_string());
        lines.push(format_lane_snapshots_for_wrapup(lane_snaps));
    }

    if !collected_steps.is_empty() {
        lines.push("\n#### 最近关键执行步骤".to_string());
        for st in collected_steps.iter().rev().take(8).rev() {
            let preview = st
                .output_preview
                .as_deref()
                .map(|p| truncate_preview(p, 180).replace('\n', " "))
                .unwrap_or_else(|| st.detail.clone());
            lines.push(format!("- **{}**: {}", st.title, preview));
        }
    }

    if !core_state.dead_ends.is_empty() {
        lines.push("\n#### 已排除路径 / 死胡同".to_string());
        for d in core_state.dead_ends.iter().take(6) {
            lines.push(format!("- {d}"));
        }
    }

    lines.push("\n> 💾 本轮战报、资产与子智能体线索已自动写入会话记忆（`session_report`），可直接继续追问接续推进。".to_string());
    lines.join("\n")
}

/// Loads `ScopeGuard` for a workspace by unifying `scope.md`, `workspace.toml` `target_scope`,
/// and `policy.json` `authorized_scope` / `business_tiers` so users never suffer false-positive
/// SRC blocks when scope was configured via UI settings or policy upload.
pub(crate) fn load_workspace_scope_guard(ws: &Workspace) -> ScopeGuard {
    let scope_raw = fs::read_to_string(ws.scope_md_path()).unwrap_or_default();
    let mut extras: Vec<String> = ws.config().target_scope.clone();
    let pp = ws.policy_json_path();
    if pp.is_file() {
        if let Ok(policy) = ScoringPolicy::load_from_path(&pp) {
            extras.extend(policy.authorized_scope.iter().cloned());
            extras.extend(policy.business_tiers.l0.iter().cloned());
            extras.extend(policy.business_tiers.l1.iter().cloned());
            extras.extend(policy.business_tiers.l2.iter().cloned());
            extras.extend(policy.business_tiers.l3.iter().cloned());
        }
    }
    ScopeGuard::from_markdown_with_extra_rules(&scope_raw, &extras)
}

#[allow(clippy::too_many_arguments)]
fn upsert_asset_with_hierarchy_and_anchor(
    ws: &Workspace,
    g: &GraphStore,
    run_id: &str,
    graph_node_id: &str,
    asset_type: AssetType,
    display_name: &str,
    secondary: Option<&str>,
    explicit_parent_key: Option<&str>,
    status_override: Option<AssetTestStatus>,
    metadata_json: &str,
    relation: AssetAnchorRelation,
    touched_assets: &mut Vec<String>,
) -> anyhow::Result<AssetNodeRecord> {
    let pid = &ws.config().project_slug;
    let scope_guard = if ws.config().project_mode == ProjectMode::Src {
        Some(load_workspace_scope_guard(ws))
    } else {
        None
    };

    let mut parent_id: Option<String> = None;
    if let Some(pk) = explicit_parent_key {
        if let Ok(Some(parent_node)) = g.get_asset_node_by_canonical(pid, pk) {
            parent_id = Some(parent_node.id);
        } else if let Some(site_key) = AssetNormalizer::canonical_key(AssetType::Site, pk, None) {
            if let Ok(Some(parent_node)) = g.get_asset_node_by_canonical(pid, &site_key) {
                parent_id = Some(parent_node.id);
            }
        }
    }

    // Auto-create parent Site hierarchy when an Endpoint URL is uploaded
    if parent_id.is_none() && asset_type == AssetType::Endpoint {
        if let Some(host_url) = extract_origin_from_url_or_host(display_name) {
            if let Some(site_key) = AssetNormalizer::canonical_key(AssetType::Site, &host_url, None) {
                let mut site_node = AssetNodeRecord::new(pid, AssetType::Site, &site_key, &host_url);
                if let Some(ref sg) = scope_guard {
                    if !sg.check_target(ProjectMode::Src, &host_url).is_allowed() {
                        site_node.test_status = AssetTestStatus::OutOfScope;
                    }
                }
                if let Ok(saved_site) = g.upsert_asset_node(&site_node) {
                    parent_id = Some(saved_site.id);
                }
            }
        }
    }

    let ckey = AssetNormalizer::canonical_key(asset_type, display_name, secondary)
        .unwrap_or_else(|| format!("{}:{}", asset_type.as_str(), display_name.trim().to_ascii_lowercase()));
    let mut node = AssetNodeRecord::new(pid, asset_type, &ckey, display_name.trim());
    node.parent_id = parent_id;
    node.metadata_json = if metadata_json.trim().is_empty() {
        "{}".to_string()
    } else {
        metadata_json.to_string()
    };
    if let Some(st) = status_override {
        node.test_status = st;
    } else if relation == AssetAnchorRelation::Tested {
        node.test_status = AssetTestStatus::Tested;
    }
    if let Some(ref sg) = scope_guard {
        if matches!(asset_type, AssetType::RootDomain | AssetType::Subdomain | AssetType::Site | AssetType::Endpoint)
            && !sg.check_target(ProjectMode::Src, display_name).is_allowed()
        {
            node.test_status = AssetTestStatus::OutOfScope;
        }
    }

    let saved = g.upsert_asset_node(&node)?;
    if !graph_node_id.trim().is_empty() {
        let anchor = AssetAnchorRecord::new(&saved.id, run_id, graph_node_id, relation);
        let _ = g.insert_asset_anchor(&anchor);
    }
    if !touched_assets.iter().any(|x| x.eq_ignore_ascii_case(&saved.display_name)) {
        touched_assets.push(saved.display_name.clone());
    }
    Ok(saved)
}

fn extract_origin_from_url_or_host(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if let Ok(parsed) = reqwest::Url::parse(trimmed) {
        if let Some(host) = parsed.host_str() {
            let scheme = parsed.scheme();
            if let Some(port) = parsed.port() {
                return Some(format!("{scheme}://{host}:{port}"));
            }
            return Some(format!("{scheme}://{host}"));
        }
    }
    None
}

fn extract_asset_candidates_from_text(text: &str) -> Vec<(AssetType, String)> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();

    // Non-domain file extensions that must never be mistaken for RootDomain/Subdomain (e.g. `node.js`, `report.pdf`)
    const NON_DOMAIN_FILE_EXTS: &[&str] = &[
        "js", "mjs", "cjs", "ts", "tsx", "jsx", "py", "rb", "go", "rs", "java", "php", "jsp",
        "aspx", "asp", "sh", "bash", "ps1", "bat", "cmd", "json", "jsonl", "yaml", "yml", "toml",
        "xml", "html", "htm", "css", "scss", "md", "txt", "log", "csv", "tsv", "pdf", "doc",
        "docx", "xls", "xlsx", "ppt", "pptx", "png", "jpg", "jpeg", "gif", "svg", "webp", "ico",
        "zip", "tar", "gz", "tgz", "bz2", "xz", "rar", "7z", "exe", "dll", "so", "dylib", "apk",
        "ipa", "jar", "war", "class", "db", "sqlite", "sql", "bak", "tmp", "lock", "map", "wasm",
    ];

    for raw_tok in text.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '"' | '\'' | ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | '`' | '，' | '。' | '、'
            )
    }) {
        let tok = raw_tok.trim_matches(|c: char| matches!(c, '.' | ':' | '!' | '?'));
        if tok.len() < 4 || tok.len() > 240 {
            continue;
        }
        if tok.starts_with("http://") || tok.starts_with("https://") {
            if let Ok(parsed) = reqwest::Url::parse(tok) {
                if let Some(host) = parsed.host_str() {
                    let has_path = parsed.path().len() > 1;
                    let kind = if has_path {
                        AssetType::Endpoint
                    } else {
                        AssetType::Site
                    };
                    let val = tok.split('#').next().unwrap_or(tok).to_string();
                    if seen.insert(val.to_ascii_lowercase()) {
                        out.push((kind, val));
                    }
                    // Extract URL query parameters as `AssetType::Parameter`
                    for (param_k, _) in parsed.query_pairs() {
                        let pk = param_k.trim();
                        if !pk.is_empty() && pk.len() <= 48 {
                            let param_label = format!("{}?{}", parsed.path(), pk);
                            if seen.insert(format!("param:{}", param_label.to_ascii_lowercase())) {
                                out.push((AssetType::Parameter, param_label));
                            }
                        }
                    }
                    let origin = if let Some(port) = parsed.port() {
                        format!("{}://{host}:{port}", parsed.scheme())
                    } else {
                        format!("{}://{host}", parsed.scheme())
                    };
                    if has_path && seen.insert(origin.to_ascii_lowercase()) {
                        out.push((AssetType::Site, origin));
                    }
                }
            }
            continue;
        }
        let cleaned_domain = tok.trim_start_matches("*.");
        if cleaned_domain.contains('.')
            && !cleaned_domain.contains('/')
            && cleaned_domain.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        {
            let parts: Vec<&str> = cleaned_domain.split('.').collect();
            let tld_low = parts.last().map(|s| s.to_ascii_lowercase()).unwrap_or_default();
            if parts.len() >= 2
                && parts.iter().all(|p| !p.is_empty())
                && tld_low.len() >= 2
                && tld_low.bytes().all(|b| b.is_ascii_alphabetic())
                && !NON_DOMAIN_FILE_EXTS.contains(&tld_low.as_str())
            {
                let kind = if parts.len() == 2 {
                    AssetType::RootDomain
                } else {
                    AssetType::Subdomain
                };
                if seen.insert(cleaned_domain.to_ascii_lowercase()) {
                    out.push((kind, cleaned_domain.to_ascii_lowercase()));
                }
            }
        }
    }

    // Extract well-known server / framework / AI-infra fingerprints mentioned in findings & tool hints
    let low = text.to_ascii_lowercase();
    const KNOWN_FINGERPRINTS: &[(&str, &str)] = &[
        ("vllm", "vLLM"),
        ("prometheus", "Prometheus"),
        ("grafana", "Grafana"),
        ("nginx", "Nginx"),
        ("openresty", "OpenResty"),
        ("tengine", "Tengine"),
        ("envoy", "Envoy"),
        ("cloudflare", "Cloudflare"),
        ("spring boot", "Spring Boot"),
        ("springboot", "Spring Boot"),
        ("fastapi", "FastAPI"),
        ("graphql", "GraphQL"),
        ("swagger", "Swagger/OpenAPI"),
        ("openapi", "Swagger/OpenAPI"),
        ("jenkins", "Jenkins"),
        ("kubernetes", "Kubernetes"),
        ("tomcat", "Apache Tomcat"),
        ("redis", "Redis"),
        ("elasticsearch", "Elasticsearch"),
        ("webpack", "Webpack"),
        ("next.js", "Next.js"),
        ("electron", "Electron"),
    ];
    for &(needle, label) in KNOWN_FINGERPRINTS {
        if low.contains(needle) && seen.insert(format!("fp:{}", label.to_ascii_lowercase())) {
            out.push((AssetType::Fingerprint, label.to_string()));
        }
    }

    out
}

#[allow(clippy::too_many_arguments)]
fn sync_hints_to_asset_graph(
    ws: &Workspace,
    g: &GraphStore,
    run_id: &str,
    graph_node_id: &str,
    raw_hints: &[&str],
    relation: AssetAnchorRelation,
    touched_assets: &mut Vec<String>,
) -> Option<String> {
    if ws.is_ctf_project() {
        return None;
    }
    let mut primary_asset_id: Option<String> = None;
    for hint in raw_hints {
        if hint.trim().is_empty() {
            continue;
        }
        for (a_type, val) in extract_asset_candidates_from_text(hint).into_iter().take(6) {
            if let Ok(saved) = upsert_asset_with_hierarchy_and_anchor(
                ws,
                g,
                run_id,
                graph_node_id,
                a_type,
                &val,
                None,
                None,
                None,
                "{}",
                relation,
                touched_assets,
            ) {
                if primary_asset_id.is_none() {
                    primary_asset_id = Some(saved.id);
                }
            }
        }
    }
    primary_asset_id
}

#[allow(clippy::too_many_arguments)]
fn persist_conversation_memory_and_assets(
    state: &DesktopState,
    ws: &Workspace,
    g: &GraphStore,
    run_id: &str,
    target: &str,
    user_prompt: &str,
    core_state: &CoreStateBlock,
    lane_snaps: &[crate::async_lanes::AsyncLaneSnapshot],
    touched_assets: &[String],
    final_content: &str,
    user_interrupted: bool,
) {
    if ws.is_ctf_project() {
        // Strict per-challenge memory isolation: CTF summaries stay in `<topic>/memory/notes.md`
        // and NEVER write project-wide shared memory or asset mirrors.
        if !user_interrupted || !core_state.confirmed_anchors.is_empty() {
            if let Ok(Some(topic_dir)) = ws.local_topic(run_id) {
                let summary_body = truncate_preview(final_content.trim(), 480);
                if !summary_body.is_empty() && !handler_brain::is_user_interrupted_empty_boilerplate(&summary_body) {
                    let notes_path = topic_dir.join("memory").join("notes.md");
                    let _ = fs::create_dir_all(topic_dir.join("memory"));
                    let block = format!(
                        "\n## 阶段小结 ({})\n{}\n",
                        chrono::Utc::now().to_rfc3339(),
                        summary_body
                    );
                    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&notes_path) {
                        use std::io::Write;
                        let _ = f.write_all(block.as_bytes());
                    }
                }
            }
        }
        state.emit_app_event(
            "handler://ctf-board-updated",
            &json!({ "workspace_path": ws.root().display().to_string() }),
        );
        return;
    }

    let pid = &ws.config().project_slug;
    let scope = if ws.config().is_standalone {
        MemoryScope::Agent
    } else {
        MemoryScope::Project
    };

    let mut all_assets: Vec<String> = touched_assets.to_vec();
    if !ws.config().is_standalone {
        if let Ok(nodes) = g.list_asset_nodes(pid) {
            if let Ok(anchors) = g.list_asset_anchors(pid, None) {
                let run_asset_ids: std::collections::HashSet<&str> = anchors
                    .iter()
                    .filter(|a| a.run_id == run_id)
                    .map(|a| a.asset_id.as_str())
                    .collect();
                for n in nodes {
                    if run_asset_ids.contains(n.id.as_str())
                        && !all_assets.iter().any(|x| x.eq_ignore_ascii_case(&n.display_name))
                    {
                        all_assets.push(n.display_name);
                    }
                }
            }
        }
    }
    if all_assets.is_empty() && !user_interrupted && !target.trim().is_empty() {
        all_assets.push(truncate_preview(target.trim(), 120));
    }

    let mut jev_lines: Vec<String> = core_state
        .confirmed_anchors
        .iter()
        .map(|a| {
            let ev = a
                .evidence_path
                .as_deref()
                .map(|p| format!(" (`{p}`)"))
                .unwrap_or_default();
            format!("- **{}**: {}{}", a.title, a.summary, ev)
        })
        .collect();
    if let Ok(nodes) = g.list_nodes(run_id) {
        for n in nodes {
            if matches!(n.node_type, NodeType::Finding | NodeType::Capability) {
                let line = format!(
                    "- [{}|{}] {}: {}",
                    n.node_type.as_str(),
                    n.verdict_status.map(|v| v.as_str()).unwrap_or("recorded"),
                    n.title,
                    truncate_preview(&n.summary, 140)
                );
                if !jev_lines.contains(&line) {
                    jev_lines.push(line);
                }
            }
        }
    }
    let jev_findings_count = jev_lines.len();
    let jev_summary = if jev_lines.is_empty() {
        if user_interrupted {
            String::new()
        } else {
            truncate_preview(final_content.trim(), 360)
        }
    } else {
        jev_lines.into_iter().take(12).collect::<Vec<_>>().join("\n")
    };

    let mut lead_lines: Vec<String> = Vec::new();
    let mut actionable_lessons: Vec<String> = Vec::new();
    for h in core_state.active_hypotheses.iter().take(6) {
        lead_lines.push(format!("- 假设: {h}"));
    }
    for s in lane_snaps.iter().take(8) {
        if !s.summary.trim().is_empty() {
            let line = format!(
                "- 子智能体 `{}` ({}): {}",
                s.agent,
                s.status,
                truncate_preview(&s.summary, 160).replace('\n', " ")
            );
            lead_lines.push(line.clone());
            actionable_lessons.push(line);
        }
    }
    for d in core_state.dead_ends.iter().take(4) {
        lead_lines.push(format!("- 已排除: {d}"));
        actionable_lessons.push(format!("已排除路径: {d}"));
    }
    let open_leads = lead_lines.join("\n");

    let run_title = g
        .get_run(run_id)
        .ok()
        .and_then(|r| {
            r.title
                .filter(|t| !t.trim().is_empty())
                .or_else(|| {
                    if !r.goal.trim().is_empty() {
                        Some(truncate_preview(&r.goal, 48))
                    } else {
                        None
                    }
                })
        })
        .unwrap_or_else(|| truncate_preview(user_prompt, 48));

    let business_name = ws.config().effective_display_name().to_string();
    let report_input = SessionReportInput {
        scope: Some(scope),
        project_id: pid.to_string(),
        workspace_root: ws.root().to_path_buf(),
        run_id: run_id.to_string(),
        business_name,
        target: if target.trim().is_empty() {
            pid.to_string()
        } else {
            target.trim().to_string()
        },
        raw_title: run_title,
        touched_assets: all_assets,
        jev_findings_count,
        jev_summary,
        actionable_lessons,
        open_leads,
        how_to_apply: "后续围绕同项目或同目标继续排查时，优先复用本轮已确认资产与规避已排除死胡同。".to_string(),
        user_interrupted,
    };

    if let Ok(Some((rec, _))) = state.shared_memory.write_session_report_gated(&report_input) {
        state.emit_app_event(
            "handler://memory-updated",
            &json!({
                "project_id": pid,
                "slug": rec.slug,
                "kind": rec.kind.as_str(),
                "scope": rec.scope.as_str(),
            }),
        );
    }

    if !ws.config().is_standalone {
        state.schedule_refresh_asset_mirrors(ws.root().to_path_buf());
    }
}

/// Inspects the latest tool outputs in the current turn to detect when reconnaissance or a `SURFACE`
/// discovery exposes `>= 2` distinct high-value API/admin/RPC/service endpoints suitable for Speculative Fan-Out.
fn extract_multi_surface_candidates_from_recent_messages(messages: &[Value]) -> Vec<String> {
    let mut found = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let high_value_prefixes = [
        "/api/",
        "/graphql",
        "/admin",
        "/rpc",
        "/daemon",
        "/internal",
        "/debug",
        "/metrics",
        "/oauth",
        "/auth",
        "/upload",
        "/download",
        "/webhook",
        "/v1/",
        "/v2/",
    ];
    for msg in messages.iter().rev().take(4) {
        if msg.get("role").and_then(|v| v.as_str()) != Some("tool") {
            continue;
        }
        let content = msg.get("content").and_then(|v| v.as_str()).unwrap_or("");
        for raw_tok in content.split(|c: char| {
            c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | '`')
        }) {
            let tok = raw_tok.trim();
            if tok.len() < 4 || tok.len() > 96 || !tok.starts_with('/') {
                continue;
            }
            if tok.contains("//") || tok.contains("..") {
                continue;
            }
            let low = tok.to_ascii_lowercase();
            if high_value_prefixes.iter().any(|p| low.starts_with(p)) {
                let norm = low.split('?').next().unwrap_or(&low).trim_end_matches('/').to_string();
                if norm.len() >= 4 && seen.insert(norm.clone()) {
                    found.push(norm);
                    if found.len() >= 6 {
                        return found;
                    }
                }
            }
        }
    }
    found
}
