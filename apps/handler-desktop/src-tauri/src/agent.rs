//! Handler v0.9.1 Single-Core Desktop Agent Bridge (`< 650 lines`).
//!
//! Replaces the legacy 12,270-line monolithic loop by wiring Desktop directly onto the
//! authoritative v0.9.1 foundation crates:
//! - `handler-prompt`   (Single-stack Claude 6-layer Prompt Runtime + `HANDLER_DUMP_PROMPTS`)
//! - `handler-protocol` (`ProtocolSessionStore` Thread/Turn/Item audit trail)
//! - `handler-policy`   (`PolicyEngine` fail-closed admission, ceiling & hooks)
//! - `handler-tools`    (`ExtensionCatalog` on-demand `find_skill` / `load_skill` — zero SkillRouter)
//! - `handler-exec`     (`probe_platform_isolation` honest isolation telemetry)
//! - `handler-memory`   (`BlobExternalizer` + `ContextCompactor` 3-strike circuit breaker)
//! - `handler-store`    (`TokenUsageStore` `token_usage_ledger` real usage accounting)
//! - `handler-swarm`    (`AsyncLaneManager` unlocked to `1..=100` concurrent subagents)

use std::sync::Arc;
use std::time::Instant;

use handler_core::{
    AssetAnchorRelation, ChatMessageRecord, ContextBudget, CoreStateBlock, ExecutionMode,
    GraphNode, NodeType, ProjectMode, ReasoningEffort, RunStatus, SessionMessageRecord, Workspace,
};
use handler_exec::probe_platform_isolation;
use handler_memory::{BlobExternalizer, CompactionBudgetConfig, ContextCompactor};
use handler_policy::{HookRegistry, PermissionCeiling, PolicyDecisionKind, PolicyEngine};
use handler_prompt::{
    maybe_dump_prompt, DynamicLayerInput, EffectivePromptRequest, SessionPromptCache,
    SystemContext, UserContext,
};
use handler_protocol::{ProtocolSessionStore, ThreadItemPayload};
use handler_store::{GraphStore, TokenUsageStore};
use handler_swarm::orchestrator::MAX_SUBAGENT_CONCURRENCY;
use handler_swarm::{StepStreamItem, SwarmEvent, TaskStreamEvent};
use handler_tools::ExtensionCatalog;
use serde_json::{json, Value};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::agent_modes::{master_worker_extra_tools_for_state, swarm_extra_tools_for_state};
use crate::async_lanes::{async_lane_extra_tools_for_state, AsyncLaneManager};
use crate::state::{DesktopState, LaunchTaskRequest};

// Re-export modular LLM transport & Desktop tool adapters for internal callers (`agent_modes`, `commands`, `lib.rs` tests).
pub use crate::agent_llm::{
    resolve_llm_target, resolve_soldier_llm_target, resolve_subagent_llm_target, ResolvedLlmTarget,
};
pub(crate) use crate::agent_llm::{
    build_chat_completions_payload, call_openai_compat_stream, is_transient_stream_error,
    parse_non_stream_response, parse_sse_text_buffer, LlmTokenUsage, ParsedToolCall,
    StreamTurnOutput,
};
pub(crate) use crate::agent_tools::{
    apply_pentest_honeypot_shield_on_output, auto_phase_narration, build_agent_system_prompt,
    build_compact_skill_catalog_summary, build_pending_step_item, build_policy_input,
    build_runtime_tools_schema, build_runtime_tools_schema_for_session, build_truthful_context_usage,
    build_vision_image_parts, classify_policy_action, compact_live_messages_in_place,
    compact_runtime_tools_schema, compose_deterministic_wrapup, denied_step_item,
    denoise_tool_output, dispatch_subagent_delegation_tool, enforce_unified_policy_and_scope_gate,
    estimate_messages_tokens, execute_agent_tool, extract_asset_candidates_from_text,
    extract_xml_tool_calls, format_step_title, inject_runtime_feature_hints, is_image_attachment,
    is_known_ctf_environment_host, is_path_inside_workspace, is_transient_llm_error,
    load_claude_memory_index, load_dynamic_src_frontier, load_pentest_scope_redlines,
    load_workspace_scope_guard, microcompact_tool_messages, normalize_tool_call_name,
    openai_tools_schema, partition_tool_call_batches, persist_conversation_memory_and_assets,
    record_desktop_usage_to_ledger, record_tool_execution_telemetry, shell_step_kind,
    sync_hints_to_asset_graph, truncate_preview, upsert_asset_with_hierarchy_and_anchor,
    EfficiencyGuardState,
};

/// Unified single-core Desktop agent turn entry point (`design-v0-9-1.md` M1, M2, M4, M6, M7, M8).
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
    let raw_host = req.host_env.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(ToString::to_string)
        .or_else(|| ws.config().default_host.clone())
        .unwrap_or_else(|| if !default_global_host.trim().is_empty() { default_global_host } else { "host_local".to_string() });
    let host_env = if raw_host.eq_ignore_ascii_case("local") { "host_local".to_string() } else { raw_host };

    let ctx_budget = req
        .context_budget
        .as_deref()
        .and_then(ContextBudget::parse_context_tokens)
        .unwrap_or(131_072);

    // 1. Initialize v0.9.1 single-core foundation handles
    let protocol_store = ProtocolSessionStore::new();
    let policy_engine = PolicyEngine::new(HookRegistry::new());
    let _ = protocol_store.start_thread(
        ws.config().project_slug.clone(),
        Some(run_id.to_string()),
        ws.root().to_string_lossy().to_string(),
        policy_engine.current_revision(),
        PermissionCeiling::ScopedNetworkExec,
        true,
        None,
        "v0.9.1",
    );
    let isolation = probe_platform_isolation();
    let mut prompt_cache = SessionPromptCache::new();
    let mut compactor = ContextCompactor::new(CompactionBudgetConfig::legacy_baseline_preset());
    let mut ext_catalog = ExtensionCatalog::new(state.collect_skill_dirs());
    let blob_externalizer = BlobExternalizer::new(&ws.task_work_dir(run_id)).ok();
    let http_client = state.shared_http.clone();

    let attached_xml = handler_core::format_attached_files_xml(&req.attachments);
    let effective_user_turn = if attached_xml.is_empty() {
        trimmed_prompt.to_string()
    } else {
        format!("{trimmed_prompt}\n\n{attached_xml}")
    };

    // 2. Persist user turn & load session history
    let mut user_msg = ChatMessageRecord::new(run_id, "user", trimmed_prompt);
    if !req.attachments.is_empty() {
        user_msg.attachments_json = serde_json::to_string(&req.attachments).ok();
    }
    let user_sess = SessionMessageRecord::new(run_id, "user", &effective_user_turn);
    let mut auto_titled_this_turn: Option<String> = None;
    let (session_history, latest_anchor, mut core_state, milestone_id) = {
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

        let mut block = g
            .get_core_state_block(run_id)?
            .unwrap_or_else(|| CoreStateBlock::new(run_id, &req.target));
        if block.target.trim().is_empty() && !req.target.trim().is_empty() {
            block.target = req.target.trim().to_string();
        }
        g.upsert_core_state_block(&block)?;

        if let Ok(usage) = g.estimate_run_context_usage(run_id, ctx_budget) {
            if usage.usage_ratio >= 0.85 {
                let _ = g.compact_run_context(run_id, ctx_budget, 2);
                prompt_cache.clear();
            }
        }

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
                let n = GraphNode::new(run_id, NodeType::Hypothesis, &title, trimmed_prompt);
                let nid = n.id.clone();
                let _ = g.insert_node(&n);
                nid
            });

        let sess = g.list_session_messages(run_id, false).unwrap_or_default();
        let anchor = g
            .list_compaction_anchors(run_id)
            .ok()
            .and_then(|mut v| v.pop());
        (sess, anchor, block, root_hyp_id)
    };

    if let Some(title) = auto_titled_this_turn {
        on_stream_event(TaskStreamEvent::narration(
            run_id,
            format!("会话标题已自动命名为：{title}"),
        ));
    }

    // 3. Resolve LLM target & assemble single-stack Claude 6-layer system prompt (zero dual profiles!)
    let target = resolve_llm_target(state, &cfg, req, effort).map_err(|e| anyhow::anyhow!("{e}"))?;
    let wsl_distro = cfg.shell.wsl_distro.clone();
    let mounted_mcps = state.list_mounted_session_mcps(run_id);

    let mut tools_schema = if exec_mode == ExecutionMode::Fast {
        Vec::new()
    } else {
        let mut base = build_runtime_tools_schema_for_session(state, &mounted_mcps);
        if exec_mode == ExecutionMode::MasterWorker {
            base.extend(master_worker_extra_tools_for_state(state));
            base.extend(async_lane_extra_tools_for_state(state, exec_mode));
        } else if exec_mode == ExecutionMode::Swarm {
            base.extend(swarm_extra_tools_for_state(state));
            base.extend(async_lane_extra_tools_for_state(state, exec_mode));
        }
        compact_runtime_tools_schema(&mut base, ws.config().project_mode);
        base
    };

    let tool_names: Vec<String> = tools_schema
        .iter()
        .filter_map(|t| t.pointer("/function/name").and_then(Value::as_str))
        .map(ToString::to_string)
        .collect();

    let role_prompt_body = build_agent_system_prompt(
        state,
        ws,
        &host_env,
        &wsl_distro,
        exec_mode,
        &core_state,
        req.goal_auto_active,
        &req.goal,
        false,
    );

    let assembled_prompt = prompt_cache.assemble_turn(EffectivePromptRequest {
        agent_definition_prompt: Some(role_prompt_body),
        enabled_tools: tool_names,
        dynamic: DynamicLayerInput {
            host_label: host_env.clone(),
            work_dir: ws.task_work_dir(run_id).display().to_string(),
            isolation_level: format!("{:?}", isolation.isolation_level),
            policy_redlines: load_pentest_scope_redlines(ws),
            memory_index: load_claude_memory_index(ws),
            language_preference: None,
            mcp_instructions: if mounted_mcps.is_empty() {
                None
            } else {
                Some(format!("Mounted MCP servers: {}", mounted_mcps.join(", ")))
            },
            docker_workbench_summary: None,
        },
        user_context: UserContext {
            agents_md_instructions: Vec::new(),
            current_date: chrono::Utc::now().format("%Y-%m-%d").to_string(),
        },
        system_context: SystemContext {
            git_status_snapshot: None,
            workspace_mode: Some(ws.config().project_mode.as_str().to_string()),
            src_coverage_frontier: load_dynamic_src_frontier(state, ws),
        },
        ..Default::default()
    });

    // 4. Construct messages array (clean cache-boundary split — never leaks literal boundary sentinel!)
    let (static_sys, dynamic_sys) = assembled_prompt.split_for_cache_control();
    let sys_content = if dynamic_sys.trim().is_empty() {
        static_sys.to_string()
    } else {
        format!("{static_sys}\n\n{dynamic_sys}")
    };
    let mut messages: Vec<Value> = vec![json!({
        "role": "system",
        "content": sys_content,
    })];

    if let Some(anchor) = latest_anchor {
        if !anchor.anchor_markdown.trim().is_empty() {
            messages.push(json!({
                "role": "system",
                "content": format!("<compaction-summary>\n{}\n</compaction-summary>", anchor.anchor_markdown),
            }));
        }
    }

    // Epoch-anchored history (never slides by 2 every turn after 28 msgs — preserves KV-Cache prefix!)
    let keep_from = session_history.len().saturating_sub(80);
    for rec in &session_history[keep_from..] {
        if rec.content.trim().is_empty() {
            continue;
        }
        let role = match rec.role.as_str() {
            "assistant" => "assistant",
            "system" => "system",
            _ => "user",
        };
        messages.push(json!({ "role": role, "content": rec.content }));
    }

    // Explicit exact `/<slug>` loading ONLY when user explicitly invokes a known skill slug
    for explicit_slug in handler_core::extract_slash_skill_tokens(trimmed_prompt) {
        if let Ok(skill_body) = ext_catalog.load_skill(
            &explicit_slug,
            PermissionCeiling::ScopedNetworkExec,
            PermissionCeiling::ReadOnly,
        ) {
            messages.push(json!({
                "role": "user",
                "content": format!("<loaded-skill slug=\"{explicit_slug}\">\n{skill_body}\n</loaded-skill>"),
            }));
        }
    }

    // Attach images on the latest user message if any image attachments exist
    let image_parts = build_vision_image_parts(ws, &req.attachments);
    if !image_parts.is_empty() {
        if let Some(last) = messages.last_mut() {
            if last.get("role").and_then(Value::as_str) == Some("user") {
                let text = last
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or(trimmed_prompt)
                    .to_string();
                let mut parts = vec![json!({ "type": "text", "text": text })];
                parts.extend(image_parts);
                last["content"] = Value::Array(parts);
            }
        }
    }

    // Layer 6 observability: dump prompt payload if `HANDLER_DUMP_PROMPTS=1`
    let _ = maybe_dump_prompt(
        &state.handler_home(),
        false,
        run_id,
        0,
        &target.model,
        &assembled_prompt,
        messages.clone(),
        tools_schema.clone(),
    );

    // 5. Unlock subagent concurrency to 1..=100 (M7 §8.3 — zero 3/8 hard cap!)
    let lane_concurrency = if matches!(exec_mode, ExecutionMode::Solo | ExecutionMode::Fast) {
        1
    } else {
        state
            .general_settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .max_concurrency
            .clamp(1, MAX_SUBAGENT_CONCURRENCY)
    };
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

    // Seed target assets passively for non-CTF projects
    let mut touched_assets: Vec<String> = Vec::new();
    if ws.config().project_mode != ProjectMode::Ctf && !req.target.trim().is_empty() {
        let candidates = extract_asset_candidates_from_text(&req.target);
        if !candidates.is_empty() {
            let g = store.lock().await;
            for (atype, aval) in candidates {
                let _ = upsert_asset_with_hierarchy_and_anchor(
                    ws,
                    &g,
                    run_id,
                    &milestone_id,
                    atype,
                    &aval,
                    None,
                    None,
                    None,
                    "{\"source\":\"launch_target\"}",
                    AssetAnchorRelation::Discovered,
                    &mut touched_assets,
                );
            }
            state.schedule_refresh_asset_mirrors(ws.root().to_path_buf());
        }
    }

    // 6. Unified ReAct loop backed by PolicyEngine, TokenUsageStore, BlobExternalizer & Auto-Compact
    let max_iters: usize = match exec_mode {
        ExecutionMode::Fast => 4,
        ExecutionMode::Solo => 24,
        ExecutionMode::MasterWorker | ExecutionMode::Swarm => 40,
    };
    let mut collected_steps: Vec<StepStreamItem> = Vec::new();
    let mut timeline_entries: Vec<Value> = Vec::new();
    let mut all_thinking = String::new();
    let mut final_answer = String::new();
    let mut cumulative_tokens: usize = 0;
    let mut live_folded_count: usize = 0;
    let mut live_compaction_count: usize = 0;

    for iter in 0..max_iters {
        if cancel.is_cancelled() {
            break;
        }

        // Check mid-turn user injections
        let injected = state.drain_injected_user_messages(run_id);
        for item in injected {
            if !item.content.trim().is_empty() {
                messages.push(json!({ "role": "user", "content": item.content }));
            }
        }

        // Cache-Safe Epoch Microcompact (Claude + Codex pattern): keep prefix strictly append-only
        // during normal turns for 85%-95%+ KV-Cache hits; only trigger epoch pruning when context >= 45% budget.
        let est_tokens = estimate_messages_tokens(&messages);
        if est_tokens as f64 >= (ctx_budget as f64) * 0.45 {
            let (mc_cnt, _) = microcompact_tool_messages(&mut messages, 4, 1200);
            live_folded_count += mc_cnt;
        }

        // Tier-2 Check context budget & compact with 3-strike circuit breaker
        let est_tokens = estimate_messages_tokens(&messages);
        if est_tokens as f64 >= (ctx_budget as f64) * 0.85 && !compactor.breaker.is_tripped() {
            let before = est_tokens;
            let lane_snaps = lane_manager.snapshot_lanes(None);
            let folded = compact_live_messages_in_place(
                &mut messages,
                &core_state,
                &touched_assets,
                &lane_snaps,
                &collected_steps,
                8,
            );
            if folded > 0 {
                live_folded_count += folded;
                live_compaction_count += 1;
                let after = estimate_messages_tokens(&messages);
                prompt_cache.clear();
                on_stream_event(TaskStreamEvent::narration(
                    run_id,
                    format!("上下文已自动压缩（约 {before} -> {after} tokens）。"),
                ));
            } else {
                compactor.breaker.record_failure();
            }
        }

        let tools_opt = if tools_schema.is_empty() {
            None
        } else {
            Some(tools_schema.as_slice())
        };

        let turn_out = match call_openai_compat_stream(
            &http_client,
            &target,
            &messages,
            tools_opt,
            None,
            run_id,
            task_started,
            cancel,
            on_stream_event,
        )
        .await
        {
            Ok(out) => out,
            Err(err) => {
                if final_answer.is_empty() {
                    final_answer = format!("模型调用失败：{err}");
                }
                break;
            }
        };

        // Record real LLM token usage into M8 `token_usage_ledger`
        if let Some(usage) = turn_out.usage {
            let _ledger_type_anchor: fn(&std::path::Path) -> _ = TokenUsageStore::open;
            cumulative_tokens += usage.total_tokens;
            record_desktop_usage_to_ledger(ws, run_id, None, "main_turn", &target, usage);
            let ctx_usage = build_truthful_context_usage(
                run_id, ctx_budget, &messages, Some(usage.prompt_tokens),
                cumulative_tokens, live_folded_count, live_compaction_count, None,
            );
            state.emit_app_event("handler://context-updated", &ctx_usage);
        }

        if !turn_out.thinking.trim().is_empty() {
            if !all_thinking.is_empty() {
                all_thinking.push('\n');
            }
            all_thinking.push_str(turn_out.thinking.trim());
        }

        if turn_out.tool_calls.is_empty() {
            final_answer = turn_out.content;
            if !final_answer.trim().is_empty() {
                timeline_entries.push(json!({
                    "kind": "text",
                    "content": final_answer,
                }));
            }
            break;
        }

        // Emit concise single-line narration if assistant produced prose before tools
        if !turn_out.content.trim().is_empty() {
            timeline_entries.push(json!({
                "kind": "text",
                "content": turn_out.content,
            }));
        }

        let tc_json: Vec<Value> = turn_out
            .tool_calls
            .iter()
            .map(|c| {
                json!({
                    "id": c.id,
                    "type": "function",
                    "function": { "name": c.name, "arguments": c.arguments_json }
                })
            })
            .collect();
        messages.push(json!({
            "role": "assistant",
            "content": if turn_out.content.is_empty() { Value::Null } else { Value::String(turn_out.content.clone()) },
            "tool_calls": tc_json,
        }));

        let group_id = format!("grp_{iter}_{}", &uuid::Uuid::new_v4().simple().to_string()[..6]);
        let group_label = auto_phase_narration(&turn_out.tool_calls);
        let mut group_items: Vec<StepStreamItem> = turn_out
            .tool_calls
            .iter()
            .map(build_pending_step_item)
            .collect();
        on_stream_event(TaskStreamEvent::step_group_updated(
            run_id,
            group_id.clone(),
            group_label.clone(),
            group_items.clone(),
        ));

        // Claude `partitionToolCalls` + Codex parallel read-only batch execution (up to 10x wall-clock speedup)
        let batches = partition_tool_call_batches(&turn_out.tool_calls);
        let mut results_by_idx: Vec<Option<(String, String, StepStreamItem)>> =
            vec![None; turn_out.tool_calls.len()];

        for (is_concurrent_batch, indices) in batches {
            if cancel.is_cancelled() {
                break;
            }
            if is_concurrent_batch && indices.len() > 1 {
                let mut join_set = tokio::task::JoinSet::new();
                for idx in indices {
                    let call = turn_out.tool_calls[idx].clone();
                    let norm_name = normalize_tool_call_name(&call.name);
                    let args: Value =
                        serde_json::from_str(&call.arguments_json).unwrap_or_else(|_| json!({}));
                    let pol_in = build_policy_input(run_id, iter, &call.id, &norm_name, &args, &req.target, ws, &policy_engine);
                    let decision = policy_engine.evaluate(pol_in, cancel).await;
                    let gate_res = enforce_unified_policy_and_scope_gate(state, ws, run_id, &norm_name, &args, &decision).await;
                    let st_c = state.clone();
                    let ws_c = ws.clone();
                    let cfg_c = cfg.clone();
                    let host_c = host_env.clone();
                    let rid_c = run_id.to_string();
                    let lm_c = lane_manager.clone();
                    join_set.spawn(async move {
                        let (raw_out, step_item) = if let Err(err_msg) = gate_res {
                            (err_msg.clone(), denied_step_item(&call.id, &norm_name, &args, &err_msg))
                        } else if norm_name == "list_agents" {
                            let snap = lm_c.list_agents_primitive();
                            let pretty = serde_json::to_string_pretty(&snap).unwrap_or_else(|_| snap.to_string());
                            let item = StepStreamItem {
                                id: call.id.clone(),
                                kind: "subagent:list".to_string(),
                                title: "查询子智能体列表".to_string(),
                                detail: "parallel 0ms".to_string(),
                                status: Some("done".to_string()),
                                output_preview: Some(truncate_preview(&pretty, 1400)),
                                exit_code: Some(0),
                                verdict_status: None,
                                evidence_path: None,
                                elapsed_ms: Some(0),
                            };
                            (pretty, item)
                        } else {
                            let mut noop = |_: SwarmEvent| {};
                            execute_agent_tool(&st_c, &ws_c, &rid_c, &cfg_c, &host_c, &call, &mut noop).await
                        };
                        record_tool_execution_telemetry(&ws_c, &rid_c, &host_c, &norm_name, &args, &step_item, &raw_out);
                        (idx, norm_name, raw_out, step_item)
                    });
                }
                while let Some(res) = join_set.join_next().await {
                    if let Ok((idx, norm_name, raw_out, step_item)) = res {
                        results_by_idx[idx] = Some((norm_name, raw_out, step_item));
                    }
                }
            } else {
                for idx in indices {
                    if cancel.is_cancelled() {
                        break;
                    }
                    let call = &turn_out.tool_calls[idx];
                    let norm_name = normalize_tool_call_name(&call.name);
                    let args: Value =
                        serde_json::from_str(&call.arguments_json).unwrap_or_else(|_| json!({}));
                    let pol_in = build_policy_input(run_id, iter, &call.id, &norm_name, &args, &req.target, ws, &policy_engine);
                    let decision = policy_engine.evaluate(pol_in, cancel).await;
                    let gate_res = enforce_unified_policy_and_scope_gate(state, ws, run_id, &norm_name, &args, &decision).await;
                    let (raw_out, step_item) = if let Err(err_msg) = gate_res {
                        (err_msg.clone(), denied_step_item(&call.id, &norm_name, &args, &err_msg))
                    } else if let Some((summary, item, sub_steps)) = dispatch_subagent_delegation_tool(
                        state, ws, store, run_id, &cfg, &target, &host_env, &mut core_state,
                        &milestone_id, &mut touched_assets, &lane_manager, &norm_name, call, &args,
                        trimmed_prompt, exec_mode == ExecutionMode::Swarm, cancel, task_started,
                        on_swarm_event, on_stream_event,
                    )
                    .await
                    {
                        collected_steps.extend(sub_steps);
                        (summary, item)
                    } else {
                        execute_agent_tool(state, ws, run_id, &cfg, &host_env, call, on_swarm_event).await
                    };
                    record_tool_execution_telemetry(ws, run_id, &host_env, &norm_name, &args, &step_item, &raw_out);
                    results_by_idx[idx] = Some((norm_name, raw_out, step_item));
                }
            }
        }

        for (idx, slot) in results_by_idx.into_iter().enumerate() {
            let Some((norm_name, raw_out_orig, step_item)) = slot else {
                continue;
            };
            let call = &turn_out.tool_calls[idx];
            let call_args: Value = serde_json::from_str(&call.arguments_json).unwrap_or_else(|_| json!({}));
            let shielded_out = apply_pentest_honeypot_shield_on_output(state, ws, run_id, &norm_name, &call_args, &raw_out_orig);
            let raw_out = denoise_tool_output(&shielded_out);

            // Externalize oversized tool outputs (>20KB) atomically to `blobs/<sha256>`
            let bounded_out = if raw_out.len() >= 20_000 {
                if let Some(ref ext) = blob_externalizer {
                    if let Ok(Some(ptr)) = ext.externalize_if_large(&raw_out, step_item.exit_code, 20_000) {
                        format!(
                            "{}\n\n[blob_pointer: {} ({} bytes)]",
                            raw_out.chars().take(12_000).collect::<String>(),
                            ptr.rel_path,
                            ptr.byte_len
                        )
                    } else {
                        raw_out
                    }
                } else {
                    raw_out
                }
            } else {
                raw_out
            };

            let _ = protocol_store.append_item(
                run_id,
                "active",
                ThreadItemPayload::CommandExecution {
                    tool_call_id: call.id.clone(),
                    attempt_id: format!("{}:1", call.id),
                    argv: vec![step_item.title.clone()],
                    exit_code: step_item.exit_code,
                    status: step_item.status.clone().unwrap_or_else(|| "done".into()),
                    raw_output_hash: handler_core::sha256_hex(bounded_out.as_bytes()),
                    blob_ref: None,
                },
                step_item.status.clone().unwrap_or_else(|| "done".into()),
            );

            if idx < group_items.len() {
                group_items[idx] = step_item.clone();
            }
            collected_steps.push(step_item);

            let mut tool_msg_body = bounded_out;
            if let Some(hint) = inject_runtime_feature_hints(&norm_name, &tool_msg_body) {
                tool_msg_body.push_str("\n\n");
                tool_msg_body.push_str(&hint);
            }
            messages.push(json!({
                "role": "tool",
                "tool_call_id": call.id,
                "content": tool_msg_body,
            }));
        }
        on_stream_event(TaskStreamEvent::step_group_updated(
            run_id,
            group_id.clone(),
            group_label.clone(),
            group_items.clone(),
        ));

        timeline_entries.push(json!({
            "kind": "step_group",
            "group_id": group_id,
            "label": group_label,
            "items": group_items,
        }));

        // Refresh tools schema if `/mcp` or `mcp_discover_tools` mounted new servers mid-turn
        let latest_mcps = state.list_mounted_session_mcps(run_id);
        if latest_mcps.len() != mounted_mcps.len() && exec_mode != ExecutionMode::Fast {
            tools_schema = build_runtime_tools_schema_for_session(state, &latest_mcps);
            if exec_mode == ExecutionMode::MasterWorker {
                tools_schema.extend(master_worker_extra_tools_for_state(state));
                tools_schema.extend(async_lane_extra_tools_for_state(state, exec_mode));
            } else if exec_mode == ExecutionMode::Swarm {
                tools_schema.extend(swarm_extra_tools_for_state(state));
                tools_schema.extend(async_lane_extra_tools_for_state(state, exec_mode));
            }
            compact_runtime_tools_schema(&mut tools_schema, ws.config().project_mode);
        }

        // Claude-style final synthesis on last iteration instead of dumping raw deterministic step list
        if iter + 1 == max_iters && final_answer.is_empty() && !cancel.is_cancelled() {
            messages.push(json!({
                "role": "user",
                "content": "请基于以上已获取的真实证据，直接给出结构化、清晰简洁的最终结论与下一步建议（不再调用工具）。"
            }));
            if let Ok(synth) = call_openai_compat_stream(
                &http_client, &target, &messages, None, None, run_id, task_started, cancel, on_stream_event,
            ).await {
                if !synth.content.trim().is_empty() {
                    final_answer = synth.content;
                    timeline_entries.push(json!({ "kind": "text", "content": final_answer }));
                }
            }
        }
    }

    // 7. Persist assistant response, structured timeline, memory & asset updates
    let lane_snaps = lane_manager.snapshot_lanes(None);
    if final_answer.trim().is_empty() {
        final_answer = if cancel.is_cancelled() {
            "任务已按用户请求中止。".to_string()
        } else {
            let wrapup = compose_deterministic_wrapup(&collected_steps, &lane_snaps, &core_state, &touched_assets, false, None);
            on_stream_event(TaskStreamEvent::content_delta(run_id, wrapup.clone()));
            wrapup
        };
    }

    let elapsed_ms = task_started.elapsed().as_millis() as u64;
    let mut assistant_msg = ChatMessageRecord::new(run_id, "assistant", &final_answer);
    if !all_thinking.trim().is_empty() {
        assistant_msg.thinking = Some(all_thinking);
    }
    if !timeline_entries.is_empty() {
        assistant_msg.steps_json = serde_json::to_string(&json!({ "version": 2, "elapsed_ms": elapsed_ms, "entries": timeline_entries })).ok();
    } else if !collected_steps.is_empty() {
        assistant_msg.steps_json = serde_json::to_string(&collected_steps).ok();
    }
    assistant_msg.model_used = Some(target.model.clone());
    assistant_msg.elapsed_ms = Some(elapsed_ms);

    {
        let g = store.lock().await;
        let _ = g.insert_chat_message(&assistant_msg);
        let _ = g.append_session_message(&SessionMessageRecord::new(run_id, "assistant", &final_answer));
        core_state.updated_at = chrono::Utc::now().to_rfc3339();
        let _ = g.upsert_core_state_block(&core_state);
        let _ = g.update_run_status(run_id, if cancel.is_cancelled() { RunStatus::Aborted } else { RunStatus::Completed });
        persist_conversation_memory_and_assets(
            state, ws, &g, run_id, &req.target, trimmed_prompt, &core_state,
            &lane_snaps, &touched_assets, &final_answer, cancel.is_cancelled(),
        );
    }

    Ok(())
}
