import { invoke } from "@tauri-apps/api/core";

export interface V080Config {
  worker_count: number;
  concurrency_limit_enabled?: boolean;
  proxy_compat_path: boolean;
  proxy_enabled: boolean;
  turbo_mode: boolean;
  sensitive_redline_enabled: boolean;
  default_prompt_tier: string;
  external_kb_paths: string[];
  revision: number;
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
