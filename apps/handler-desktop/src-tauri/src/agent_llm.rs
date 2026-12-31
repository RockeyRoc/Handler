//! Desktop LLM Target Resolution & Streaming SSE/JSON Transport (extracted from monolithic agent.rs in v0.9.1).

use std::time::{Duration, Instant};

use handler_core::{is_loopback_url, GlobalConfig, ReasoningEffort};
use handler_gateway::resolve_secret_ref;
use handler_llm::split_think_and_content;
use handler_swarm::TaskStreamEvent;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::agent_tools::{flatten_multimodal_images_in_payload, truncate_preview};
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



#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct LlmTokenUsage {
    pub(crate) prompt_tokens: usize,
    pub(crate) completion_tokens: usize,
    pub(crate) total_tokens: usize,
    pub(crate) cache_read_tokens: usize,
    pub(crate) cache_write_tokens: usize,
    pub(crate) reasoning_tokens: usize,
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
    let cache_read_tokens = u
        .pointer("/prompt_tokens_details/cached_tokens")
        .or_else(|| u.get("cache_read_input_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let cache_write_tokens = u
        .get("cache_creation_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let reasoning_tokens = u
        .pointer("/completion_tokens_details/reasoning_tokens")
        .or_else(|| u.get("reasoning_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    Some(LlmTokenUsage {
        prompt_tokens,
        completion_tokens,
        total_tokens,
        cache_read_tokens,
        cache_write_tokens,
        reasoning_tokens,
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
        if !run_id.trim().is_empty() {
            // Codex pattern: stable session-scoped `prompt_cache_key` pins server-side KV-Cache routing
            payload_val["prompt_cache_key"] = json!(format!("handler:{}", run_id.trim()));
        }
        if attempt == 1 {
            payload_val["max_tokens"] = json!(16384);
        }

        let mut sess_opt = masker_opt.as_ref().map(|m| m.new_session());
        if let Some(ref mut sess) = sess_opt {
            sess.mask_json_value(&mut payload_val);
        }

        let mut req = http.post(&url).json(&payload_val);
        if !run_id.trim().is_empty() {
            req = req.header("x-session-id", run_id.trim());
        }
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

