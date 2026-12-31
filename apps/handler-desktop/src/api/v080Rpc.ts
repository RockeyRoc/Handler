import { invoke } from "@tauri-apps/api/core";

export interface V080Config {
  worker_count: number;
  concurrency_limit_enabled?: boolean;
  backpressure_enabled?: boolean;
  proxy_compat_path: boolean;
  proxy_enabled: boolean;
  turbo_mode: boolean;
  sensitive_redline_enabled: boolean;
  dump_prompts_enabled?: boolean;
  external_kb_paths: string[];
  revision: number;
}

export interface AgentCatalogItemDto {
  slug: string;
  display_name: string;
  icon_id: string;
  accent_color: string;
  summary: string;
  group: "core_orchestration" | "specialist_preset" | "custom" | string;
  is_builtin: boolean;
  is_modified: boolean;
  bound_model?: string | null;
  mcp_servers: string[];
  preloaded_skills: string[];
  allowed_tools: string[];
  prompt_bytes: number;
  current_version: number;
}

export interface ModelUsageRowDto {
  provider: string;
  model: string;
  calls: number;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  cache_write_tokens?: number;
  cache_hit_pct?: number;
  total_tokens: number;
  estimated_cost_usd: number;
}

export interface RunUsageRowDto {
  run_id: string;
  project_id: string;
  calls: number;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  total_tokens: number;
  cache_hit_pct: number;
  subagent_count: number;
  last_at: string;
}

export interface DailyUsagePointDto {
  day: string;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  total_tokens: number;
}

export interface ProjectUsageSummaryDto {
  project_id: string;
  range: string;
  calls: number;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  cache_write_tokens: number;
  reasoning_tokens: number;
  total_tokens: number;
  cache_hit_pct: number;
  estimated_cost_usd: number;
  main_tokens: number;
  subagent_tokens: number;
  other_tokens: number;
  by_model: ModelUsageRowDto[];
  by_run: RunUsageRowDto[];
  daily_series: DailyUsagePointDto[];
}

export interface SubagentUsageBreakdownDto {
  subagent_id: string;
  calls: number;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  total_tokens: number;
  cache_hit_pct: number;
}

export interface RunUsageSummaryDto {
  run_id: string;
  calls: number;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  cache_write_tokens: number;
  reasoning_tokens: number;
  total_tokens: number;
  cache_hit_pct: number;
  estimated_cost_usd: number;
  main_tokens: number;
  subagent_tokens: number;
  subagents: SubagentUsageBreakdownDto[];
}

export interface SkillCatalogItemDto {
  slug: string;
  title: string;
  summary: string;
  category: string;
  source: string;
  requires_bins: string[];
  tags: string[];
  skill_md_path: string;
  enabled: boolean;
}

export interface McpCatalogToolItemDto {
  name: string;
  qualified_name: string;
  description: string;
  input_schema?: Record<string, unknown>;
}

export interface McpCatalogItemDto {
  id?: string;
  name: string;
  status: "connected" | "disconnected" | "error" | string;
  connected: boolean;
  enabled?: boolean;
  transport?: string;
  tool_count: number;
  error?: string | null;
  tools: McpCatalogToolItemDto[];
}

export interface ToolCatalogItemDto {
  name: string;
  namespace: string;
  source: string;
  description: string;
  read_only: boolean;
  concurrency_safe: boolean;
  required_ceiling: string;
  privilege_rank: number;
  input_schema?: Record<string, unknown>;
}

export interface PromptContextSnapshotDto {
  static_prefix_sha256: string;
  static_bytes: number;
  static_estimated_tokens: number;
  dynamic_bytes: number;
  dynamic_estimated_tokens: number;
  total_estimated_tokens: number;
  cache_break_detected: boolean;
  cache_break_reason?: string | null;
  sections: Array<{
    name: string;
    cache_policy: string;
    uncached_reason?: string | null;
    bytes: number;
    estimated_tokens: number;
    before_boundary: boolean;
  }>;
}

export interface ScheduledJobDto {
  id: string;
  name: string;
  project_id: string;
  workspace_path: string;
  prompt: string;
  cron_expr: string;
  interval_secs: number;
  permission_policy: string;
  enabled: boolean;
  last_run_at?: string | null;
  next_run_at?: string | null;
  last_status: string;
  last_summary: string;
  run_count: number;
  created_at: string;
  updated_at: string;
}

export interface ScopeSentryConfigDto {
  mcp_url: string;
  api_key: string;
  connected: boolean;
  last_sync_at?: string | null;
  synced_count: number;
}

export interface ScopeRulesDto {
  default_redlines: string[];
  deny_rules: string[];
  allow_rules: string[];
}

export interface GuardRuleDto {
  id: string;
  name: string;
  pattern: string;
  risk: "critical" | "high" | "medium" | "low" | string;
  action: "deny" | "ask" | "allow" | string;
  enabled: boolean;
  builtin?: boolean;
}

export interface SystemSettingsV091Dto {
  upstream_proxy: string;
  traffic_retention_days: number;
  traffic_filter_mime: string;
  anti_noise_enabled: boolean;
  dnslog_domain: string;
  interactsh_server: string;
  interactsh_token: string;
  webhook_url: string;
  feishu_webhook: string;
  dingtalk_webhook: string;
  wecom_webhook: string;
  notify_on_confirmed: boolean;
  notify_on_approval: boolean;
  scheduled_default_policy: string;
}

export interface PentestTaskCategoryDto {
  id: string;
  project_id: string;
  name: string;
  task_count: number;
  created_at: string;
}

export interface KbEntryDto {
  id: string;
  code: string;
  title: string;
  tier: "ammo" | "playbook" | "negative";
  category: string;
  entry_type: "exp" | "poc" | "script" | "methodology" | "bypass" | "negative_intel";
  source_id: string;
  source_name: string;
  read_only: boolean;
  product: string;
  cwe_cve: string;
  tags: string[];
  summary: string;
  body: string;
  verified: boolean;
  verified_note: string;
  engagement: string;
  asset_target: string;
  hit_count: number;
  used_on: string[];
  updated_at: string;
}

export interface KbStatsDto {
  total: number;
  verified: number;
  total_hits: number;
  negative: number;
  ammo: number;
  playbook: number;
}

export interface ExternalKbSourceDto {
  id: string;
  name: string;
  kind: "local_dir" | "obsidian" | "git_repo" | "mcp_source";
  location: string;
  enabled: boolean;
  read_only: boolean;
  bm25_weight: number;
  entry_count: number;
  last_synced_at?: string | null;
  created_at: string;
}

export interface AgentProfileDto {
  slug: string;
  name: string;
  icon: string;
  summary: string;
  group: "core_orchestration" | "specialist_preset" | "custom";
  is_builtin: boolean;
  is_modified: boolean;
  model_binding?: string | null;
  system_prompt: string;
  wrapup_prompt: string;
  wrapup_max_turns: number;
  mcp_servers: string[];
  preloaded_skills: string[];
  allowed_tools: string[];
  current_version: number;
  versions: Array<{
    version: number;
    label: string;
    system_prompt: string;
    wrapup_prompt: string;
    updated_at: string;
  }>;
}

export interface PentestCompanyDto {
  id: string;
  project_id: string;
  name: string;
  raw_scope: string;
  agent_hints: string[];
  claimed_count: number;
  egress_sync_targets: string[];
  created_at: string;
}

export interface PentestAssetDto {
  id: string;
  project_id: string;
  asset_type: string;
  company_id?: string | null;
  parent_id?: string | null;
  name: string;
  value: string;
  in_scope: boolean;
  test_status: "untested" | "testing" | "tested" | string;
  tech: string[];
  finding_count: number;
  updated_at: string;
}

export interface PentestTaskDto {
  id: string;
  project_id: string;
  name: string;
  description: string;
  target: string;
  category: string;
  status: string;
  archived: boolean;
  starred: boolean;
  progress_done: number;
  progress_total: number;
  finding_counts: Record<string, number>;
  token_usage: number;
  cache_hit_pct: number;
  updated_at: string;
}

export interface PentestFindingDto {
  id: string;
  project_id: string;
  task_id: string;
  asset_id?: string | null;
  asset_label: string;
  severity: "critical" | "high" | "medium" | "low" | "info" | string;
  title: string;
  summary: string;
  category: string;
  cwe_cve: string;
  status: string;
  traffic_count: number;
  retest_verdict?: string | null;
  evidence: string[];
  created_at: string;
  updated_at: string;
}

export interface AssetGraphSnapshotDto {
  project_id: string;
  in_scope_count: number;
  tested_count: number;
  type_counts: Record<string, number>;
  nodes: PentestAssetDto[];
  edges: Array<{ source: string; target: string; relation: string }>;
}

export interface PentestDashboardSnapshotDto {
  project_id: string;
  active_tasks: number;
  confirmed_findings: number;
  total_findings: number;
  asset_nodes: number;
  traffic_interactions: number;
  total_tokens: number;
  avg_cache_hit_pct: number;
  asset_distribution: Record<string, number>;
  severity_distribution: Record<string, number>;
  recent_tasks: PentestTaskDto[];
  recent_findings: PentestFindingDto[];
}

export interface EgressProxyStatusDto {
  listen_addr: string;
  enabled: boolean;
  compat_path_active: boolean;
  no_proxy_hosts: string[];
  scope_rules_count: number;
  captured_count: number;
  blocked_count: number;
  status_code_histogram: Record<string, number>;
}

export interface ToolExecutionRecordDto {
  id: string;
  project_id: string;
  task_id: string;
  executor: string;
  tool_name: string;
  input_preview: string;
  output_preview: string;
  status: string;
  exit_code?: number | null;
  elapsed_ms: number;
  created_at: string;
}

export interface ToolExecutionStatsDto {
  total: number;
  succeeded: number;
  failed: number;
  by_tool: Array<{ tool_name: string; count: number; avg_ms: number }>;
}

export interface TrafficRecordDto {
  id: string;
  project_id: string;
  task_id: string;
  host: string;
  method: string;
  url: string;
  path: string;
  status_code: number;
  content_type: string;
  response_length: number;
  traffic_type: string;
  request_raw: string;
  response_raw: string;
  linked_finding_id?: string | null;
  captured_at: string;
}

export interface TrafficHookRecordDto {
  id: string;
  name: string;
  enabled: boolean;
  scope_host: string;
  path_pattern: string;
  phase: "request" | "response" | string;
  action_kind: string;
  match_expr: string;
  replace_value: string;
  created_at: string;
  updated_at: string;
}

export interface ProxyPoolEntryDto {
  id: string;
  label: string;
  address_masked?: string;
  has_credentials?: boolean;
  last_ok?: boolean | null;
  exit_ip?: string | null;
  latency_ms?: number | null;
  last_checked_at?: string | null;
}

export interface ProxyPoolConfigDto {
  global_proxy: string;
  active_pool_id: string | null;
  echo_url: string;
  entries: ProxyPoolEntryDto[];
}

export interface ProxyTestResultDto {
  ok: boolean;
  latency_ms: number;
  exit_ip?: string | null;
  message: string;
}

/** Single-core RPC bridge shared with CLI via Tauri `v080_rpc` or `127.0.0.1:6522/rpc`. */
export async function v080Rpc<T = unknown>(
  method: string,
  params: Record<string, unknown> = {},
): Promise<T> {
  try {
    return await invoke<T>("v080_rpc", { method, params });
  } catch {
    const resp = await fetch("http://127.0.0.1:6522/rpc", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id: Date.now(), method, params }),
    });
    const data = await resp.json();
    if (data.error) {
      throw new Error(data.error.message || "RPC error");
    }
    return data.result as T;
  }
}
