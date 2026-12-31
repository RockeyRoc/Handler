import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type {
  AboutInfoDto,
  AssetGraphSummary,
  AssetGraphViewDto,
  AssetImportResultDto,
  AssetNodeRecord,
  BackgroundTaskDto,
  BusinessTier,
  ChatAttachmentItem,
  BrowserDownloadEntryDto,
  BrowserHistoryEntryDto,
  BrowserImportRequestDto,
  BrowserImportResultDto,
  BrowserScreenshotResultDto,
  ClearBrowsingDataRequestDto,
  ExternalBrowserProfileDto,
  GeneratedSrcReportDto,
  HackerBrowserConfigDto,
  HackerBrowserCookiesResultDto,
  HackerBrowserStateDto,
  HackerProxyEntryDto,
  HoneypotActionKind,
  LanEndpointDto,
  TeamEventLogEntry,
  TeamMeta,
  TeamSharedProject,
  UserProfileDto,
  HostEnvDetailsDto,
  ImportPolicyResultDto,
  InjectedUserMessageDto,
  ProjectLayoutMigrationResultDto,
  ProjectLayoutStatusDto,
  PromptProfile,
  ScoringPolicy,
  SecurityAlertEvent,
  SessionMcpMountResultDto,
  SlashCommandResultDto,
  UpdateMemoryItemRequest,
  KaliToolPackDto,
  KbApplyResult,
  KbEvolutionProposalRecord,
  ManualUpdateAssetNodeRequest,
  McpBusStateDto,
  McpInstallDiscoverRequest,
  McpLibraryProbeResultDto,
  McpPreflightCheckDto,
  ProjectMode,
  SkillOptTelemetrySummary,
  ToolInstallProgressEvent,
  ToolInstallResultDto,
  TrafficPairDto,
  UpsertAssetNodeRequest,
  JevGuardMode,
  RunObservabilityDto,
  SkillImportProgressEvent,
  UpdateSessionModelStateRequest,
  AgentDispatchResultDto,
  BranchHypothesisRequest,
  BranchHypothesisResponse,
  BuiltinSkillCatalogItem,
  CapabilityCheckpoint,
  ChatMessageRecord,
  CompactRunResultDto,
  ConfigureAgentGatewayRequest,
  CreateCustomSkillRequest,
  CveSettingsDto,
  DesktopBootstrapState,
  DistillRunResult,
  DockerArchiveImportResult,
  DockerOverviewDto,
  DockerSessionRecord,
  DockerToolSlotRecord,
  DockerUpsertSlotRequest,
  EmbeddingConfig,
  EvidencePreviewDto,
  ExperienceCard,
  ExportWriteupDto,
  ExportedSkillResult,
  ExternalAgentStatusDto,
  FetchProviderModelsResult,
  GatewayStatusDto,
  GeneralSettingsDto,
  GraphEvent,
  GraphNode,
  GroupTelemetry,
  HostDirListingDto,
  HostOverviewDto,
  HostPoolConfigDto,
  HostPtyExitEvent,
  HostPtyOpenResultDto,
  HostPtyOutputEvent,
  HostTelemetryDto,
  HostTerminalExecResultDto,
  UpsertWslHostRequest,
  WindowsShellAvailability,
  WslProbeReport,
  IndexedSkillRecord,
  JevConfigDto,
  JudgeChainItemDto,
  JudgeConnectivityResultDto,
  KbEntrySummary,
  KbReadResult,
  KbRebuildReport,
  KbSearchHit,
  KbStateDto,
  KbTreeNode,
  LaunchTaskRequest,
  MemoryReadStatus,
  PermissionDecisionKind,
  PermissionRequestEvent,
  ProjectInstructionsDto,
  SharedMemoryRecord,
  SharedMemorySearchHit,
  SharedMemoryWriteRequest,
  LaunchTaskResultDto,
  LoadedSkill,
  McpProbeResultDto,
  McpServerConfig,
  MissingSkillRecord,
  NodeClaimLock,
  OnlineSkillCandidateDto,
  OrchestrationGate,
  OrchestrationRun,
  OverrideVerdictRequest,
  ResolveGateRequest,
  PortProbeResult,
  PreflightReport,
  PrivacyConfigDto,
  PrivacyPreviewDto,
  ProjectMetaDto,
  ProviderSummaryDto,
  RecalledExperience,
  ResearchGraph,
  ReviseNodeRequest,
  ReviseNodeResultDto,
  SubagentPartsDto,
  SubagentSummaryDto,
  RoomHostInfo,
  RunContextUsage,
  RunMode,
  RunRecord,
  SecretAssetDto,
  SecurityToolSpec,
  SecurityToolStatus,
  SkillDetailDto,
  SkillFileContentDto,
  SkillIndexEntry,
  SkillListItemDto,
  SkillListResponseDto,
  SkillSecurityAuditDto,
  SkillsShCandidateDto,
  SkillOptProposal,
  SkillSearchResult,
  SkillSyncReport,
  SwarmEvent,
  SyncPackSummary,
  TaskStreamEvent,
  TeamRoomStatus,
  TeamSyncEnvelope,
  UpdateCheckResultDto,
  UpdateCveSettingsRequest,
  UpdateDownloadProgressEvent,
  UpdateJevConfigRequest,
  UpdateSkillLibraryConfigRequest,
  UpdaterSettingsDto,
  UpsertCustomExternalAgentRequest,
  UpsertJudgeEntryRequest,
  UpsertProviderRequest,
  UpsertRoutingGroupRequest,
  UpsertSshHostRequest,
  WorkspaceFileDto,
  WorkspaceSummaryDto,
} from "../types/handler";

export function isTauriRuntime(): boolean {
  return (
    typeof window !== "undefined" &&
    ("__TAURI_INTERNALS__" in window || "__TAURI__" in window)
  );
}

// ---- Window Controls (Borderless Tauri v2) ----

export async function windowMinimize(): Promise<void> {
  if (isTauriRuntime()) {
    try {
      await invoke("window_minimize");
    } catch {
      await getCurrentWindow().minimize();
    }
  }
}

export async function windowToggleMaximize(): Promise<boolean> {
  if (isTauriRuntime()) {
    try {
      return await invoke<boolean>("window_toggle_maximize");
    } catch {
      const w = getCurrentWindow();
      const max = await w.isMaximized();
      if (max) {
        await w.unmaximize();
        return false;
      }
      await w.maximize();
      return true;
    }
  }
  return false;
}

export async function windowClose(): Promise<void> {
  if (isTauriRuntime()) {
    try {
      await invoke("window_close");
    } catch {
      await getCurrentWindow().close();
    }
  }
}

// ---- Standalone Browser Preview Demo Store (v0.3) ----

const demoGraphStore: Record<string, ResearchGraph> = {
  run_demo_web_01: {
    run: {
      id: "run_demo_web_01",
      target: "http://127.0.0.1:8080/search",
      goal: "Verify SQLi three-gate diff & admin JWT bypass",
      mode: "offline_solo",
      model_profile: "profile_5080_groy_m:tier1",
      status: "completed",
      created_at: new Date().toISOString(),
    },
    nodes: [
      {
        id: "node_hyp_1",
        run_id: "run_demo_web_01",
        node_type: "hypothesis",
        title: "Possible SQLi on /search?q=",
        summary: "Search endpoint query parameter reflects unescaped DB errors.",
        revision: 1,
        is_stale: false,
        created_at: new Date().toISOString(),
      },
      {
        id: "node_task_1",
        run_id: "run_demo_web_01",
        node_type: "micro_task",
        title: "Three-Gate HTTP Diff (sqli-three-gate)",
        summary: "Run kali_tools:http_three_gate_diff baseline vs attack payload.",
        revision: 1,
        is_stale: false,
        created_at: new Date().toISOString(),
      },
      {
        id: "node_act_1",
        run_id: "run_demo_web_01",
        node_type: "action",
        title: "Execute kali_tools:http_three_gate_diff",
        summary: "WSL2 Kali MCP probe executed with quote payload.",
        evidence_path: "artifacts/run_demo_web_01/http_three_gate_diff.json",
        revision: 1,
        is_stale: false,
        created_at: new Date().toISOString(),
      },
      {
        id: "node_ev_1",
        run_id: "run_demo_web_01",
        node_type: "evidence",
        title: "HTTP Diff: 200 -> 500 (+264B SQL syntax)",
        summary: "Baseline 148B vs Attack 412B matched SQL syntax error differential.",
        evidence_path: "artifacts/run_demo_web_01/http_three_gate_diff.json",
        revision: 1,
        is_stale: false,
        created_at: new Date().toISOString(),
      },
      {
        id: "node_ver_1",
        run_id: "run_demo_web_01",
        node_type: "verdict",
        title: "Verdict (confirmed): SQLi Confirmed",
        summary: "HardGate deterministic three-gate diff confirmed SQL injection.",
        evidence_path: "artifacts/run_demo_web_01/http_three_gate_diff.json",
        verdict_status: "confirmed",
        confidence: 1.0,
        revision: 1,
        is_stale: false,
        created_at: new Date().toISOString(),
      },
      {
        id: "node_cap_1",
        run_id: "run_demo_web_01",
        node_type: "capability",
        title: "Capability: SQLi Differential Verified",
        summary: "Confirmed parameter `/search?q=` boolean/error oracle ready for subagent handoff.",
        evidence_path: "artifacts/run_demo_web_01/http_three_gate_diff.json",
        revision: 1,
        is_stale: false,
        created_at: new Date().toISOString(),
      },
      {
        id: "node_les_1",
        run_id: "run_demo_web_01",
        node_type: "lesson",
        title: "SQLi Three-Gate Pattern Distilled",
        summary: "Quote-based differential cleanly separates real SQLi from WAF 500 noise.",
        revision: 1,
        is_stale: false,
        created_at: new Date().toISOString(),
      },
    ],
    edges: [
      {
        id: "e1",
        run_id: "run_demo_web_01",
        from_node: "node_hyp_1",
        to_node: "node_task_1",
        relation: "derives",
        created_at: new Date().toISOString(),
      },
      {
        id: "e2",
        run_id: "run_demo_web_01",
        from_node: "node_task_1",
        to_node: "node_act_1",
        relation: "tests",
        created_at: new Date().toISOString(),
      },
      {
        id: "e3",
        run_id: "run_demo_web_01",
        from_node: "node_act_1",
        to_node: "node_ev_1",
        relation: "produces",
        created_at: new Date().toISOString(),
      },
      {
        id: "e4",
        run_id: "run_demo_web_01",
        from_node: "node_ev_1",
        to_node: "node_ver_1",
        relation: "judged_by",
        created_at: new Date().toISOString(),
      },
      {
        id: "e5",
        run_id: "run_demo_web_01",
        from_node: "node_ver_1",
        to_node: "node_cap_1",
        relation: "produces",
        created_at: new Date().toISOString(),
      },
      {
        id: "e6",
        run_id: "run_demo_web_01",
        from_node: "node_ver_1",
        to_node: "node_les_1",
        relation: "branches_to",
        created_at: new Date().toISOString(),
      },
    ],
  },
};

const demoProjectMetaStore: Record<string, ProjectMetaDto> = {
  "~/.handler/workspaces/JevSecurity-Research": {
    scope: "# Target Scope\n- http://127.0.0.1:8080/search\n- Out of scope: *.cdn.local\n",
    custom_prompt: "Prefer deterministic three-gate diff checks before destructive payloads.",
    memory_summary: "1 confirmed SQLi pattern distilled into brain.db.",
  },
};

const demoBrainStore: ExperienceCard[] = [
  {
    id: "exp_demo_sqli_search_01",
    title: "Boolean SQL Injection via /search?q=",
    category: "web",
    target_fingerprint: "http://<INTERNAL_IP>:8080/search | query parameter diff",
    trigger_condition: "q parameter concatenated into SQL query without binding",
    payload_template: "curl -s \"${TARGET_BASE_URL}/search?q=%27%20OR%201%3D1--\"",
    pitfalls: [
      "Do not confirm on single HTTP 500 quote error without boolean contrast.",
    ],
    tags: ["sqli", "boolean", "search"],
    confidence: 0.96,
    severity: "high",
    source_workspace: "~/.handler/workspaces/JevSecurity-Research",
    source_run_id: "run_demo_web_01",
    source_node_id: "node_ver_1",
    evidence_path: "artifacts/run_demo_web_01/http_three_gate_diff.json",
    causal_chain_summary:
      "Hypothesis: /search?q= SQLi => Action: http_three_gate_diff => Verdict: Confirmed",
    exported_skill_name: "sqli-three-gate",
    recall_count: 2,
    retracted: false,
    retracted_reason: null,
    created_at: new Date().toISOString(),
    updated_at: new Date().toISOString(),
  },
];

let demoState: DesktopBootstrapState = {
  runtime_mode: "offline_solo",
  gateway_status: {
    listen: "127.0.0.1:6520",
    running: true,
    egress_locked: true,
    privacy_masking: true,
    secret_store: "windows_dpapi_keyring",
  },
  standalone_runs: [],
  workspaces: [
    {
      slug: "JevSecurity-Research",
      display_name: "JevSecurity-Research",
      path: "~/.handler/workspaces/JevSecurity-Research",
      source_dir: null,
      default_host: "host_local",
      hidden: false,
      created_at: new Date().toISOString(),
      run_count: 1,
    },
    {
      slug: "CTF-2026-Finals",
      display_name: "CTF-2026-Finals",
      path: "~/.handler/workspaces/CTF-2026-Finals",
      source_dir: null,
      default_host: "wsl_kali",
      hidden: false,
      created_at: new Date().toISOString(),
      run_count: 0,
    },
    {
      slug: "SRC-Target-A",
      display_name: "SRC-Target-A",
      path: "~/.handler/workspaces/SRC-Target-A",
      source_dir: null,
      default_host: "host_local",
      hidden: false,
      created_at: new Date().toISOString(),
      run_count: 0,
    },
  ],
  skills: [
    {
      meta: {
        name: "sqli-three-gate",
        category: "web",
        triggers: ["sqli", "search", "login", "sql"],
        summary: "Three-gate HTTP baseline vs attack differential SQLi verification.",
        offline_ready: true,
        required_mcp_tools: ["kali_tools:http_three_gate_diff"],
      },
      dir: "skills/web/sqli-three-gate",
      skill_dir: "skills/web/sqli-three-gate",
      skill_md_path: "skills/web/sqli-three-gate/SKILL.md",
      scripts: ["skills/web/sqli-three-gate/scripts/http_diff.py"],
    },
    {
      meta: {
        name: "kali-fast-enum",
        category: "recon",
        triggers: ["nmap", "ports", "enum"],
        summary: "Fast offline Kali port & service enumeration.",
        offline_ready: true,
        required_mcp_tools: [],
      },
      dir: "skills/recon/kali-fast-enum",
      skill_dir: "skills/recon/kali-fast-enum",
      skill_md_path: "skills/recon/kali-fast-enum/SKILL.md",
      scripts: ["skills/recon/kali-fast-enum/scripts/fast_scan.sh"],
    },
    {
      meta: {
        name: "jwt-crypto-attack",
        category: "web",
        triggers: ["jwt", "token", "auth"],
        summary: "Offline JWT alg=none & weak secret audit.",
        offline_ready: true,
        required_mcp_tools: [],
      },
      dir: "skills/web/jwt-crypto-attack",
      skill_dir: "skills/web/jwt-crypto-attack",
      skill_md_path: "skills/web/jwt-crypto-attack/SKILL.md",
      scripts: [],
    },
    {
      meta: {
        name: "elf-triage",
        category: "pwn-re",
        triggers: ["elf", "binary", "checksec"],
        summary: "Offline ELF checksec & symbol triage.",
        offline_ready: true,
        required_mcp_tools: [],
      },
      dir: "skills/pwn-re/elf-triage",
      skill_dir: "skills/pwn-re/elf-triage",
      skill_md_path: "skills/pwn-re/elf-triage/SKILL.md",
      scripts: ["skills/pwn-re/elf-triage/scripts/checksec_dump.sh"],
    },
  ],
  missing_skills: [
    {
      name: "k8s-rbac-audit",
      first_run_id: "run_demo_web_01",
      last_run_id: "run_demo_web_01",
      hit_count: 1,
      updated_at: new Date().toISOString(),
    },
  ],
  weapons_scripts: [
    {
      name: "http_diff.py",
      skill_name: "sqli-three-gate",
      category: "web",
      path: "skills/web/sqli-three-gate/scripts/http_diff.py",
    },
    {
      name: "fast_scan.sh",
      skill_name: "kali-fast-enum",
      category: "recon",
      path: "skills/recon/kali-fast-enum/scripts/fast_scan.sh",
    },
    {
      name: "checksec_dump.sh",
      skill_name: "elf-triage",
      category: "pwn-re",
      path: "skills/pwn-re/elf-triage/scripts/checksec_dump.sh",
    },
  ],
  external_agents: [
    {
      id: "claude",
      label: "Claude Code CLI",
      binary: "claude",
      installed: true,
      enabled: true,
      exec_env: "host",
      specialties: ["code_audit", "web"],
      gateway_capability: "full_gateway",
      gateway_bound: true,
      bound_model: "group/deep_audit",
      gateway_endpoint: "http://127.0.0.1:6520/v1",
      config_snippet: 'export ANTHROPIC_BASE_URL="http://127.0.0.1:6520/v1"\nexport ANTHROPIC_AUTH_TOKEN="handler-local-gateway"',
      version: "2.1.12",
      is_custom: false,
    },
    {
      id: "codex",
      label: "Codex CLI",
      binary: "codex",
      installed: true,
      enabled: true,
      exec_env: "host",
      specialties: ["code_audit", "pwn"],
      gateway_capability: "full_gateway",
      gateway_bound: true,
      bound_model: "gpt-4.1",
      gateway_endpoint: "http://127.0.0.1:6520/v1",
      config_snippet: 'export OPENAI_BASE_URL="http://127.0.0.1:6520/v1"\nexport OPENAI_API_KEY="handler-local-gateway"',
      version: "0.98.0",
      is_custom: false,
    },
    {
      id: "opencode",
      label: "OpenCode CLI",
      binary: "opencode",
      installed: true,
      enabled: true,
      exec_env: "wsl_kali",
      specialties: ["recon", "exploit"],
      gateway_capability: "full_gateway",
      gateway_bound: false,
      bound_model: null,
      gateway_endpoint: "http://127.0.0.1:6520/v1",
      config_snippet: 'export OPENAI_BASE_URL="http://127.0.0.1:6520/v1"',
      version: "1.2.4",
      is_custom: false,
    },
    {
      id: "cyberstrike",
      label: "CyberStrike",
      binary: "cyberstrike",
      installed: false,
      enabled: true,
      exec_env: "wsl_kali",
      specialties: ["recon", "web", "7600_skills"],
      gateway_capability: "full_gateway",
      gateway_bound: false,
      bound_model: null,
      gateway_endpoint: "http://127.0.0.1:6520/v1",
      config_snippet: 'export OPENAI_BASE_URL="http://127.0.0.1:6520/v1"',
      version: null,
      is_custom: false,
    },
    {
      id: "gemini",
      label: "Gemini CLI",
      binary: "gemini",
      installed: false,
      enabled: true,
      exec_env: "host",
      specialties: ["long_context", "audit"],
      gateway_capability: "full_gateway",
      gateway_bound: false,
      bound_model: null,
      gateway_endpoint: "http://127.0.0.1:6520/v1",
      config_snippet: 'export OPENAI_BASE_URL="http://127.0.0.1:6520/v1"',
      version: null,
      is_custom: false,
    },
    {
      id: "antigravity",
      label: "Antigravity IDE",
      binary: "antigravity",
      installed: true,
      enabled: true,
      exec_env: "host",
      specialties: ["ide"],
      gateway_capability: "account_only",
      gateway_bound: false,
      bound_model: null,
      gateway_endpoint: "http://127.0.0.1:6520/v1",
      config_snippet: "# Account switch only",
      version: null,
      is_custom: false,
    },
  ],
  general_settings: {
    gateway_port: 6520,
    max_concurrency: 16,
    default_timeout_secs: 90,
    workspace_root: "~/.handler/workspaces",
    default_work_dir: "~/.handler/workspaces",
    theme: "dark",
    density: "comfortable",
  },
  team_status: {
    active: false,
    room_id: null,
    project_slug: null,
    listen_addr: null,
    invite_code: null,
    host_name: null,
    current_seq: 0,
    members: [],
    claims: [],
  },
  default_execution_mode: "solo",
  default_reasoning_effort: "high",
  providers: [
    {
      id: "strata_local",
      display_name: "本地 Strata Engine",
      base_url: "http://127.0.0.1:8081/v1",
      protocol: "openai_compat",
      is_local: true,
      api_key_ref: "local-no-key",
      has_secret: true,
      models: ["qwen3.8-flash-next-gyro-m", "coder-q1", "linking-mini-v2"],
    },
    {
      id: "deepseek_cloud",
      display_name: "DeepSeek 云端",
      base_url: "https://api.deepseek.com/v1",
      protocol: "openai_compat",
      is_local: false,
      api_key_ref: "secret://deepseek_key",
      has_secret: false,
      models: ["deepseek-chat", "deepseek-reasoner"],
    },
  ],
  jev_config: {
    online_jev_enabled: false,
    hard_gate_first: true,
    double_sign_high_severity: true,
    high_severity_score_threshold: 7.0,
    confirm_threshold: 0.85,
    verify_threshold: 0.4,
    api_url: "https://api.typesafe.ai/v1/systemone",
    model: "jev-latest",
    api_key_ref: "secret://typesafe_api_key",
    has_api_key: false,
    general_llm_group: "group/ultra-judge",
    general_llm_cross_vote: false,
    local_judge_base_url: "http://127.0.0.1:8081/v1",
    local_judge_model: "qwen3.8-flash-next-gyro-m",
    local_judge_protocol: "open_ai_compat",
  },
  mcp_servers: [
    {
      name: "kali_tools",
      transport: "stdio",
      command: "python3",
      args: ["weapons/mcp_kali_server.py"],
      offline_safe: true,
    },
    {
      name: "triage_tools",
      transport: "stdio",
      command: "python3",
      args: ["weapons/mcp_triage_server.py"],
      offline_safe: true,
    },
    {
      name: "cve_intel",
      transport: "http",
      args: [],
      url: "http://127.0.0.1:9001/mcp",
      offline_safe: false,
    },
  ],
  judge_chain: [
    {
      name: "typesafe_jev_online",
      kind: "type_safe_jev",
      enabled: true,
      detail: "jev-latest @ https://api.typesafe.ai/v1/systemone",
      max_output_tokens: 1024,
      cross_vote: false,
      api_url: "https://api.typesafe.ai/v1/systemone",
      model: "jev-latest",
      api_key_ref: "secret://typesafe_api_key",
      has_secret: false,
      routing_group: "",
      protocol: "typesafe_jev",
    },
    {
      name: "general_llm_arbiter",
      kind: "general_llm",
      enabled: true,
      detail: "route=group/ultra-judge",
      max_output_tokens: 16384,
      cross_vote: false,
      api_url: "",
      model: "group/ultra-judge",
      api_key_ref: "",
      has_secret: true,
      routing_group: "group/ultra-judge",
      protocol: "routing_group",
    },
    {
      name: "local_strata_fallback",
      kind: "local",
      enabled: true,
      detail: "qwen3.8-flash-next-gyro-m (openai_compat) @ http://127.0.0.1:8081/v1",
      max_output_tokens: 32768,
      cross_vote: false,
      api_url: "http://127.0.0.1:8081/v1",
      model: "qwen3.8-flash-next-gyro-m",
      api_key_ref: "local-no-key",
      has_secret: true,
      routing_group: "",
      protocol: "openai_compat",
    },
  ],
  double_sign_high_severity: true,
  routing_groups: [
    {
      name: "offline_solo",
      strategy: "speed_first",
      members: [
        {
          id: "strata_local:qwen3.8-flash-next-gyro-m:0",
          kind: "native_llm",
          provider: "strata_local",
          model: "qwen3.8-flash-next-gyro-m",
          is_local: true,
          enabled: true,
          specialties: ["recon", "web"],
          quota_limit: null,
          quota_used: 12,
          remaining_quota: null,
          p95_latency_ms: 420,
          total_requests: 12,
          total_errors: 0,
          rate_limited_count: 0,
          cooling_down: false,
          cooldown_remaining_secs: 0,
        },
      ],
    },
    {
      name: "web_assault",
      strategy: "specialty_match",
      members: [
        {
          id: "cli:cyberstrike:0",
          kind: "cli_agent",
          provider: "wsl_kali",
          model: "cyberstrike",
          is_local: true,
          enabled: true,
          specialties: ["web"],
          quota_limit: null,
          quota_used: 4,
          remaining_quota: null,
          p95_latency_ms: 810,
          total_requests: 4,
          total_errors: 0,
          rate_limited_count: 0,
          cooling_down: false,
          cooldown_remaining_secs: 0,
        },
      ],
    },
    {
      name: "deep_audit",
      strategy: "quota_first",
      members: [
        {
          id: "cli:claude_code:0",
          kind: "cli_agent",
          provider: "host",
          model: "claude_code",
          is_local: true,
          enabled: true,
          specialties: ["code_audit"],
          quota_limit: 500,
          quota_used: 45,
          remaining_quota: 455,
          p95_latency_ms: 1250,
          total_requests: 9,
          total_errors: 0,
          rate_limited_count: 0,
          cooling_down: false,
          cooldown_remaining_secs: 0,
        },
        {
          id: "cli:codex:1",
          kind: "cli_agent",
          provider: "host",
          model: "codex",
          is_local: true,
          enabled: true,
          specialties: ["pwn"],
          quota_limit: 500,
          quota_used: 20,
          remaining_quota: 480,
          p95_latency_ms: 940,
          total_requests: 4,
          total_errors: 0,
          rate_limited_count: 0,
          cooling_down: false,
          cooldown_remaining_secs: 0,
        },
      ],
    },
  ],
  host_environments: [
    {
      id: "host_local",
      label: "Windows Host (ConPTY)",
      kind: "conpty",
      exec_env: "host",
      status: "ready",
      details: "Channel A — external CLI agents (Codex / Claude Code / OpenCode)",
    },
    {
      id: "wsl_kali",
      label: "WSL2 kali-linux",
      kind: "wsl2_tmux",
      exec_env: "wsl_kali",
      status: "ready",
      details: "Channel B — tmux + bash -s",
    },
    {
      id: "strata_local",
      label: "Local Strata Engine",
      kind: "openai_compat",
      exec_env: "native_api",
      status: "configured",
      details: "http://127.0.0.1:8081/v1",
    },
  ],
  skill_library_state: {
    enable_mode: "symlink",
    router_enabled: true,
    router_skill_name: "handler-skills",
    per_skill_agents: {},
    synced_targets: ["claude", "codex", "opencode"],
  },
  total_skills_count: 23,
  security_tools: [
    {
      id: "nmap",
      name: "Nmap",
      binary: "nmap",
      category: "recon_asset",
      category_label: "资产测绘",
      installed: true,
      version: "Nmap 7.94SVN",
      location: "/usr/bin/nmap",
      exec_env: "wsl_kali",
      safe_args_template: "nmap -sV -Pn -T4 {target}",
      description: "网络端口与服务指纹探测",
      is_custom: false,
    },
    {
      id: "ffuf",
      name: "ffuf",
      binary: "ffuf",
      category: "web_enum",
      category_label: "Web 枚举",
      installed: true,
      version: "ffuf 2.1.0",
      location: "/usr/bin/ffuf",
      exec_env: "wsl_kali",
      safe_args_template: "ffuf -u {target}/FUZZ -w /usr/share/wordlists/dirb/common.txt",
      description: "高速 Web 目录与参数 Fuzz",
      is_custom: false,
    },
    {
      id: "nuclei",
      name: "Nuclei",
      binary: "nuclei",
      category: "vuln_scan",
      category_label: "漏洞扫描",
      installed: true,
      version: "v3.3.0",
      location: "/usr/bin/nuclei",
      exec_env: "wsl_kali",
      safe_args_template: "nuclei -u {target} -silent -jsonl",
      description: "基于 YAML 模板的自动化 PoC 验证",
      is_custom: false,
    },
    {
      id: "gdb",
      name: "GDB / pwndbg",
      binary: "gdb",
      category: "pwn_binary",
      category_label: "二进制与 Pwn",
      installed: true,
      version: "GNU gdb 15.1",
      location: "/usr/bin/gdb",
      exec_env: "wsl_kali",
      safe_args_template: "gdb -batch -ex 'info functions' {target}",
      description: "ELF 调试与内存利用分析",
      is_custom: false,
    },
  ],
  privacy_config: {
    enabled: true,
    mask_private_ips: true,
    mask_cookies: true,
    mask_auth_tokens: true,
    mask_private_keys: true,
    mask_internal_domains: true,
    custom_mask_domains: [],
    custom_mask_terms: [],
  },
  secret_assets: [
    {
      name: "typesafe_api_key",
      exists_in_vault: false,
      backend: "windows_dpapi_keyring",
      referenced_by: ["judge:typesafe_jev_online"],
      updated_at: null,
    },
    {
      name: "deepseek_key",
      exists_in_vault: false,
      backend: "windows_dpapi_keyring",
      referenced_by: ["provider:deepseek_cloud"],
      updated_at: null,
    },
  ],
  config_path: "handler.toml",
};

const demoGraphListeners = new Set<(ev: GraphEvent) => void>();
const demoSwarmListeners = new Set<(ev: SwarmEvent) => void>();
const demoTeamListeners = new Set<(ev: TeamSyncEnvelope) => void>();
const demoTaskStreamListeners = new Set<(ev: TaskStreamEvent) => void>();
const demoCompactionMap = new Map<string, number>();

export async function getBootstrapState(): Promise<DesktopBootstrapState> {
  if (isTauriRuntime()) {
    return invoke<DesktopBootstrapState>("get_bootstrap_state");
  }
  return structuredClone(demoState);
}

export async function listWorkspaces(): Promise<WorkspaceSummaryDto[]> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceSummaryDto[]>("list_workspaces");
  }
  return structuredClone(demoState.workspaces);
}

export async function createWorkspace(
  slug: string,
  options?: {
    displayName?: string | null;
    sourceDir?: string | null;
    defaultHost?: string | null;
    projectMode?: ProjectMode | null;
  },
): Promise<WorkspaceSummaryDto> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceSummaryDto>("create_workspace", {
      slug,
      displayName: options?.displayName ?? null,
      sourceDir: options?.sourceDir ?? null,
      defaultHost: options?.defaultHost ?? null,
      projectMode: options?.projectMode ?? null,
    });
  }
  const safeSlug =
    slug
      .trim()
      .toLowerCase()
      .replace(/[^a-z0-9_-]+/g, "-")
      .replace(/^-+|-+$/g, "") || `proj-${Date.now().toString(16)}`;
  const created: WorkspaceSummaryDto = {
    slug: safeSlug,
    display_name: options?.displayName?.trim() || slug.trim(),
    path: `~/.handler/workspaces/${safeSlug}`,
    source_dir: options?.sourceDir ?? null,
    default_host: options?.defaultHost ?? "wsl_kali",
    project_mode: options?.projectMode ?? "pentest",
    hidden: false,
    created_at: new Date().toISOString(),
    run_count: 0,
  };
  demoState.workspaces = [created, ...demoState.workspaces];
  return created;
}

export async function renameWorkspace(
  workspacePath: string,
  displayName: string,
): Promise<WorkspaceSummaryDto> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceSummaryDto>("rename_workspace", {
      workspacePath,
      displayName,
    });
  }
  demoState.workspaces = demoState.workspaces.map((w) =>
    w.path === workspacePath ? { ...w, display_name: displayName } : w,
  );
  return structuredClone(
    demoState.workspaces.find((w) => w.path === workspacePath) ??
      demoState.workspaces[0],
  );
}

export async function updateWorkspaceBasics(
  workspacePath: string,
  displayName?: string | null,
  defaultHost?: string | null,
  projectMode?: ProjectMode | null,
): Promise<WorkspaceSummaryDto> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceSummaryDto>("update_workspace_basics", {
      workspacePath,
      displayName: displayName ?? null,
      defaultHost: defaultHost ?? null,
      projectMode: projectMode ?? null,
    });
  }
  demoState.workspaces = demoState.workspaces.map((w) =>
    w.path === workspacePath
      ? {
          ...w,
          display_name: displayName ?? w.display_name,
          default_host: defaultHost ?? w.default_host,
          project_mode: projectMode ?? w.project_mode,
        }
      : w,
  );
  return structuredClone(
    demoState.workspaces.find((w) => w.path === workspacePath) ??
      demoState.workspaces[0],
  );
}

export async function setWorkspaceHidden(
  workspacePath: string,
  hidden: boolean,
): Promise<WorkspaceSummaryDto[]> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceSummaryDto[]>("set_workspace_hidden", {
      workspacePath,
      hidden,
    });
  }
  demoState.workspaces = demoState.workspaces.map((w) =>
    w.path === workspacePath ? { ...w, hidden } : w,
  );
  return structuredClone(demoState.workspaces);
}

export async function deleteWorkspace(
  workspacePath: string,
  removeFiles: boolean,
): Promise<WorkspaceSummaryDto[]> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceSummaryDto[]>("delete_workspace", {
      workspacePath,
      removeFiles,
    });
  }
  demoState.workspaces = demoState.workspaces.filter(
    (w) => w.path !== workspacePath,
  );
  return structuredClone(demoState.workspaces);
}

export async function pickLocalDirectory(
  hostId?: string,
  initialDir?: string,
): Promise<string | null> {
  if (isTauriRuntime()) {
    return invoke<string | null>("pick_local_directory", {
      hostId: hostId ?? null,
      initialDir: initialDir ?? null,
    });
  }
  return hostId === "wsl_kali"
    ? "~/handler-work/target-src"
    : "~/.handler/workspaces/target-source";
}

export async function listHostDirectories(
  hostId?: string,
  path?: string,
): Promise<HostDirListingDto> {
  if (isTauriRuntime()) {
    return invoke<HostDirListingDto>("list_host_directories", {
      hostId: hostId ?? null,
      path: path ?? null,
    });
  }
  const base =
    path || (hostId === "wsl_kali" ? "~/handler-work" : "~/.handler/workspaces");
  return {
    current_path: base,
    entries: [
      { name: "ctf-lab", path: `${base}/ctf-lab`, is_dir: true },
      { name: "audit-repo", path: `${base}/audit-repo`, is_dir: true },
    ],
  };
}

export async function createHostDirectory(
  hostId: string | undefined,
  path: string,
): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>("create_host_directory", {
      hostId: hostId ?? null,
      path,
    });
  }
  return path;
}

const demoChatMessages: Record<string, ChatMessageRecord[]> = {};

export async function listChatMessages(
  workspacePath: string,
  runId: string,
): Promise<ChatMessageRecord[]> {
  if (isTauriRuntime()) {
    return invoke<ChatMessageRecord[]>("list_chat_messages", {
      workspacePath,
      runId,
    });
  }
  return structuredClone(demoChatMessages[runId] ?? []);
}

export async function reorderWorkspaces(
  orderedPaths: string[],
): Promise<WorkspaceSummaryDto[]> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceSummaryDto[]>("reorder_workspaces", {
      orderedPaths,
    });
  }
  const orderMap = new Map(orderedPaths.map((p, i) => [p, i]));
  demoState.workspaces = [...demoState.workspaces]
    .map((w) => ({
      ...w,
      sort_order: orderMap.get(w.path) ?? w.sort_order ?? 999,
    }))
    .sort((a, b) => (a.sort_order ?? 999) - (b.sort_order ?? 999));
  return structuredClone(demoState.workspaces);
}

export async function listRuns(workspacePath: string): Promise<RunRecord[]> {
  if (isTauriRuntime()) {
    return invoke<RunRecord[]>("list_runs", { workspacePath });
  }
  return Object.values(demoGraphStore)
    .map((g) => g.run)
    .sort((a, b) => {
      const pinDiff = Number(Boolean(b.pinned)) - Number(Boolean(a.pinned));
      if (pinDiff !== 0) return pinDiff;
      const ordDiff = (a.sort_order ?? 0) - (b.sort_order ?? 0);
      if (ordDiff !== 0) return ordDiff;
      return b.created_at.localeCompare(a.created_at);
    });
}

export async function renameRun(
  workspacePath: string,
  runId: string,
  title: string,
): Promise<RunRecord[]> {
  if (isTauriRuntime()) {
    return invoke<RunRecord[]>("rename_run", { workspacePath, runId, title });
  }
  const g = demoGraphStore[runId];
  if (g) {
    g.run.title = title.trim() || null;
  }
  return listRuns(workspacePath);
}

export async function setRunPinned(
  workspacePath: string,
  runId: string,
  pinned: boolean,
): Promise<RunRecord[]> {
  if (isTauriRuntime()) {
    return invoke<RunRecord[]>("set_run_pinned", {
      workspacePath,
      runId,
      pinned,
    });
  }
  const g = demoGraphStore[runId];
  if (g) {
    g.run.pinned = pinned;
  }
  return listRuns(workspacePath);
}

export async function deleteRun(
  workspacePath: string,
  runId: string,
): Promise<RunRecord[]> {
  if (isTauriRuntime()) {
    return invoke<RunRecord[]>("delete_run", { workspacePath, runId });
  }
  delete demoGraphStore[runId];
  return listRuns(workspacePath);
}

export async function moveRunWorkspace(
  fromWorkspacePath: string,
  toWorkspacePath: string,
  runId: string,
): Promise<RunRecord> {
  if (isTauriRuntime()) {
    return invoke<RunRecord>("move_run_workspace", {
      fromWorkspacePath,
      toWorkspacePath,
      runId,
    });
  }
  const g = demoGraphStore[runId];
  if (g) {
    return g.run;
  }
  return {
    id: runId,
    target: toWorkspacePath,
    goal: "moved",
    mode: "offline_solo",
    model_profile: "default",
    status: "completed",
    created_at: new Date().toISOString(),
  };
}

export async function reorderRuns(
  workspacePath: string,
  orderedIds: string[],
): Promise<RunRecord[]> {
  if (isTauriRuntime()) {
    return invoke<RunRecord[]>("reorder_runs", { workspacePath, orderedIds });
  }
  orderedIds.forEach((id, idx) => {
    const g = demoGraphStore[id];
    if (g) g.run.sort_order = idx;
  });
  return listRuns(workspacePath);
}

export async function getGraph(
  workspacePath: string,
  runId: string,
): Promise<ResearchGraph> {
  if (isTauriRuntime()) {
    return invoke<ResearchGraph>("get_graph", { workspacePath, runId });
  }
  return structuredClone(
    demoGraphStore[runId] ?? Object.values(demoGraphStore)[0],
  );
}

export async function readEvidenceFile(
  evidencePath: string,
  maxBytes?: number,
): Promise<EvidencePreviewDto> {
  if (isTauriRuntime()) {
    return invoke<EvidencePreviewDto>("read_evidence_file", {
      evidencePath,
      maxBytes,
    });
  }
  const diff = {
    baseline: {
      status_code: 200,
      body_len: 148,
      duration_ms: 14.2,
      body_sha256: "b1f2a9c0",
      body_snippet: "Search results: 0 items found",
      regex_matched: false,
    },
    attack: {
      status_code: 500,
      body_len: 412,
      duration_ms: 21.8,
      body_sha256: "e8c4129b",
      body_snippet: "You have an error in your SQL syntax near ''' at line 1",
      regex_matched: true,
    },
    status_changed: true,
    length_delta: 264,
    latency_delta_ms: 7.6,
    similarity_ratio: 0.28,
    gate_hint: "strong_diff",
  };
  const content = JSON.stringify(diff, null, 2);
  return {
    path: evidencePath,
    exists: true,
    content,
    truncated: false,
    total_bytes: content.length,
    http_diff: diff,
  };
}

export async function toggleRuntimeMode(mode: RunMode): Promise<GatewayStatusDto> {
  if (isTauriRuntime()) {
    return invoke<GatewayStatusDto>("toggle_runtime_mode", { mode });
  }
  demoState.runtime_mode = mode;
  demoState.gateway_status.egress_locked = mode === "offline_solo";
  return structuredClone(demoState.gateway_status);
}

export async function toggleEgressLock(locked: boolean): Promise<GatewayStatusDto> {
  if (isTauriRuntime()) {
    return invoke<GatewayStatusDto>("toggle_egress_lock", { locked });
  }
  demoState.gateway_status.egress_locked = locked;
  return structuredClone(demoState.gateway_status);
}

export async function togglePrivacyMasking(
  enabled: boolean,
): Promise<GatewayStatusDto> {
  if (isTauriRuntime()) {
    return invoke<GatewayStatusDto>("toggle_privacy_masking", { enabled });
  }
  demoState.gateway_status.privacy_masking = enabled;
  return structuredClone(demoState.gateway_status);
}

export async function previewPrivacyMasking(
  text: string,
): Promise<PrivacyPreviewDto> {
  if (isTauriRuntime()) {
    return invoke<PrivacyPreviewDto>("preview_privacy_masking", { text });
  }
  let masked = text;
  let replacements = 0;
  masked = masked.replace(/\b10\.\d+\.\d+\.\d+\b/g, () => {
    replacements += 1;
    return "HOST_PRIV_01";
  });
  masked = masked.replace(/(Cookie:\s*)([^\r\n]+)/gi, (_, h) => {
    replacements += 1;
    return `${h}COOKIE_VAL_01`;
  });
  return { masked, restored: text, replacements };
}

export async function toggleJudgeChainEntry(
  name: string,
  enabled: boolean,
): Promise<JudgeChainItemDto[]> {
  if (isTauriRuntime()) {
    return invoke<JudgeChainItemDto[]>("toggle_judge_chain_entry", {
      name,
      enabled,
    });
  }
  demoState.judge_chain = demoState.judge_chain.map((j) =>
    j.name === name ? { ...j, enabled } : j,
  );
  return structuredClone(demoState.judge_chain);
}

export async function updateGroupStrategy(
  groupName: string,
  strategy: string,
): Promise<GroupTelemetry[]> {
  if (isTauriRuntime()) {
    return invoke<GroupTelemetry[]>("update_group_strategy", {
      groupName,
      strategy,
    });
  }
  demoState.routing_groups = demoState.routing_groups.map((g) =>
    g.name === groupName ? { ...g, strategy } : g,
  );
  return structuredClone(demoState.routing_groups);
}

export async function runPreflight(timeoutSecs = 3): Promise<PreflightReport> {
  if (isTauriRuntime()) {
    return invoke<PreflightReport>("run_preflight", { timeoutSecs });
  }
  return {
    all_required_ok: true,
    results: [
      {
        name: "strata_local",
        base_url: "http://127.0.0.1:8081/v1",
        expected_model: "qwen3.8-flash-next-gyro-m",
        required: true,
        reachable: true,
        model_loaded: true,
        available_models: ["qwen3.8-flash-next-gyro-m", "coder-q1"],
        latency_ms: 14,
        error: null,
      },
    ],
  };
}

export async function listSkills(
  offlineOnly = false,
): Promise<SkillIndexEntry[]> {
  if (isTauriRuntime()) {
    return invoke<SkillIndexEntry[]>("list_skills", { offlineOnly });
  }
  return offlineOnly
    ? demoState.skills.filter((s) => s.meta.offline_ready)
    : demoState.skills;
}

export async function showSkill(name: string): Promise<LoadedSkill> {
  if (isTauriRuntime()) {
    return invoke<LoadedSkill>("show_skill", { name });
  }
  const entry =
    demoState.skills.find((s) => s.meta.name === name) ?? demoState.skills[0];
  return {
    entry,
    body: `# ${entry.meta.name}\n\n${entry.meta.summary}\n\n1. Baseline vs Attack differential.\n2. Persist evidence >= 4KB to artifacts/.`,
  };
}

export async function overrideNodeVerdict(
  request: OverrideVerdictRequest,
): Promise<GraphNode> {
  if (isTauriRuntime()) {
    return invoke<GraphNode>("override_node_verdict", { request });
  }
  const g = demoGraphStore[request.run_id];
  const node = g.nodes.find((n) => n.id === request.node_id)!;
  node.verdict_status = request.status;
  node.confidence = request.confidence;
  if (request.evidence_path) {
    node.evidence_path = request.evidence_path;
  }
  return structuredClone(node);
}

export async function reviseNodeVerdict(
  request: ReviseNodeRequest,
): Promise<ReviseNodeResultDto> {
  if (isTauriRuntime()) {
    return invoke<ReviseNodeResultDto>("revise_node_verdict", { request });
  }
  const g = demoGraphStore[request.run_id];
  const root = g.nodes.find((n) => n.id === request.node_id)!;
  root.verdict_status = request.status;
  root.confidence = request.confidence;
  root.revision = (root.revision ?? 1) + 1;
  root.is_stale = false;

  // BFS downstream stale propagation in demo mode
  const queue = [request.node_id];
  const visited = new Set<string>(queue);
  const staleIds: string[] = [];
  while (queue.length > 0) {
    const cur = queue.shift()!;
    for (const e of g.edges) {
      if (e.from_node === cur && !visited.has(e.to_node)) {
        visited.add(e.to_node);
        staleIds.push(e.to_node);
        queue.push(e.to_node);
        const child = g.nodes.find((n) => n.id === e.to_node);
        if (child) {
          child.is_stale = true;
          child.stale_reason = request.reason;
        }
      }
    }
  }
  for (const cb of demoGraphListeners) {
    cb({
      event: "node_revised_stale",
      run_id: request.run_id,
      root_node_id: request.node_id,
      new_revision: root.revision,
      stale_node_ids: staleIds,
      reason: request.reason,
    });
  }
  return { updated_node: structuredClone(root), stale_node_ids: staleIds };
}

export async function markNodeStale(
  workspacePath: string,
  nodeId: string,
  reason: string,
): Promise<GraphNode> {
  if (isTauriRuntime()) {
    return invoke<GraphNode>("mark_node_stale", { workspacePath, nodeId, reason });
  }
  for (const g of Object.values(demoGraphStore)) {
    const n = g.nodes.find((x) => x.id === nodeId);
    if (n) {
      n.is_stale = true;
      n.stale_reason = reason;
      return structuredClone(n);
    }
  }
  throw new Error("node not found");
}

export async function getCapabilityCheckpoint(
  workspacePath: string,
  runId: string,
): Promise<CapabilityCheckpoint> {
  if (isTauriRuntime()) {
    return invoke<CapabilityCheckpoint>("get_capability_checkpoint", {
      workspacePath,
      runId,
    });
  }
  const g = demoGraphStore[runId];
  return {
    run_id: runId,
    created_at: new Date().toISOString(),
    capabilities: g
      ? structuredClone(g.nodes.filter((n) => n.node_type === "capability"))
      : [],
    active_hypotheses: g
      ? structuredClone(
          g.nodes.filter(
            (n) => n.node_type === "hypothesis" && !n.verdict_status && !n.is_stale,
          ),
        )
      : [],
    confirmed_evidence_ids: g
      ? g.nodes
          .filter((n) => n.verdict_status === "confirmed")
          .map((n) => n.id)
      : [],
    stale_node_ids: g
      ? g.nodes.filter((n) => Boolean(n.is_stale)).map((n) => n.id)
      : [],
  };
}

export async function listMissingSkills(
  workspacePath?: string,
): Promise<MissingSkillRecord[]> {
  if (isTauriRuntime()) {
    return invoke<MissingSkillRecord[]>("list_missing_skills", {
      workspacePath: workspacePath ?? null,
    });
  }
  return structuredClone(demoState.missing_skills);
}

export async function listWorkspaceFiles(
  workspacePath: string,
  showHiddenHandlerDir = false,
): Promise<WorkspaceFileDto[]> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceFileDto[]>("list_workspace_files", {
      workspacePath,
      showHiddenHandlerDir,
    });
  }
  const base: WorkspaceFileDto[] = [
    { name: "assets", relative_path: "assets", is_dir: true, size_bytes: 0 },
    { name: "reports", relative_path: "reports", is_dir: true, size_bytes: 0 },
    { name: "runs", relative_path: "runs", is_dir: true, size_bytes: 0 },
    { name: "uploads", relative_path: "uploads", is_dir: true, size_bytes: 0 },
    { name: "scope.md", relative_path: "scope.md", is_dir: false, size_bytes: 128 },
  ];
  if (showHiddenHandlerDir) {
    base.push(
      { name: ".handler", relative_path: ".handler", is_dir: true, size_bytes: 0 },
      { name: "handler.db", relative_path: ".handler/handler.db", is_dir: false, size_bytes: 4096 },
    );
  }
  return base;
}

export async function listWorkspaceDir(
  workspacePath: string,
  relDir: string,
  showHiddenHandlerDir = false,
): Promise<WorkspaceFileDto[]> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceFileDto[]>("list_workspace_dir", {
      workspacePath,
      relDir,
      showHiddenHandlerDir,
    });
  }
  return [];
}

export async function getProjectMeta(
  workspacePath: string,
): Promise<ProjectMetaDto> {
  if (isTauriRuntime()) {
    return invoke<ProjectMetaDto>("get_project_meta", { workspacePath });
  }
  return (
    demoProjectMetaStore[workspacePath] ?? {
      scope: `# Target Scope (${workspacePath})\n`,
      custom_prompt: "",
      memory_summary: "",
    }
  );
}

export async function saveProjectMeta(
  workspacePath: string,
  meta: ProjectMetaDto,
): Promise<ProjectMetaDto> {
  if (isTauriRuntime()) {
    return invoke<ProjectMetaDto>("save_project_meta", { workspacePath, meta });
  }
  demoProjectMetaStore[workspacePath] = structuredClone(meta);
  return meta;
}

export async function branchHypothesisFromNode(
  request: BranchHypothesisRequest,
): Promise<BranchHypothesisResponse> {
  if (isTauriRuntime()) {
    return invoke<BranchHypothesisResponse>("branch_hypothesis_from_node", {
      request,
    });
  }
  const now = new Date().toISOString();
  const hyp: GraphNode = {
    id: `node_hyp_${Date.now()}`,
    run_id: request.run_id,
    node_type: "hypothesis",
    title: request.title,
    summary: request.hypothesis,
    revision: 1,
    is_stale: false,
    created_at: now,
  };
  const task: GraphNode = {
    id: `node_task_${Date.now() + 1}`,
    run_id: request.run_id,
    node_type: "micro_task",
    title: `Probe: ${request.title}`,
    summary: request.prompt,
    revision: 1,
    is_stale: false,
    created_at: now,
  };
  const e1 = {
    id: `edge_${Date.now()}`,
    run_id: request.run_id,
    from_node: request.parent_node_id,
    to_node: hyp.id,
    relation: "branches_to" as const,
    created_at: now,
  };
  const e2 = {
    id: `edge_${Date.now() + 1}`,
    run_id: request.run_id,
    from_node: hyp.id,
    to_node: task.id,
    relation: "derives" as const,
    created_at: now,
  };
  const g = demoGraphStore[request.run_id];
  if (g) {
    g.nodes.push(hyp, task);
    g.edges.push(e1, e2);
  }
  return { hypothesis_node: hyp, task_node: task, edges: [e1, e2] };
}

export async function launchTask(
  request: LaunchTaskRequest,
): Promise<LaunchTaskResultDto> {
  if (isTauriRuntime()) {
    return invoke<LaunchTaskResultDto>("launch_task", { request });
  }
  const runId = request.run_id || `run_demo_${Date.now()}`;
  const effectiveWs =
    request.workspace_path ||
    `${demoState.general_settings.default_work_dir}/${request.prompt.slice(0, 18).replace(/\s+/g, "-") || "conversation"}`;
  const now = new Date().toISOString();
  const title = request.prompt.slice(0, 32) || request.goal || "Conversation";
  const run: RunRecord = {
    id: runId,
    target: request.target || title,
    goal: request.goal || request.prompt,
    mode: demoState.runtime_mode,
    model_profile: request.model_label || `${request.group_name}:${request.tier}`,
    status: "completed",
    created_at: now,
    title,
  };
  const prevMsgs = demoChatMessages[runId] ?? [];
  prevMsgs.push({
    id: `msg_u_${Date.now()}`,
    run_id: runId,
    role: "user",
    content: request.prompt,
    created_at: now,
  });
  prevMsgs.push({
    id: `msg_a_${Date.now() + 1}`,
    run_id: runId,
    role: "assistant",
    content: `（浏览器预览模式）已收到指令：「${request.prompt}」，工作目录：\`${effectiveWs}\`。请在 Tauri 桌面客户端中运行以连接真实本地/云端模型与 Kali 环境。`,
    thinking: "Preview mode reasoning completed.",
    model_used: request.model_label || "demo",
    elapsed_ms: 420,
    created_at: now,
  });
  demoChatMessages[runId] = prevMsgs;
  const nodes: GraphNode[] =
    request.execution_mode === "fast"
      ? [
          {
            id: `n_fast_${Date.now()}`,
            run_id: runId,
            node_type: "lesson",
            title: `Fast Answer (${request.reasoning_effort ?? "high"})`,
            summary: `Zero-tool direct completion for "${request.goal || request.prompt}"`,
            revision: 1,
            is_stale: false,
            created_at: now,
          },
        ]
      : [
          {
            id: `n_h_${Date.now()}`,
            run_id: runId,
            node_type: "hypothesis",
            title: `Hypothesis: ${request.target}`,
            summary: request.goal || request.prompt,
            revision: 1,
            is_stale: false,
            created_at: now,
          },
          ...(request.execution_mode === "master_worker"
            ? [
                {
                  id: `n_cap_${Date.now() + 1}`,
                  run_id: runId,
                  node_type: "capability" as const,
                  title: `Capability (${request.subagent ?? "follow"})`,
                  summary: `Master-Worker subagent delegation checkpoint (${request.context_budget ?? "128K"})`,
                  revision: 1,
                  is_stale: false,
                  created_at: now,
                },
              ]
            : []),
        ];
  const edges =
    nodes.length > 1
      ? [
          {
            id: `e_mw_${Date.now()}`,
            run_id: runId,
            from_node: nodes[0].id,
            to_node: nodes[1].id,
            relation: "produces" as const,
            created_at: now,
          },
        ]
      : [];

  demoGraphStore[runId] = { run, nodes, edges };
  for (const cb of demoGraphListeners) {
    cb({ event: "run_created", run });
    for (const n of nodes) cb({ event: "node_inserted", node: n });
  }
  for (const cb of demoTaskStreamListeners) {
    cb({
      event: "thought_delta",
      run_id: runId,
      text: `Thought: Target=${request.target}, Mode=${request.execution_mode ?? "solo"}. Establishing baseline before differential probes.`,
      elapsed_ms: 420,
    });
    cb({
      event: "narration",
      run_id: runId,
      text: `已完成目标 ${request.target} 侦察立项，正在执行三门控验证并交由 HardGate 裁决。`,
    });
    cb({
      event: "step_group_updated",
      run_id: runId,
      group_id: `grp_demo_${runId}`,
      label: `运行了 ${nodes.length} 个步骤`,
      step_count: nodes.length,
      items: nodes.map((n) => ({
        id: n.id,
        kind: n.node_type,
        title: n.title,
        detail: n.summary,
        exit_code: 0,
        verdict_status: n.verdict_status ?? null,
        evidence_path: n.evidence_path ?? null,
        elapsed_ms: 180,
      })),
    });
    cb({
      event: "final_report",
      run_id: runId,
      markdown: `# Handler Grounded Assessment Report\n\n- **Target**: \`${request.target}\`\n- **Goal**: ${request.goal}\n\n> Demo preview run completed cleanly.`,
      writeup_path: "reports/writeup.md",
    });
  }
  return { run_id: runId, workspace_path: effectiveWs, title };
}

export async function cancelActiveTask(runId?: string | null): Promise<boolean> {
  if (isTauriRuntime()) {
    return invoke<boolean>("cancel_active_task", { runId: runId ?? null });
  }
  return true;
}

export async function subscribeGraphEvents(
  handler: (event: GraphEvent) => void,
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<GraphEvent>("handler://graph-event", (e) =>
      handler(e.payload),
    );
  }
  demoGraphListeners.add(handler);
  return () => {
    demoGraphListeners.delete(handler);
  };
}

export async function subscribeSwarmEvents(
  handler: (event: SwarmEvent) => void,
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<SwarmEvent>("handler://swarm-event", (e) =>
      handler(e.payload),
    );
  }
  demoSwarmListeners.add(handler);
  return () => {
    demoSwarmListeners.delete(handler);
  };
}

export async function subscribeTaskStreamEvents(
  handler: (event: TaskStreamEvent) => void,
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<TaskStreamEvent>("handler://task-stream", (e) =>
      handler(e.payload),
    );
  }
  demoTaskStreamListeners.add(handler);
  return () => {
    demoTaskStreamListeners.delete(handler);
  };
}

export async function subscribeTeamEvents(
  handler: (event: TeamSyncEnvelope) => void,
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<TeamSyncEnvelope>("handler://team-event", (e) =>
      handler(e.payload),
    );
  }
  demoTeamListeners.add(handler);
  return () => {
    demoTeamListeners.delete(handler);
  };
}

export async function subscribeArsenalUpdated(
  handler: () => void,
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen("handler://arsenal-updated", () => handler());
  }
  return () => {};
}

export async function distillRunToBrain(
  workspacePath: string,
  runId: string,
): Promise<DistillRunResult> {
  if (isTauriRuntime()) {
    return invoke<DistillRunResult>("distill_run_to_brain", {
      workspacePath,
      runId,
    });
  }
  return {
    run_id: runId,
    confirmed_chains_found: 1,
    skipped_without_evidence: 0,
    cards: structuredClone(demoBrainStore),
    lesson_node_ids: [],
  };
}

export async function searchBrainExperiences(
  query: string,
  limit = 20,
): Promise<RecalledExperience[]> {
  if (isTauriRuntime()) {
    return invoke<RecalledExperience[]>("search_brain_experiences", {
      query,
      limit,
    });
  }
  const q = query.trim().toLowerCase();
  const filtered = demoBrainStore
    .filter((c) => !c.retracted)
    .filter((c) =>
      !q
        ? true
        : `${c.title} ${c.category} ${c.target_fingerprint} ${c.payload_template} ${c.tags.join(" ")}`
            .toLowerCase()
            .includes(q),
    );
  return filtered.slice(0, limit).map((card) => ({
    card: structuredClone(card),
    score: card.confidence,
    matched_via: q ? "demo_fts5" : "recent",
  }));
}

export async function listBrainCards(
  includeRetracted = true,
  limit = 50,
): Promise<ExperienceCard[]> {
  if (isTauriRuntime()) {
    return invoke<ExperienceCard[]>("list_brain_cards", {
      includeRetracted,
      limit,
    });
  }
  return structuredClone(
    demoBrainStore
      .filter((c) => includeRetracted || !c.retracted)
      .slice(0, limit),
  );
}

export async function retractBrainExperience(
  cardId: string,
  reason: string,
): Promise<ExperienceCard> {
  if (isTauriRuntime()) {
    return invoke<ExperienceCard>("retract_brain_experience", {
      cardId,
      reason,
    });
  }
  const card = demoBrainStore.find((c) => c.id === cardId) ?? demoBrainStore[0];
  card.retracted = true;
  card.retracted_reason = reason;
  return structuredClone(card);
}

export async function restoreBrainExperience(
  cardId: string,
): Promise<ExperienceCard> {
  if (isTauriRuntime()) {
    return invoke<ExperienceCard>("restore_brain_experience", { cardId });
  }
  const card = demoBrainStore.find((c) => c.id === cardId) ?? demoBrainStore[0];
  card.retracted = false;
  card.retracted_reason = null;
  return structuredClone(card);
}

export async function exportExperienceToSkill(
  cardId: string,
  skillName?: string | null,
  overwrite = false,
): Promise<ExportedSkillResult> {
  if (isTauriRuntime()) {
    return invoke<ExportedSkillResult>("export_experience_to_skill", {
      cardId,
      skillName: skillName?.trim() ? skillName.trim() : null,
      overwrite,
    });
  }
  const card = demoBrainStore.find((c) => c.id === cardId) ?? demoBrainStore[0];
  const slug =
    skillName?.trim().toLowerCase().replace(/[^a-z0-9-]+/g, "-") ||
    "distilled-brain-skill";
  card.exported_skill_name = slug;
  return {
    card_id: card.id,
    skill_name: slug,
    skill_dir: `~/.handler/skills/${slug}`,
    skill_md_path: `~/.handler/skills/${slug}/SKILL.md`,
    category: card.category,
    triggers: card.tags,
  };
}

export async function toggleExternalAgent(
  agentId: string,
  enabled: boolean,
): Promise<ExternalAgentStatusDto[]> {
  if (isTauriRuntime()) {
    return invoke<ExternalAgentStatusDto[]>("toggle_external_agent", {
      agentId,
      enabled,
    });
  }
  demoState.external_agents = demoState.external_agents.map((a) =>
    a.id === agentId ? { ...a, enabled } : a,
  );
  return structuredClone(demoState.external_agents);
}

export async function saveSecretKey(
  name: string,
  value: string,
): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>("save_secret_key", { name, value });
  }
  const existing = demoState.secret_assets.find((s) => s.name === name);
  if (existing) {
    existing.exists_in_vault = true;
    existing.updated_at = new Date().toISOString();
  } else {
    demoState.secret_assets.push({
      name,
      exists_in_vault: true,
      backend: "windows_dpapi_keyring",
      referenced_by: [],
      updated_at: new Date().toISOString(),
    });
  }
  return "windows_dpapi_keyring";
}

export async function probeGatewayPort(port: number): Promise<PortProbeResult> {
  if (isTauriRuntime()) {
    return invoke<PortProbeResult>("probe_gateway_port", { port });
  }
  return {
    host: "127.0.0.1",
    port,
    status: port === 6520 ? "handler_gateway" : "free",
    suggested_port: port,
    detail: `端口 ${port} 状态正常`,
  };
}

export async function updateGeneralSettings(
  settings: GeneralSettingsDto,
): Promise<GeneralSettingsDto> {
  if (isTauriRuntime()) {
    return invoke<GeneralSettingsDto>("update_general_settings", { settings });
  }
  demoState.general_settings = structuredClone(settings);
  return settings;
}

export async function hostTeamRoom(
  workspacePath: string,
  hostName: string,
): Promise<RoomHostInfo> {
  if (isTauriRuntime()) {
    return invoke<RoomHostInfo>("host_team_room", { workspacePath, hostName });
  }
  const info: RoomHostInfo = {
    room_id: "room_demo_6520",
    project_slug: "JevSecurity-Research",
    listen_addr: demoState.gateway_status.listen,
    invite_code: "HND652",
    host_token: "demo_host_tok",
    host_name: hostName,
  };
  demoState.team_status = {
    active: true,
    room_id: info.room_id,
    project_slug: info.project_slug,
    listen_addr: info.listen_addr,
    invite_code: info.invite_code,
    host_name: hostName,
    current_seq: 1,
    members: [
      {
        member_id: "mem_host",
        name: hostName,
        role: "host",
        joined_at: new Date().toISOString(),
      },
    ],
    claims: [],
  };
  return info;
}

export async function joinTeamRoom(
  hostAddr: string,
  inviteCode: string,
  memberName: string,
  workspacePath: string,
): Promise<TeamRoomStatus> {
  if (isTauriRuntime()) {
    return invoke<TeamRoomStatus>("join_team_room", {
      hostAddr,
      inviteCode,
      memberName,
      workspacePath,
    });
  }
  demoState.team_status = {
    active: true,
    room_id: "room_peer_6520",
    project_slug: "Shared-LAN-Project",
    listen_addr: hostAddr,
    invite_code: inviteCode,
    host_name: "RedLead",
    current_seq: 4,
    members: [
      {
        member_id: "mem_host",
        name: "RedLead",
        role: "host",
        joined_at: new Date().toISOString(),
        online: true,
      },
      {
        member_id: "mem_peer",
        name: memberName,
        role: "peer",
        joined_at: new Date().toISOString(),
        online: true,
      },
    ],
    claims: [],
    team_name: "LAN Red Team",
    team_icon: "shield",
    team_description: "局域网红队协同空间",
    owner_name: "RedLead",
    created_at: new Date().toISOString(),
    is_host: false,
    shared_projects: [],
    event_log: [],
  };
  return structuredClone(demoState.team_status);
}

export async function leaveTeamRoom(): Promise<TeamRoomStatus> {
  if (isTauriRuntime()) {
    return invoke<TeamRoomStatus>("leave_team_room");
  }
  demoState.team_status = {
    active: false,
    room_id: null,
    project_slug: null,
    listen_addr: null,
    invite_code: null,
    host_name: null,
    current_seq: 0,
    members: [],
    claims: [],
  };
  return structuredClone(demoState.team_status);
}

export async function getTeamStatus(): Promise<TeamRoomStatus> {
  if (isTauriRuntime()) {
    return invoke<TeamRoomStatus>("get_team_status");
  }
  return structuredClone(demoState.team_status);
}

export async function claimGraphNode(
  nodeId: string,
  memberName: string,
): Promise<NodeClaimLock> {
  if (isTauriRuntime()) {
    return invoke<NodeClaimLock>("claim_graph_node", { nodeId, memberName });
  }
  const existing = demoState.team_status.claims.find((c) => c.node_id === nodeId);
  if (existing && existing.member_name !== memberName) {
    throw new Error(`Node already claimed by ${existing.member_name}`);
  }
  const lock: NodeClaimLock = {
    node_id: nodeId,
    member_name: memberName,
    locked_at: new Date().toISOString(),
  };
  demoState.team_status.claims = [
    ...demoState.team_status.claims.filter((c) => c.node_id !== nodeId),
    lock,
  ];
  return lock;
}

export async function releaseGraphNode(
  nodeId: string,
  memberName: string,
): Promise<boolean> {
  if (isTauriRuntime()) {
    return invoke<boolean>("release_graph_node", { nodeId, memberName });
  }
  demoState.team_status.claims = demoState.team_status.claims.filter(
    (c) => !(c.node_id === nodeId && c.member_name === memberName),
  );
  return true;
}

export async function fetchTeamArtifact(artifactId: string): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>("fetch_team_artifact", { artifactId });
  }
  return `// On-demand team artifact ${artifactId}\nstatus: 200 -> 500 verified`;
}

// ---- v0.7.0 Profile & Cobalt Strike LAN Red Team API ----

let demoProfileCache: UserProfileDto = {
  nickname: "Operator",
  avatar_data_url: null,
  updated_at: new Date().toISOString(),
};

export async function getUserProfile(): Promise<UserProfileDto> {
  if (isTauriRuntime()) {
    return invoke<UserProfileDto>("get_user_profile");
  }
  try {
    const raw = window.localStorage.getItem("handler.profile.v1");
    if (raw) {
      demoProfileCache = JSON.parse(raw) as UserProfileDto;
    }
  } catch {
    // ignore
  }
  return { ...demoProfileCache };
}

export async function saveUserProfile(
  nickname: string,
  avatarDataUrl: string | null,
): Promise<UserProfileDto> {
  if (isTauriRuntime()) {
    return invoke<UserProfileDto>("save_user_profile", {
      nickname,
      avatarDataUrl,
    });
  }
  demoProfileCache = {
    nickname: nickname.trim() || "Operator",
    avatar_data_url: avatarDataUrl,
    updated_at: new Date().toISOString(),
  };
  try {
    window.localStorage.setItem("handler.profile.v1", JSON.stringify(demoProfileCache));
  } catch {
    // ignore
  }
  return { ...demoProfileCache };
}

export async function detectLanEndpoint(): Promise<LanEndpointDto> {
  if (isTauriRuntime()) {
    return invoke<LanEndpointDto>("detect_lan_endpoint");
  }
  return {
    lan_ip: "192.168.1.50",
    bind_addr: "0.0.0.0:6520",
    port: 6520,
    suggested_connect_addr: "192.168.1.50:6520",
  };
}

export async function createLanTeam(req: {
  team_name: string;
  team_icon: string;
  team_description: string;
  workspace_path?: string | null;
}): Promise<TeamRoomStatus> {
  if (isTauriRuntime()) {
    return invoke<TeamRoomStatus>("create_lan_team", { req });
  }
  const code = Math.random().toString(16).slice(2, 8).toUpperCase().padEnd(6, "A");
  const now = new Date().toISOString();
  demoState.team_status = {
    active: true,
    room_id: `room_${code.toLowerCase()}`,
    project_slug: req.team_name.toLowerCase().replace(/\s+/g, "-"),
    listen_addr: "192.168.1.50:6520",
    invite_code: code,
    host_name: demoProfileCache.nickname,
    current_seq: 1,
    members: [
      {
        member_id: "mem_host",
        name: demoProfileCache.nickname,
        role: "host",
        joined_at: now,
        avatar_data_url: demoProfileCache.avatar_data_url,
        online: true,
      },
    ],
    claims: [],
    team_name: req.team_name,
    team_icon: req.team_icon,
    team_description: req.team_description,
    owner_name: demoProfileCache.nickname,
    created_at: now,
    is_host: true,
    shared_projects: [],
    event_log: [
      {
        seq: 1,
        timestamp: now,
        actor: demoProfileCache.nickname,
        category: "team",
        message: `Created LAN Teamserver \`${req.team_name}\` at 192.168.1.50:6520`,
      },
    ],
  };
  return structuredClone(demoState.team_status);
}

export async function joinLanTeam(req: {
  host_addr: string;
  invite_code: string;
  workspace_path?: string | null;
}): Promise<TeamRoomStatus> {
  if (isTauriRuntime()) {
    return invoke<TeamRoomStatus>("join_lan_team", { req });
  }
  return joinTeamRoom(req.host_addr, req.invite_code, demoProfileCache.nickname, req.workspace_path || "");
}

export async function resetTeamInviteCode(): Promise<TeamRoomStatus> {
  if (isTauriRuntime()) {
    return invoke<TeamRoomStatus>("reset_team_invite_code");
  }
  demoState.team_status.invite_code = Math.random().toString(16).slice(2, 8).toUpperCase().padEnd(6, "F");
  return structuredClone(demoState.team_status);
}

export async function updateTeamMeta(
  teamName?: string | null,
  teamIcon?: string | null,
  teamDescription?: string | null,
): Promise<TeamMeta> {
  if (isTauriRuntime()) {
    return invoke<TeamMeta>("update_team_meta", {
      teamName: teamName ?? null,
      teamIcon: teamIcon ?? null,
      teamDescription: teamDescription ?? null,
    });
  }
  if (teamName) demoState.team_status.team_name = teamName;
  if (teamIcon) demoState.team_status.team_icon = teamIcon;
  if (teamDescription != null) demoState.team_status.team_description = teamDescription;
  return {
    team_name: demoState.team_status.team_name || "Red Team",
    team_icon: demoState.team_status.team_icon || "shield",
    team_description: demoState.team_status.team_description || "",
    owner_name: demoState.team_status.owner_name || demoProfileCache.nickname,
    created_at: demoState.team_status.created_at || new Date().toISOString(),
  };
}

export async function listTeamProjects(): Promise<TeamSharedProject[]> {
  if (isTauriRuntime()) {
    return invoke<TeamSharedProject[]>("list_team_projects");
  }
  return demoState.team_status.shared_projects ?? [];
}

export async function publishProjectToTeam(workspacePath: string): Promise<TeamSharedProject> {
  if (isTauriRuntime()) {
    return invoke<TeamSharedProject>("publish_project_to_team", { workspacePath });
  }
  const slug = workspacePath.split(/[/\\]/).pop() || "shared-proj";
  const proj: TeamSharedProject = {
    slug,
    display_name: slug,
    project_mode: "pentest",
    path: workspacePath,
    hidden: false,
    published_by: demoProfileCache.nickname,
    published_at: new Date().toISOString(),
    run_count: 0,
  };
  demoState.team_status.shared_projects = [
    ...(demoState.team_status.shared_projects ?? []).filter((p) => p.slug !== slug),
    proj,
  ];
  return proj;
}

export async function createTeamProject(
  displayName: string,
  projectMode: string,
): Promise<TeamSharedProject> {
  if (isTauriRuntime()) {
    return invoke<TeamSharedProject>("create_team_project", { displayName, projectMode });
  }
  const slug = displayName.toLowerCase().replace(/[^a-z0-9_-]+/g, "-") || "team-proj";
  const proj: TeamSharedProject = {
    slug,
    display_name: displayName,
    project_mode: projectMode,
    path: `~/.handler/team_projects/${slug}`,
    hidden: false,
    published_by: demoProfileCache.nickname,
    published_at: new Date().toISOString(),
    run_count: 0,
  };
  demoState.team_status.shared_projects = [
    ...(demoState.team_status.shared_projects ?? []).filter((p) => p.slug !== slug),
    proj,
  ];
  return proj;
}

export async function setTeamProjectHidden(slug: string, hidden: boolean): Promise<boolean> {
  if (isTauriRuntime()) {
    return invoke<boolean>("set_team_project_hidden", { slug, hidden });
  }
  demoState.team_status.shared_projects = (demoState.team_status.shared_projects ?? []).map((p) =>
    p.slug === slug ? { ...p, hidden } : p,
  );
  return true;
}

export async function listTeamEventLog(): Promise<TeamEventLogEntry[]> {
  if (isTauriRuntime()) {
    return invoke<TeamEventLogEntry[]>("list_team_event_log");
  }
  return demoState.team_status.event_log ?? [];
}

export async function uploadWorkspaceFile(
  workspacePath: string,
  fileName: string,
  contentBase64: string,
): Promise<WorkspaceFileDto> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceFileDto>("upload_workspace_file", {
      workspacePath,
      fileName,
      contentBase64,
    });
  }
  const cleanName = fileName.split(/[/\\]/).pop() || "upload.txt";
  const byteLen = Math.floor((contentBase64.length * 3) / 4);
  return {
    name: cleanName,
    relative_path: `uploads/${cleanName}`,
    is_dir: false,
    size_bytes: byteLen,
  };
}

export async function upsertProvider(
  request: UpsertProviderRequest,
): Promise<ProviderSummaryDto[]> {
  if (isTauriRuntime()) {
    return invoke<ProviderSummaryDto[]>("upsert_provider", { request });
  }
  const idx = demoState.providers.findIndex((p) => p.id === request.id);
  const next: ProviderSummaryDto = {
    id: request.id,
    display_name: request.display_name || request.id,
    base_url: request.base_url,
    protocol: request.protocol || "openai_compat",
    is_local: request.is_local,
    api_key_ref:
      request.api_key_ref ||
      (request.is_local ? "local-no-key" : `secret://${request.id}_api_key`),
    has_secret: Boolean(request.api_key) || request.is_local,
    models: request.models,
  };
  if (idx >= 0) {
    demoState.providers[idx] = next;
  } else {
    demoState.providers.push(next);
  }
  return structuredClone(demoState.providers);
}

export async function deleteProvider(
  providerId: string,
): Promise<ProviderSummaryDto[]> {
  if (isTauriRuntime()) {
    return invoke<ProviderSummaryDto[]>("delete_provider", { providerId });
  }
  demoState.providers = demoState.providers.filter((p) => p.id !== providerId);
  return structuredClone(demoState.providers);
}

export async function fetchProviderModels(
  providerId: string,
): Promise<FetchProviderModelsResult> {
  if (isTauriRuntime()) {
    return invoke<FetchProviderModelsResult>("fetch_provider_models", {
      providerId,
    });
  }
  const prov = demoState.providers.find((p) => p.id === providerId);
  return {
    provider_id: providerId,
    reachable: true,
    latency_ms: 18,
    models: prov?.models ?? ["model-a", "model-b"],
    error: null,
  };
}

export async function updateJevConfig(
  request: UpdateJevConfigRequest,
): Promise<JevConfigDto> {
  if (isTauriRuntime()) {
    return invoke<JevConfigDto>("update_jev_config", { request });
  }
  demoState.jev_config = {
    ...demoState.jev_config,
    ...request,
    api_key_ref: request.api_key_ref || "secret://typesafe_api_key",
    has_api_key: Boolean(request.api_key) || demoState.jev_config.has_api_key,
  };
  return structuredClone(demoState.jev_config);
}

// ---- v0.4 Phase 14-16 Bridges ----

const demoSkillOptStore: SkillOptProposal[] = [
  {
    id: "opt_demo_sqli_01",
    skill_name: "sqli-three-gate",
    skill_md_path: "~/.handler/skills/sqli-three-gate/SKILL.md",
    source_run_id: "run_demo_web_01",
    rationale: "Run run_demo_web_01 verified 302 redirect baseline trap; tightening guardrails under 1,000 tokens.",
    ops: [
      {
        op: "add",
        section: "Guardrails & Pitfalls",
        target_text: "",
        new_text: "- Reject status-only HTTP 500 claims without Baseline vs Attack similarity delta.",
      },
    ],
    staged_diff:
      "--- a/skills/sqli-three-gate/SKILL.md\n+++ b/skills/sqli-three-gate/SKILL.md\n@@ -12,0 +13 @@\n+- Reject status-only HTTP 500 claims without Baseline vs Attack similarity delta.",
    proposed_markdown:
      "---\nname: sqli-three-gate\ncategory: web\n---\n\n# SQLi Three Gate\n\n- Reject status-only HTTP 500 claims without Baseline vs Attack similarity delta.",
    token_estimate: 148,
    status: "staged",
    rejection_reason: null,
    created_at: new Date().toISOString(),
    updated_at: new Date().toISOString(),
  },
];

export async function upsertJudgeEntry(
  request: UpsertJudgeEntryRequest,
): Promise<JudgeChainItemDto[]> {
  if (isTauriRuntime()) {
    return invoke<JudgeChainItemDto[]>("upsert_judge_entry", { request });
  }
  const detail =
    request.kind === "general_llm"
      ? `route=${request.routing_group}`
      : `${request.model || "jev-latest"} @ ${request.api_url}`;
  const item: JudgeChainItemDto = {
    name: request.name,
    kind: request.kind,
    enabled: request.enabled,
    detail,
    max_output_tokens: request.max_output_tokens ?? 8192,
    cross_vote: Boolean(request.cross_vote),
    api_url: request.api_url ?? "",
    model: request.model ?? "",
    api_key_ref:
      request.api_key_ref ||
      (request.kind === "type_safe_jev" ? `secret://judge_${request.name}_api_key` : "local-no-key"),
    has_secret: Boolean(request.api_key) || request.kind !== "type_safe_jev",
    routing_group: request.routing_group ?? "",
    protocol: request.protocol ?? request.kind,
  };
  const idx = demoState.judge_chain.findIndex((j) => j.name === item.name);
  if (idx >= 0) demoState.judge_chain[idx] = item;
  else demoState.judge_chain.push(item);
  return structuredClone(demoState.judge_chain);
}

export async function deleteJudgeEntry(
  name: string,
): Promise<JudgeChainItemDto[]> {
  if (isTauriRuntime()) {
    return invoke<JudgeChainItemDto[]>("delete_judge_entry", { name });
  }
  demoState.judge_chain = demoState.judge_chain.filter((j) => j.name !== name);
  return structuredClone(demoState.judge_chain);
}

export async function reorderJudgeChain(
  orderedNames: string[],
): Promise<JudgeChainItemDto[]> {
  if (isTauriRuntime()) {
    return invoke<JudgeChainItemDto[]>("reorder_judge_chain", { orderedNames });
  }
  const byName = new Map(demoState.judge_chain.map((j) => [j.name, j]));
  const next: JudgeChainItemDto[] = [];
  for (const name of orderedNames) {
    const hit = byName.get(name);
    if (hit) {
      next.push(hit);
      byName.delete(name);
    }
  }
  for (const rem of byName.values()) next.push(rem);
  demoState.judge_chain = next;
  return structuredClone(next);
}

export async function testJudgeEntry(
  name: string,
): Promise<JudgeConnectivityResultDto> {
  if (isTauriRuntime()) {
    return invoke<JudgeConnectivityResultDto>("test_judge_entry", { name });
  }
  const item = demoState.judge_chain.find((j) => j.name === name);
  return {
    name,
    kind: item?.kind ?? "type_safe_jev",
    reachable: true,
    latency_ms: 24,
    verdict_sample: "HTTP 200 | HardGate -> Escalate (Baseline 200 -> Attack 500 verified)",
    error: null,
  };
}

export async function configureAgentGateway(
  request: ConfigureAgentGatewayRequest,
): Promise<ExternalAgentStatusDto[]> {
  if (isTauriRuntime()) {
    return invoke<ExternalAgentStatusDto[]>("configure_agent_gateway", { request });
  }
  demoState.external_agents = demoState.external_agents.map((a) =>
    a.id === request.agent_id
      ? {
          ...a,
          gateway_bound: request.gateway_bound,
          bound_model: request.bound_model ?? null,
          enabled: request.enabled ?? a.enabled,
          wiring_mode: request.wiring_mode ?? a.wiring_mode ?? "env_isolated",
          drift_status: request.gateway_bound
            ? (request.wiring_mode ?? a.wiring_mode) === "global_takeover"
              ? "wired"
              : "env_isolated"
            : "unwired",
          has_stash:
            request.gateway_bound &&
            (request.wiring_mode ?? a.wiring_mode) === "global_takeover"
              ? true
              : a.has_stash,
        }
      : a,
  );
  return structuredClone(demoState.external_agents);
}

export async function disconnectAgentGateway(
  agentId: string,
): Promise<ExternalAgentStatusDto[]> {
  if (isTauriRuntime()) {
    return invoke<ExternalAgentStatusDto[]>("disconnect_agent_gateway", {
      agentId,
    });
  }
  demoState.external_agents = demoState.external_agents.map((a) =>
    a.id === agentId
      ? {
          ...a,
          gateway_bound: false,
          enabled: false,
          wiring_mode: "env_isolated",
          drift_status: "unwired",
          has_stash: false,
        }
      : a,
  );
  return structuredClone(demoState.external_agents);
}

const demoHostsStore: HostOverviewDto[] = [
  {
    id: "wsl_kali",
    alias: "WSL2 Kali Linux",
    label: "WSL2 kali-linux",
    kind: "wsl_kali",
    is_default: true,
    username: "kali",
    host: "localhost",
    port: null,
    notes: "默认安全评估与离线工具执行环境（持久 Bash 池 <20ms）",
    sync_ssh_config: false,
    has_private_key: false,
    status: "online",
    latency_ms: 8,
    os_info: "Kali GNU/Linux Rolling (WSL2)",
  },
  {
    id: "windows_host",
    alias: "Windows Host",
    label: "Windows 宿主机",
    kind: "windows_host",
    is_default: false,
    username: "operator",
    host: "127.0.0.1",
    port: null,
    notes: "本地桌面与二进制构建环境",
    sync_ssh_config: false,
    has_private_key: false,
    status: "online",
    latency_ms: 2,
    os_info: "Windows 11 Pro",
  },
];

export async function listHosts(): Promise<HostOverviewDto[]> {
  if (isTauriRuntime()) {
    return invoke<HostOverviewDto[]>("list_hosts");
  }
  return structuredClone(demoHostsStore);
}

export async function upsertSshHost(
  request: UpsertSshHostRequest,
): Promise<HostOverviewDto[]> {
  if (isTauriRuntime()) {
    return invoke<HostOverviewDto[]>("upsert_ssh_host", { request });
  }
  const id = request.id?.trim() || `ssh_${request.alias.trim().toLowerCase().replace(/[^a-z0-9]+/g, "_")}`;
  const idx = demoHostsStore.findIndex((h) => h.id === id);
  const existing = idx >= 0 ? demoHostsStore[idx] : undefined;
  const entry: HostOverviewDto = {
    id,
    alias: request.alias.trim(),
    label: request.alias.trim(),
    kind: "ssh",
    is_default: existing?.is_default ?? false,
    username: request.username.trim(),
    host: request.host.trim(),
    port: request.port || 22,
    notes: request.notes,
    sync_ssh_config: request.sync_ssh_config,
    has_private_key: request.clear_private_key
      ? false
      : Boolean(request.private_key?.trim()) || Boolean(existing?.has_private_key),
    auth_method: request.auth_method ?? existing?.auth_method ?? "agent",
    has_password: request.clear_password
      ? false
      : Boolean(request.password && request.remember_password) || Boolean(existing?.has_password),
    remember_password: Boolean(request.remember_password),
    status: "configured",
    latency_ms: 42,
    os_info: "SSH Linux Target",
  };
  if (idx >= 0) {
    demoHostsStore[idx] = entry;
  } else {
    demoHostsStore.push(entry);
  }
  return structuredClone(demoHostsStore);
}

export async function clearSshHostCredentials(
  hostId: string,
): Promise<HostOverviewDto[]> {
  if (isTauriRuntime()) {
    return invoke<HostOverviewDto[]>("clear_ssh_host_credentials", { hostId });
  }
  const idx = demoHostsStore.findIndex((h) => h.id === hostId);
  if (idx >= 0) {
    demoHostsStore[idx] = {
      ...demoHostsStore[idx],
      has_private_key: false,
      has_password: false,
      remember_password: false,
      auth_method: "agent",
    };
  }
  return structuredClone(demoHostsStore);
}

export async function testSshHost(
  request: UpsertSshHostRequest,
): Promise<{ ok: boolean; latency_ms: number; message: string; remote_info?: string | null }> {
  if (isTauriRuntime()) {
    return invoke<{ ok: boolean; latency_ms: number; message: string; remote_info?: string | null }>(
      "test_ssh_host",
      { request },
    );
  }
  return {
    ok: true,
    latency_ms: 18,
    message: "预览模式模拟测试成功（18ms）",
    remote_info: "Linux demo 6.6",
  };
}

export async function deleteSshHost(hostId: string): Promise<HostOverviewDto[]> {
  if (isTauriRuntime()) {
    return invoke<HostOverviewDto[]>("delete_ssh_host", { hostId });
  }
  const idx = demoHostsStore.findIndex((h) => h.id === hostId && h.kind === "ssh");
  if (idx >= 0) {
    const wasDefault = demoHostsStore[idx].is_default;
    demoHostsStore.splice(idx, 1);
    if (wasDefault && demoHostsStore.length > 0) {
      demoHostsStore[0].is_default = true;
    }
  }
  return structuredClone(demoHostsStore);
}

export async function setDefaultHost(hostId: string): Promise<HostOverviewDto[]> {
  if (isTauriRuntime()) {
    return invoke<HostOverviewDto[]>("set_default_host", { hostId });
  }
  for (const h of demoHostsStore) {
    h.is_default = h.id === hostId;
  }
  return structuredClone(demoHostsStore);
}

export async function getHostTelemetry(hostId: string): Promise<HostTelemetryDto> {
  if (isTauriRuntime()) {
    return invoke<HostTelemetryDto>("get_host_telemetry", { hostId });
  }
  const target = demoHostsStore.find((h) => h.id === hostId);
  return {
    host_id: hostId,
    connected: true,
    latency_ms: target?.latency_ms ?? 15,
    cpu_percent: 14.5,
    mem_used_mb: 3420,
    mem_total_mb: 16384,
    disk_used_gb: 28.4,
    disk_total_gb: 120.0,
    uptime: "up 2 days, 4 hours",
    os_info: target?.os_info ?? "Linux",
    error: null,
  };
}

export async function getHostEnvironment(
  hostId: string,
  forceRefresh = false,
): Promise<HostEnvDetailsDto> {
  if (isTauriRuntime()) {
    return invoke<HostEnvDetailsDto>("get_host_environment", {
      hostId,
      forceRefresh,
    });
  }
  return {
    host_id: hostId,
    system: "Windows 11",
    kernel: "NT 10.0",
    arch: "x86_64",
    openssl: "3.5.0",
    cpu_cores: 16,
    workdir: "C:\\Users\\operator",
    user: "operator",
    boot_time: "",
    toolchains: [],
    python_packages: [],
    npm_packages: [],
  };
}

export async function execHostTerminalCommand(
  hostId: string,
  command: string,
): Promise<HostTerminalExecResultDto> {
  if (isTauriRuntime()) {
    return invoke<HostTerminalExecResultDto>("exec_host_terminal_command", {
      hostId,
      command,
    });
  }
  return {
    host_id: hostId,
    command,
    exit_code: 0,
    output: `[demo persistent shell @ ${hostId}] $ ${command}\nok\n`,
    duration_ms: 12,
    persistent_session: true,
  };
}

export async function upsertCustomExternalAgent(
  request: UpsertCustomExternalAgentRequest,
): Promise<ExternalAgentStatusDto[]> {
  if (isTauriRuntime()) {
    return invoke<ExternalAgentStatusDto[]>("upsert_custom_external_agent", {
      request,
    });
  }
  demoState.external_agents = [
    ...demoState.external_agents.filter((a) => a.id !== request.id),
    {
      id: request.id,
      label: request.label || request.id,
      binary: request.binary,
      installed: true,
      enabled: true,
      exec_env: request.exec_env || "host",
      specialties: request.specialties,
      gateway_capability: "full_gateway",
      gateway_bound: true,
      bound_model: null,
      gateway_endpoint: "http://127.0.0.1:6520/v1",
      config_snippet: `export OPENAI_BASE_URL="http://127.0.0.1:6520/v1"`,
      version: "custom",
      is_custom: true,
    },
  ];
  return structuredClone(demoState.external_agents);
}

export async function searchSkillsFts(
  query: string,
  category?: string | null,
  offlineOnly = false,
  limit = 120,
): Promise<SkillSearchResult> {
  if (isTauriRuntime()) {
    return invoke<SkillSearchResult>("search_skills_fts", {
      query,
      category: category ?? null,
      offlineOnly,
      limit,
    });
  }
  const q = query.trim().toLowerCase();
  const hits: IndexedSkillRecord[] = demoState.skills
    .filter((s) => (!category || category === "all" ? true : s.meta.category === category))
    .filter((s) => (!offlineOnly ? true : s.meta.offline_ready))
    .filter((s) =>
      !q
        ? true
        : `${s.meta.name} ${s.meta.category} ${s.meta.summary} ${s.meta.triggers.join(" ")}`
            .toLowerCase()
            .includes(q),
    )
    .slice(0, limit)
    .map((s) => ({
      name: s.meta.name,
      category: s.meta.category,
      source_group: "library",
      summary: s.meta.summary,
      triggers: s.meta.triggers,
      required_mcp_tools: s.meta.required_mcp_tools ?? [],
      offline_ready: s.meta.offline_ready,
      skill_dir: s.skill_dir ?? "",
      skill_md_path: s.skill_md_path,
      scripts: s.scripts,
      updated_at: new Date().toISOString(),
    }));
  return {
    query,
    elapsed_ms: 2,
    total_indexed: demoState.total_skills_count,
    hits,
  };
}

export async function updateSkillLibraryConfig(
  request: UpdateSkillLibraryConfigRequest,
): Promise<SkillSyncReport> {
  if (isTauriRuntime()) {
    return invoke<SkillSyncReport>("update_skill_library_config", { request });
  }
  demoState.skill_library_state = {
    ...demoState.skill_library_state,
    enable_mode: request.enable_mode,
    router_enabled: request.router_enabled,
    per_skill_agents: request.per_skill_agents ?? demoState.skill_library_state.per_skill_agents,
  };
  return {
    state: structuredClone(demoState.skill_library_state),
    router_md_path: "~/.handler/router/handler-skills/SKILL.md",
    linked_agents: ["claude", "codex", "opencode"],
    total_skills_available: demoState.total_skills_count,
  };
}

export async function createCustomSkill(
  request: CreateCustomSkillRequest,
): Promise<IndexedSkillRecord> {
  if (isTauriRuntime()) {
    return invoke<IndexedSkillRecord>("create_custom_skill", { request });
  }
  const slug = request.name.trim().toLowerCase().replace(/[^a-z0-9-]+/g, "-");
  const entry: SkillIndexEntry = {
    meta: {
      name: slug,
      category: request.category || "custom",
      triggers: request.triggers,
      summary: request.summary,
      offline_ready: request.offline_ready,
    },
    skill_dir: `~/.handler/skills/${slug}`,
    skill_md_path: `~/.handler/skills/${slug}/SKILL.md`,
    scripts: [],
  };
  demoState.skills = [entry, ...demoState.skills];
  demoState.total_skills_count += 1;
  return {
    name: slug,
    category: entry.meta.category,
    source_group: "library",
    summary: request.summary,
    triggers: request.triggers,
    required_mcp_tools: [],
    offline_ready: request.offline_ready,
    skill_dir: entry.skill_dir!,
    skill_md_path: entry.skill_md_path,
    scripts: [],
    updated_at: new Date().toISOString(),
  };
}

export async function importSkillSource(
  sourceSpec: string,
  mirrorPrefix?: string | null,
): Promise<SyncPackSummary> {
  if (isTauriRuntime()) {
    return invoke<SyncPackSummary>("import_skill_source", {
      sourceSpec,
      mirrorPrefix: mirrorPrefix ?? null,
    });
  }
  demoState.total_skills_count += 12;
  return {
    source_dir: sourceSpec,
    indexed_count: 12,
    total_in_db: demoState.total_skills_count,
    elapsed_ms: 14,
    linked_dest: `~/.handler/skills/${sourceSpec.split("/").pop() || "imported"}`,
  };
}

export async function cancelSkillImport(): Promise<boolean> {
  if (isTauriRuntime()) {
    return invoke<boolean>("cancel_skill_import");
  }
  return true;
}

export async function subscribeSkillImportProgress(
  handler: (ev: SkillImportProgressEvent) => void,
): Promise<() => void> {
  if (isTauriRuntime()) {
    return listen<SkillImportProgressEvent>("handler://skill-import-progress", (e) =>
      handler(e.payload),
    );
  }
  return () => {};
}

export async function syncCyberstrikePack(
  sourceDir: string,
  linkIntoLibrary = false,
): Promise<SyncPackSummary> {
  if (isTauriRuntime()) {
    return invoke<SyncPackSummary>("sync_cyberstrike_pack", {
      sourceDir,
      linkIntoLibrary,
    });
  }
  demoState.total_skills_count = 7738;
  return {
    source_dir: sourceDir,
    indexed_count: 7738,
    total_in_db: 7738,
    elapsed_ms: 420,
    linked_dest: linkIntoLibrary ? "~/.handler/skills/cyberstrike" : null,
  };
}

export async function refreshSecurityTools(): Promise<SecurityToolStatus[]> {
  if (isTauriRuntime()) {
    return invoke<SecurityToolStatus[]>("refresh_security_tools");
  }
  return structuredClone(demoState.security_tools);
}

export async function upsertCustomTool(
  spec: SecurityToolSpec,
): Promise<SecurityToolStatus[]> {
  if (isTauriRuntime()) {
    return invoke<SecurityToolStatus[]>("upsert_custom_tool", { spec });
  }
  const st: SecurityToolStatus = {
    id: spec.id,
    name: spec.name,
    binary: spec.binary,
    category: spec.category,
    category_label: spec.category,
    installed: true,
    version: "custom",
    location: `/usr/local/bin/${spec.binary}`,
    exec_env: "wsl_kali",
    safe_args_template: spec.safe_args_template,
    description: spec.description,
    is_custom: true,
  };
  demoState.security_tools = [
    ...demoState.security_tools.filter((t) => t.id !== spec.id),
    st,
  ];
  return structuredClone(demoState.security_tools);
}

export async function listMcpTemplates(): Promise<McpServerConfig[]> {
  if (isTauriRuntime()) {
    return invoke<McpServerConfig[]>("list_mcp_templates");
  }
  return [
    {
      name: "tscanplus-mcp",
      transport: "stdio",
      command: "TscanPlus_Win_Amd64.exe",
      args: ["mcp", "stdio"],
      offline_safe: false,
    },
    {
      name: "cve-mcp",
      transport: "stdio",
      command: "python3",
      args: ["-m", "cve_mcp_server"],
      offline_safe: false,
    },
    {
      name: "osint-mcp-server",
      transport: "stdio",
      command: "python3",
      args: ["-m", "osint_mcp_server"],
      offline_safe: false,
    },
    {
      name: "cloud-audit-mcp",
      transport: "stdio",
      command: "python3",
      args: ["-m", "cloud_audit_mcp"],
      offline_safe: false,
    },
    {
      name: "github-security-mcp",
      transport: "stdio",
      command: "npx",
      args: ["-y", "@cyberstrike/github-security-mcp"],
      offline_safe: false,
    },
  ];
}

export async function probeMcpServer(
  server: McpServerConfig,
): Promise<McpProbeResultDto> {
  if (isTauriRuntime()) {
    return invoke<McpProbeResultDto>("probe_mcp_server", { server });
  }
  return {
    server_name: server.name,
    transport: server.transport,
    reachable: true,
    latency_ms: 35,
    tools: [
      {
        qualified_name: `${server.name}:probe_sample`,
        server_name: server.name,
        tool_name: "probe_sample",
        description: "Demo probed MCP capability",
      },
    ],
    error: null,
  };
}

export async function upsertMcpServer(
  server: McpServerConfig,
): Promise<McpServerConfig[]> {
  if (isTauriRuntime()) {
    return invoke<McpServerConfig[]>("upsert_mcp_server", { server });
  }
  const idx = demoState.mcp_servers.findIndex((m) => m.name === server.name);
  if (idx >= 0) demoState.mcp_servers[idx] = server;
  else demoState.mcp_servers.push(server);
  return structuredClone(demoState.mcp_servers);
}

export async function deleteMcpServer(
  name: string,
): Promise<McpServerConfig[]> {
  if (isTauriRuntime()) {
    return invoke<McpServerConfig[]>("delete_mcp_server", { name });
  }
  demoState.mcp_servers = demoState.mcp_servers.filter((m) => m.name !== name);
  return structuredClone(demoState.mcp_servers);
}

export async function proposeSkillOpt(
  workspacePath: string,
  runId: string | null,
  skillName: string,
  skillMdPath?: string | null,
): Promise<SkillOptProposal> {
  if (isTauriRuntime()) {
    return invoke<SkillOptProposal>("propose_skill_opt", {
      workspacePath,
      runId,
      skillName,
      skillMdPath: skillMdPath ?? null,
    });
  }
  return structuredClone(demoSkillOptStore[0]);
}

export async function listSkillOptProposals(
  status?: string | null,
  limit = 50,
): Promise<SkillOptProposal[]> {
  if (isTauriRuntime()) {
    return invoke<SkillOptProposal[]>("list_skill_opt_proposals", {
      status: status ?? null,
      limit,
    });
  }
  return structuredClone(
    demoSkillOptStore
      .filter((p) => (!status || status === "all" ? true : p.status === status))
      .slice(0, limit),
  );
}

export async function approveSkillOpt(
  proposalId: string,
): Promise<SkillOptProposal> {
  if (isTauriRuntime()) {
    return invoke<SkillOptProposal>("approve_skill_opt", { proposalId });
  }
  const hit =
    demoSkillOptStore.find((p) => p.id === proposalId) ?? demoSkillOptStore[0];
  hit.status = "approved";
  return structuredClone(hit);
}

export async function rejectSkillOpt(
  proposalId: string,
  reason: string,
): Promise<SkillOptProposal> {
  if (isTauriRuntime()) {
    return invoke<SkillOptProposal>("reject_skill_opt", { proposalId, reason });
  }
  const hit =
    demoSkillOptStore.find((p) => p.id === proposalId) ?? demoSkillOptStore[0];
  hit.status = "rejected";
  hit.rejection_reason = reason;
  return structuredClone(hit);
}

export async function skilloptDistillFromRun(params: {
  workspacePath: string;
  runId?: string | null;
  skillName?: string | null;
  category?: string | null;
  focusHint?: string | null;
}): Promise<SkillOptProposal> {
  if (isTauriRuntime()) {
    return invoke<SkillOptProposal>("skillopt_distill_from_run", {
      workspacePath: params.workspacePath,
      runId: params.runId ?? null,
      skillName: params.skillName ?? null,
      category: params.category ?? null,
      focusHint: params.focusHint ?? null,
    });
  }
  return structuredClone(demoSkillOptStore[0]);
}

export async function searchOnlineSkills(
  query: string,
): Promise<OnlineSkillCandidateDto[]> {
  if (isTauriRuntime()) {
    return invoke<OnlineSkillCandidateDto[]>("search_online_skills", { query });
  }
  const q = query.trim().toLowerCase();
  const base: OnlineSkillCandidateDto[] = [
    {
      name: "skills",
      full_name: "anthropics/skills",
      description: "Official Claude Agent Skills library (security audit, MCP, workflows).",
      url: "https://github.com/anthropics/skills",
      stars: 14200,
      category: "official",
      source: "精选技能市场",
    },
    {
      name: "nuclei-templates",
      full_name: "projectdiscovery/nuclei-templates",
      description: "Community-curated vulnerability scanning & verification templates.",
      url: "https://github.com/projectdiscovery/nuclei-templates",
      stars: 9800,
      category: "web",
      source: "精选技能市场",
    },
    {
      name: "wstg",
      full_name: "OWASP/wstg",
      description: "OWASP Web Security Testing Guide v4.2 playbooks.",
      url: "https://github.com/OWASP/wstg",
      stars: 5600,
      category: "web",
      source: "精选技能市场",
    },
  ];
  return !q
    ? base
    : base.filter((c) => `${c.name} ${c.full_name} ${c.description}`.toLowerCase().includes(q));
}

export async function uploadSkillArchive(
  fileName: string,
  contentBase64: string,
): Promise<SyncPackSummary> {
  if (isTauriRuntime()) {
    return invoke<SyncPackSummary>("upload_skill_archive", {
      fileName,
      contentBase64,
    });
  }
  return {
    source_dir: fileName,
    indexed_count: 1,
    total_in_db: demoState.skills.length + 1,
    elapsed_ms: 12,
    linked_dest: "~/.handler/skills",
  };
}

export async function dispatchToAgent(
  agentId: string,
  prompt: string,
  workspacePath?: string | null,
  modelOverride?: string | null,
): Promise<AgentDispatchResultDto> {
  if (isTauriRuntime()) {
    return invoke<AgentDispatchResultDto>("dispatch_to_agent", {
      agentId,
      prompt,
      workspacePath: workspacePath ?? null,
      modelOverride: modelOverride ?? null,
    });
  }
  const ep = `http://${demoState.gateway_status.listen}/v1`;
  return {
    agent_id: agentId,
    command_preview: `${agentId} -p "${prompt}" --output-format json${modelOverride ? ` --model ${modelOverride}` : ""}`,
    gateway_endpoint: ep,
    env_preview: {
      OPENAI_BASE_URL: ep,
      OPENAI_API_KEY: "handler-local-gateway",
    },
    exit_code: 0,
    output: `[Sapper-v2 Demo Output]\nAgent: ${agentId}\nGateway: ${ep}\nStatus: Verified dispatch simulation.`,
    used_live_cli: false,
  };
}

export async function getRunContextUsage(
  workspacePath: string,
  runId: string,
  maxCtx = 262144,
): Promise<RunContextUsage> {
  if (isTauriRuntime()) {
    return invoke<RunContextUsage>("get_run_context_usage", {
      workspacePath,
      runId,
      maxCtx,
    });
  }
  const graph = demoGraphStore[runId];
  const compactions = demoCompactionMap.get(runId) ?? 0;
  const rawNodes = graph?.nodes.length ?? 0;
  const used = compactions > 0 ? 4200 : Math.max(1200, rawNodes * 6400);
  return {
    run_id: runId,
    used_tokens: used,
    max_ctx: maxCtx,
    usage_ratio: Math.min(1, used / Math.max(4096, maxCtx)),
    main_model_tokens: Math.round(used * 0.55),
    jev_tokens: Math.round(used * 0.15),
    mcp_tokens: Math.round(used * 0.3),
    compaction_count: compactions,
    last_compacted_at: compactions > 0 ? new Date().toISOString() : null,
    auto_compact_threshold: 0.85,
  };
}

export async function compactRunContext(
  workspacePath: string,
  runId: string,
  maxCtx = 262144,
): Promise<CompactRunResultDto> {
  if (isTauriRuntime()) {
    return invoke<CompactRunResultDto>("compact_run_context", {
      workspacePath,
      runId,
      maxCtx,
    });
  }
  const prev = await getRunContextUsage(workspacePath, runId, maxCtx);
  const nextCount = (demoCompactionMap.get(runId) ?? 0) + 1;
  demoCompactionMap.set(runId, nextCount);
  const after = Math.min(prev.used_tokens, 3800);
  return {
    anchor: {
      id: `cmp_demo_${Date.now()}`,
      run_id: runId,
      created_at: new Date().toISOString(),
      before_tokens: prev.used_tokens,
      after_tokens: after,
      folded_node_ids: [],
      preserved_confirmed_ids: [],
      preserved_capability_ids: [],
      retained_recent_ids: [],
      anchor_markdown: "## Graph-Anchored Compaction Checkpoint\n- Preserved all Confirmed findings & capabilities.",
    },
    usage: {
      run_id: runId,
      used_tokens: after,
      max_ctx: maxCtx,
      usage_ratio: Math.min(1, after / Math.max(4096, maxCtx)),
      main_model_tokens: Math.round(after * 0.6),
      jev_tokens: Math.round(after * 0.2),
      mcp_tokens: Math.round(after * 0.2),
      compaction_count: nextCount,
      last_compacted_at: new Date().toISOString(),
      auto_compact_threshold: 0.85,
    },
  };
}

export async function exportRunWriteup(
  workspacePath: string,
  runId: string,
): Promise<ExportWriteupDto> {
  if (isTauriRuntime()) {
    return invoke<ExportWriteupDto>("export_run_writeup", {
      workspacePath,
      runId,
    });
  }
  const graph = demoGraphStore[runId];
  const md = `# Handler Grounded Assessment Report\n\n- **Target**: \`${graph?.run.target ?? "unknown"}\`\n- **Goal**: ${graph?.run.goal ?? ""}\n`;
  return {
    writeup_path: `${workspacePath}/reports/writeup.md`,
    markdown: md,
  };
}

let demoUpdaterSettings: UpdaterSettingsDto = {
  auto_check: true,
  check_interval_minutes: 360,
  channel: "stable",
  auto_download: false,
  mirror_prefix: "",
};

export async function upsertRoutingGroup(
  request: UpsertRoutingGroupRequest,
): Promise<GroupTelemetry[]> {
  if (isTauriRuntime()) {
    return invoke<GroupTelemetry[]>("upsert_routing_group", { request });
  }
  const nextMembers = request.members.map((m, idx) => ({
    id: m.id || `${m.provider || "cli"}:${m.model || m.adapter || idx}:${idx}`,
    kind: m.kind,
    provider: m.provider,
    model: m.model || m.adapter || "",
    is_local: m.provider.includes("local") || m.kind === "cli_agent",
    enabled: true,
    specialties: m.specialties,
    quota_limit: m.quota_limit ?? null,
    quota_used: 0,
    remaining_quota: m.quota_limit ?? null,
    p95_latency_ms: 420,
    total_requests: 0,
    total_errors: 0,
    rate_limited_count: 0,
    cooling_down: false,
    cooldown_remaining_secs: 0,
  }));
  const existing = demoState.routing_groups.find((g) => g.name === request.name);
  if (existing) {
    existing.strategy = request.strategy;
    existing.members = nextMembers;
  } else {
    demoState.routing_groups.push({
      name: request.name,
      strategy: request.strategy,
      members: nextMembers,
    });
  }
  return structuredClone(demoState.routing_groups);
}

export async function deleteRoutingGroup(
  groupName: string,
): Promise<GroupTelemetry[]> {
  if (isTauriRuntime()) {
    return invoke<GroupTelemetry[]>("delete_routing_group", { groupName });
  }
  demoState.routing_groups = demoState.routing_groups.filter(
    (g) => g.name !== groupName,
  );
  return structuredClone(demoState.routing_groups);
}

export async function listSecretAssets(): Promise<SecretAssetDto[]> {
  if (isTauriRuntime()) {
    return invoke<SecretAssetDto[]>("list_secret_assets");
  }
  return structuredClone(demoState.secret_assets);
}

export async function deleteSecretKey(name: string): Promise<SecretAssetDto[]> {
  if (isTauriRuntime()) {
    return invoke<SecretAssetDto[]>("delete_secret_key", { name });
  }
  demoState.secret_assets = demoState.secret_assets.filter((s) => s.name !== name);
  return structuredClone(demoState.secret_assets);
}

export async function getPrivacyConfig(): Promise<PrivacyConfigDto> {
  if (isTauriRuntime()) {
    return invoke<PrivacyConfigDto>("get_privacy_config");
  }
  return structuredClone(demoState.privacy_config);
}

export async function updatePrivacyConfig(
  config: PrivacyConfigDto,
): Promise<PrivacyConfigDto> {
  if (isTauriRuntime()) {
    return invoke<PrivacyConfigDto>("update_privacy_config", { config });
  }
  demoState.privacy_config = structuredClone(config);
  demoState.gateway_status.privacy_masking = config.enabled;
  return structuredClone(demoState.privacy_config);
}

export async function getAboutInfo(): Promise<AboutInfoDto> {
  if (isTauriRuntime()) {
    return invoke<AboutInfoDto>("get_about_info");
  }
  return {
    version: "0.9.0",
    license: "Apache-2.0",
    repo_url: "https://github.com/RockeyRoc/Handler",
    releases_url: "https://github.com/RockeyRoc/Handler/releases",
    issues_url: "https://github.com/RockeyRoc/Handler/issues",
    config_dir: "~/.handler",
    config_path: demoState.config_path,
    log_file_path: "%LOCALAPPDATA%\\Handler\\logs\\app.log",
    gateway_url: `http://${demoState.gateway_status.listen}`,
    updater_settings: structuredClone(demoUpdaterSettings),
    changelog_markdown:
      "## v0.6.0\n- Windows 优先与动态 WSL-as-Host 主机池 + Rust 原生知识库 MCP + Shared Memory + 真四模式 & Orca CLI + 38 内置技能 + Overview 浮层 & 防白屏启动\n\n## v0.5.4\n- 修复独立安装包与 GitHub Release 未启用 `custom-protocol` 导致脱离开发服无法加载前端资源的问题\n- 内嵌默认 `handler.toml` 与全套 `prompts/*.md`，全新机器首次启动自动初始化并写入 `~/.handler/startup_error.log` 诊断日志\n- 修复 Windows NTFS 下 `handler.exe` 与 `Handler.exe` 同目录覆盖冲突：CLI 更名为 `handler-cli.exe`，桌面端固定 `Handler.exe`\n\n## v0.5.3\n- 修复 handler-swarm tmux 会话原子获取 pane_pid、清除生产路径硬编码与全仓 Mutex 中毒安全恢复\n- 加固命令安全守卫并新增 `scripts/clean_workspace.ps1` 构建缓存瘦身工具\n- 过滤 ConPTY/xterm 初始化回显 `[?1;2cS` 乱码、提升 `run_shell` 超时上限至 120s~600s、上下文环形弹窗改为点击固定、新增 `record_wp_step` CTF Writeup 里程碑图谱节点\n- 「+ 新任务」独立会话隔离不进项目区、支持多标签多会话并发运行与精准单会话取消、按会话隔离标靶/目标草稿\n\n## v0.5.2\n- 修复团队空间浮动菜单裁切、侧边栏标题缩写截断与顶栏版本号显示\n- 修复 Windows Host 系统遥测 PowerShell 变量冒号解析错误及 GBK 乱码问题\n- 主机终端升级为真 ConPTY / WSL2 / SSH 交互式 PTY + xterm.js 嵌入式终端（支持实时回显、Tab 补全、上下键历史、Ctrl+C 与调整窗口自适应）\n\n## v0.5.1\n- 零黑框后台进程执行（`CREATE_NO_WINDOW`）\n- 三级记忆引擎（`session_messages` / `core_state_blocks` / `agent_messages`）与真实活跃 Token 统计\n- 持久 WSL2 & SSH 终端执行池（<20ms）+ 「主机」管理页（DPAPI 私钥 & `~/.ssh/config` 同步）\n- Magpie 双模式无侵入接入与一键断开无损还原",
  };
}

export async function updateUpdaterSettings(
  settings: UpdaterSettingsDto,
): Promise<UpdaterSettingsDto> {
  if (isTauriRuntime()) {
    return invoke<UpdaterSettingsDto>("update_updater_settings", { settings });
  }
  demoUpdaterSettings = structuredClone(settings);
  return structuredClone(demoUpdaterSettings);
}

export async function checkForUpdates(): Promise<UpdateCheckResultDto> {
  if (isTauriRuntime()) {
    return invoke<UpdateCheckResultDto>("check_for_updates");
  }
  if (demoState.gateway_status.egress_locked) {
    return {
      status: "skipped_offline",
      skipped_offline: true,
      current_version: "0.9.0",
      latest_version: null,
      release_notes: null,
      download_url: null,
      asset_name: null,
      html_url: null,
      message: "断网锁已开启，已静默跳过在线更新检查。",
    };
  }
  return {
    status: "up_to_date",
    skipped_offline: false,
    current_version: "0.9.0",
    latest_version: "0.9.0",
    release_notes: "当前已是最新稳定版本 v0.9.0。",
    download_url: null,
    asset_name: null,
    html_url: "https://github.com/RockeyRoc/Handler/releases",
    message: "已是最新版本 (v0.9.0)。",
  };
}

export async function downloadReleaseUpdate(
  downloadUrl: string,
  assetName: string,
  version: string,
): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>("download_release_update", {
      downloadUrl,
      assetName,
      version,
    });
  }
  return `~/.handler/updates/${assetName}`;
}

export async function openLocalPath(path: string): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("open_local_path", { path });
  }
}

export async function openExternalUrl(url: string): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("open_external_url", { url });
  }
  window.open(url, "_blank", "noopener,noreferrer");
}

export async function subscribeUpdateProgress(
  handler: (ev: UpdateDownloadProgressEvent) => void,
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<UpdateDownloadProgressEvent>("handler://update-progress", (e) =>
      handler(e.payload),
    );
  }
  return () => {};
}

export async function subscribeContextUpdated(
  handler: (usage: RunContextUsage) => void,
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<RunContextUsage>("handler://context-updated", (e) =>
      handler(e.payload),
    );
  }
  return () => {};
}

export async function subscribeRunWorkspaceBound(
  handler: (payload: { run_id: string; workspace_path: string; title?: string }) => void,
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<{ run_id: string; workspace_path: string; title?: string }>(
      "handler://run-workspace-bound",
      (e) => handler(e.payload),
    );
  }
  return () => {};
}

export async function openHostPtySession(
  hostId: string,
  cols: number,
  rows: number,
): Promise<HostPtyOpenResultDto> {
  if (isTauriRuntime()) {
    return invoke<HostPtyOpenResultDto>("open_host_pty_session", {
      hostId,
      cols,
      rows,
    });
  }
  const msg = `[demo PTY attached to ${hostId} (${cols}x${rows})]\r\n$ `;
  const bytes = new TextEncoder().encode(msg);
  let bin = "";
  for (const b of bytes) bin += String.fromCharCode(b);
  return {
    host_id: hostId,
    shell_label: hostId === "host_local" ? "ConPTY PowerShell (Demo)" : `PTY (${hostId})`,
    reused: false,
    scrollback_b64: btoa(bin),
  };
}

export async function writeHostPty(hostId: string, data: string): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("write_host_pty", { hostId, data });
  }
}

export async function resizeHostPty(
  hostId: string,
  cols: number,
  rows: number,
): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("resize_host_pty", { hostId, cols, rows });
  }
}

export async function closeHostPtySession(hostId: string): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("close_host_pty_session", { hostId });
  }
}

export async function subscribeHostPtyOutput(
  handler: (ev: HostPtyOutputEvent) => void,
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<HostPtyOutputEvent>("handler://host-pty-output", (e) =>
      handler(e.payload),
    );
  }
  return () => {};
}

export async function subscribeHostPtyExit(
  handler: (ev: HostPtyExitEvent) => void,
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<HostPtyExitEvent>("handler://host-pty-exit", (e) =>
      handler(e.payload),
    );
  }
  return () => {};
}

export async function detectWindowsShells(): Promise<WindowsShellAvailability[]> {
  if (isTauriRuntime()) {
    return invoke<WindowsShellAvailability[]>("detect_windows_shells");
  }
  return [
    {
      kind: "power_shell",
      id: "power_shell",
      label: "PowerShell",
      installed: true,
      binary_path: "powershell.exe",
      install_hint: "Windows 内置 PowerShell",
    },
    {
      kind: "cmd",
      id: "cmd",
      label: "命令提示符",
      installed: true,
      binary_path: "cmd.exe",
      install_hint: "Windows 内置 cmd.exe",
    },
    {
      kind: "git_bash",
      id: "git_bash",
      label: "git bash",
      installed: false,
      binary_path: null,
      install_hint: "请安装 Git for Windows",
    },
  ];
}

export async function getHostPoolConfig(): Promise<HostPoolConfigDto> {
  if (isTauriRuntime()) {
    return invoke<HostPoolConfigDto>("get_host_pool_config");
  }
  return {
    windows_shell: "power_shell",
    wsl_as_host_enabled: true,
    local_hostname: "handler-local-host",
  };
}

export async function setWindowsShell(shell: string): Promise<HostOverviewDto[]> {
  if (isTauriRuntime()) {
    return invoke<HostOverviewDto[]>("set_windows_shell", { shell });
  }
  return structuredClone(demoHostsStore);
}

export async function setWslAsHostEnabled(enabled: boolean): Promise<HostPoolConfigDto> {
  if (isTauriRuntime()) {
    return invoke<HostPoolConfigDto>("set_wsl_as_host_enabled", { enabled });
  }
  return {
    windows_shell: "power_shell",
    wsl_as_host_enabled: enabled,
    local_hostname: "handler-local-host",
  };
}

export async function listWslDistros(): Promise<WslProbeReport> {
  if (isTauriRuntime()) {
    return invoke<WslProbeReport>("list_wsl_distros");
  }
  return { wsl_available: false, distros: [], error: null };
}

export async function upsertWslHost(
  request: UpsertWslHostRequest,
): Promise<HostOverviewDto[]> {
  if (isTauriRuntime()) {
    return invoke<HostOverviewDto[]>("upsert_wsl_host", { request });
  }
  return structuredClone(demoHostsStore);
}

export async function deleteWslHost(hostId: string): Promise<HostOverviewDto[]> {
  if (isTauriRuntime()) {
    return invoke<HostOverviewDto[]>("delete_wsl_host", { hostId });
  }
  return structuredClone(demoHostsStore);
}

export async function startWslHost(hostId: string): Promise<HostOverviewDto[]> {
  if (isTauriRuntime()) {
    return invoke<HostOverviewDto[]>("start_wsl_host", { hostId });
  }
  return structuredClone(demoHostsStore);
}

export async function kbGetState(): Promise<KbStateDto> {
  if (isTauriRuntime()) {
    return invoke<KbStateDto>("kb_get_state");
  }
  return {
    active_root: "~/.handler/kb",
    mounted_roots: ["~/.handler/kb"],
    total_entries: 1,
    categories: [{ category: "01-Web", count: 1 }],
    tags: [{ tag: "sqli", count: 1 }],
  };
}

export async function kbSetRoot(rootPath: string): Promise<KbRebuildReport> {
  if (isTauriRuntime()) {
    return invoke<KbRebuildReport>("kb_set_root", { rootPath });
  }
  return {
    indexed_entries: 1,
    duration_ms: 5,
    offline_html_rebuilt: false,
    writeups_exported: 0,
    warnings: [],
  };
}

export async function kbListEntries(
  category?: string | null,
  tag?: string | null,
  limit = 150,
): Promise<KbEntrySummary[]> {
  if (isTauriRuntime()) {
    return invoke<KbEntrySummary[]>("kb_list_entries", { category, tag, limit });
  }
  return [];
}

export async function kbSearch(
  query: string,
  category?: string | null,
  tags?: string[] | null,
  limit = 20,
): Promise<KbSearchHit[]> {
  if (isTauriRuntime()) {
    return invoke<KbSearchHit[]>("kb_search", { query, category, tags, limit });
  }
  return [];
}

export async function kbRead(
  path: string,
  offset = 0,
  limit = 24000,
): Promise<KbReadResult> {
  if (isTauriRuntime()) {
    return invoke<KbReadResult>("kb_read", { path, offset, limit });
  }
  return {
    path,
    title: path,
    category: "01-Web",
    tags: [],
    content: "# Demo Entry",
    offset: 0,
    next_offset: null,
    total_chars: 12,
    source: {},
    untrusted_content: true,
  };
}

export async function kbCreate(
  category: string,
  title: string,
  tags: string[],
  content: string,
  subpath?: string | null,
): Promise<KbEntrySummary> {
  if (isTauriRuntime()) {
    return invoke<KbEntrySummary>("kb_create", {
      category,
      title,
      tags,
      content,
      subpath: subpath ?? null,
    });
  }
  return {
    id: "demo",
    path: `${category}/${title}.md`,
    category,
    title,
    tags,
    mtime_ms: Date.now(),
    size_bytes: content.length,
  };
}

export async function kbUpdate(
  path: string,
  content?: string | null,
  tags?: string[] | null,
): Promise<KbEntrySummary> {
  if (isTauriRuntime()) {
    return invoke<KbEntrySummary>("kb_update", { path, content, tags });
  }
  return {
    id: "demo",
    path,
    category: "01-Web",
    title: path,
    tags: tags ?? [],
    mtime_ms: Date.now(),
    size_bytes: content?.length ?? 0,
  };
}

export async function kbDelete(path: string, softDelete = true): Promise<unknown> {
  if (isTauriRuntime()) {
    return invoke("kb_delete", { path, softDelete });
  }
  return { deleted: true, soft_delete: softDelete, path };
}

export async function kbRebuildIndex(
  rebuildOfflineHtml = false,
): Promise<KbRebuildReport> {
  if (isTauriRuntime()) {
    return invoke<KbRebuildReport>("kb_rebuild_index", { rebuildOfflineHtml });
  }
  return {
    indexed_entries: 1,
    duration_ms: 5,
    offline_html_rebuilt: rebuildOfflineHtml,
    writeups_exported: 0,
    warnings: [],
  };
}

export async function memoryList(
  scope?: string | null,
  projectId?: string | null,
  limit = 50,
): Promise<SharedMemoryRecord[]> {
  if (isTauriRuntime()) {
    return invoke<SharedMemoryRecord[]>("memory_list", {
      scope: scope ?? null,
      projectId: projectId ?? null,
      limit,
    });
  }
  return [];
}

export async function memorySearch(
  query: string,
  scope?: string | null,
  kind?: string | null,
  projectId?: string | null,
  limit = 20,
): Promise<SharedMemorySearchHit[]> {
  if (isTauriRuntime()) {
    return invoke<SharedMemorySearchHit[]>("memory_search", {
      query,
      scope: scope ?? null,
      kind: kind ?? null,
      projectId: projectId ?? null,
      limit,
    });
  }
  return [];
}

export async function memoryRead(slug: string): Promise<MemoryReadStatus> {
  if (isTauriRuntime()) {
    return invoke<MemoryReadStatus>("memory_read", { slug });
  }
  return { Unknown: { slug, reason: "browser mock mode" } };
}

export async function memoryWrite(
  request: SharedMemoryWriteRequest,
): Promise<SharedMemoryRecord> {
  if (isTauriRuntime()) {
    return invoke<SharedMemoryRecord>("memory_write", { request });
  }
  return {
    slug: request.slug || "demo-note",
    scope: request.scope,
    project_id: request.project_id ?? null,
    agent_id: request.agent_id ?? null,
    kind: request.kind,
    title: request.title,
    file_path: "memory/demo-note.md",
    tags: request.tags ?? [],
    verdict: request.verdict ?? null,
    evidence_path: request.evidence_path ?? null,
    pinned: Boolean(request.pinned),
    strength: 1,
    access_count: 1,
    updated_at: Math.floor(Date.now() / 1000),
    last_accessed_at: Math.floor(Date.now() / 1000),
    links: [],
    gate_downgraded: false,
    gate_note: null,
  };
}

export async function memoryDelete(slug: string): Promise<boolean> {
  if (isTauriRuntime()) {
    return invoke<boolean>("memory_delete", { slug });
  }
  return true;
}

export async function memoryLink(
  fromSlug: string,
  toSlug: string,
): Promise<string[]> {
  if (isTauriRuntime()) {
    return invoke<string[]>("memory_link", { fromSlug, toSlug });
  }
  return [toSlug];
}

export async function memoryGetEmbeddingConfig(): Promise<EmbeddingConfig> {
  if (isTauriRuntime()) {
    return invoke<EmbeddingConfig>("memory_get_embedding_config");
  }
  return { enabled: false, base_url: "", api_key: "", model: "text-embedding-3-small" };
}

export interface EmbeddingSyncReportDto {
  connected: boolean;
  enabled: boolean;
  model: string;
  dim: number;
  indexed: number;
  skipped: number;
  total: number;
  latency_ms: number;
  error?: string | null;
}

export async function memoryUpdateEmbeddingConfig(
  config: EmbeddingConfig,
): Promise<EmbeddingConfig> {
  if (isTauriRuntime()) {
    return invoke<EmbeddingConfig>("memory_update_embedding_config", { config });
  }
  return config;
}

export async function memoryTestAndSyncEmbeddings(
  config?: EmbeddingConfig,
): Promise<EmbeddingSyncReportDto> {
  if (isTauriRuntime()) {
    return invoke<EmbeddingSyncReportDto>("memory_test_and_sync_embeddings", {
      config: config ?? null,
    });
  }
  return {
    connected: false,
    enabled: Boolean(config?.enabled),
    model: config?.model ?? "",
    dim: 0,
    indexed: 0,
    skipped: 0,
    total: 0,
    latency_ms: 0,
    error: "预览模式无法调用本地向量同步",
  };
}

export async function readProjectInstructions(
  workspacePath: string,
): Promise<ProjectInstructionsDto> {
  if (isTauriRuntime()) {
    return invoke<ProjectInstructionsDto>("read_project_instructions", { workspacePath });
  }
  return { workspace_path: workspacePath, agents_md_path: `${workspacePath}/AGENTS.md`, content: "" };
}

export async function writeProjectInstructions(
  workspacePath: string,
  content: string,
): Promise<ProjectInstructionsDto> {
  if (isTauriRuntime()) {
    return invoke<ProjectInstructionsDto>("write_project_instructions", {
      workspacePath,
      content,
    });
  }
  return { workspace_path: workspacePath, agents_md_path: `${workspacePath}/AGENTS.md`, content };
}

export async function answerPermission(
  requestId: string,
  decision: PermissionDecisionKind,
): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("answer_permission", { requestId, decision });
  }
}

export async function subscribePermissionRequested(
  handler: (ev: PermissionRequestEvent) => void,
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<PermissionRequestEvent>("handler://permission-requested", (e) =>
      handler(e.payload),
    );
  }
  return () => {};
}

export async function listOrchestrationRuns(limit = 30): Promise<OrchestrationRun[]> {
  if (isTauriRuntime()) {
    return invoke<OrchestrationRun[]>("list_orchestration_runs", { limit });
  }
  return [];
}

export async function listSubagents(runId?: string | null): Promise<SubagentSummaryDto[]> {
  if (isTauriRuntime()) {
    return invoke<SubagentSummaryDto[]>("list_subagents", { runId: runId ?? null });
  }
  return [];
}

export async function getSubagentParts(dispatchId: string): Promise<SubagentPartsDto> {
  if (isTauriRuntime()) {
    return invoke<SubagentPartsDto>("get_subagent_parts", { dispatchId });
  }
  return {
    dispatch_id: dispatchId,
    worker_id: "worker-1",
    role: "Specialist",
    objective: "Demo inspection",
    summary: "Browser mock mode",
    evidence_path: null,
    bounce_count: 0,
    steps: [],
  };
}

export async function listPendingGates(runId?: string | null): Promise<OrchestrationGate[]> {
  if (isTauriRuntime()) {
    return invoke<OrchestrationGate[]>("list_pending_gates", { runId: runId ?? null });
  }
  return [];
}

export async function resolveDecisionGate(
  request: ResolveGateRequest,
): Promise<OrchestrationGate> {
  if (isTauriRuntime()) {
    return invoke<OrchestrationGate>("resolve_decision_gate", { request });
  }
  throw new Error("Tauri runtime required");
}

export async function listBuiltinSkillCatalog(): Promise<BuiltinSkillCatalogItem[]> {
  if (isTauriRuntime()) {
    return invoke<BuiltinSkillCatalogItem[]>("list_builtin_skill_catalog");
  }
  return [];
}

export async function signalFrontendReady(): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("signal_frontend_ready").catch(() => {});
  }
}

// ---- Scoped PTY & Workspace File Reader ----

export async function openScopedPtySession(
  sessionKey: string,
  hostId: string,
  cwd?: string | null,
  cols = 100,
  rows = 28,
): Promise<HostPtyOpenResultDto> {
  if (isTauriRuntime()) {
    return invoke<HostPtyOpenResultDto>("open_scoped_pty_session", {
      sessionKey,
      hostId,
      cwd: cwd ?? null,
      cols,
      rows,
    });
  }
  return {
    host_id: sessionKey,
    shell_label: "Browser Demo PTY",
    reused: false,
    scrollback_b64: "",
  };
}

export async function readWorkspaceFile(
  workspacePath: string,
  relPath: string,
  maxBytes = 131_072,
): Promise<EvidencePreviewDto> {
  if (isTauriRuntime()) {
    return invoke<EvidencePreviewDto>("read_workspace_file", {
      workspacePath,
      relPath,
      maxBytes,
    });
  }
  return {
    path: relPath,
    exists: true,
    content: `// Preview of ${relPath}`,
    truncated: false,
    total_bytes: 32,
  };
}

export interface WorkspaceBinaryPreviewDto {
  path: string;
  exists: boolean;
  mime_type: string;
  base64: string;
  truncated: boolean;
  total_bytes: number;
}

export async function readWorkspaceFileBinary(
  workspacePath: string,
  relPath: string,
  maxBytes = 24 * 1024 * 1024,
): Promise<WorkspaceBinaryPreviewDto> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceBinaryPreviewDto>("read_workspace_file_binary", {
      workspacePath,
      relPath,
      maxBytes,
    });
  }
  return {
    path: relPath,
    exists: false,
    mime_type: "application/octet-stream",
    base64: "",
    truncated: false,
    total_bytes: 0,
  };
}

// ---- Skills Center v2 ----

export async function skillsList(params?: {
  query?: string | null;
  category?: string | null;
  stage?: string | null;
  envFilter?: string | null;
  installedOnly?: boolean;
  featuredOnly?: boolean;
  offlineOnly?: boolean;
}): Promise<SkillListResponseDto> {
  if (isTauriRuntime()) {
    return invoke<SkillListResponseDto>("skills_list", {
      query: params?.query ?? null,
      category: params?.category ?? null,
      stage: params?.stage ?? null,
      envFilter: params?.envFilter ?? null,
      installedOnly: params?.installedOnly ?? false,
      featuredOnly: params?.featuredOnly ?? false,
      offlineOnly: params?.offlineOnly ?? false,
    });
  }
  return {
    items: [],
    total_unique: 0,
    installed_count: 0,
    featured_count: 0,
    category_counts: {},
  };
}

export async function skillsGetDetail(slug: string): Promise<SkillDetailDto> {
  if (isTauriRuntime()) {
    return invoke<SkillDetailDto>("skills_get_detail", { slug });
  }
  throw new Error("Tauri runtime required");
}

export async function skillsReadFile(
  slug: string,
  relPath: string,
): Promise<SkillFileContentDto> {
  if (isTauriRuntime()) {
    return invoke<SkillFileContentDto>("skills_read_file", { slug, relPath });
  }
  throw new Error("Tauri runtime required");
}

export async function skillsInstall(slug: string): Promise<SkillListItemDto> {
  if (isTauriRuntime()) {
    return invoke<SkillListItemDto>("skills_install", { slug });
  }
  throw new Error("Tauri runtime required");
}

export async function skillsSetEnabled(
  slug: string,
  enabled: boolean,
): Promise<SkillListItemDto> {
  if (isTauriRuntime()) {
    return invoke<SkillListItemDto>("skills_set_enabled", { slug, enabled });
  }
  throw new Error("Tauri runtime required");
}

export async function skillsUninstall(slug: string): Promise<boolean> {
  if (isTauriRuntime()) {
    return invoke<boolean>("skills_uninstall", { slug });
  }
  throw new Error("Tauri runtime required");
}

export async function skillsAuditOne(slug: string): Promise<SkillSecurityAuditDto> {
  if (isTauriRuntime()) {
    return invoke<SkillSecurityAuditDto>("skills_audit_one", { slug });
  }
  throw new Error("Tauri runtime required");
}

export async function skillsShSearch(query: string): Promise<SkillsShCandidateDto[]> {
  if (isTauriRuntime()) {
    return invoke<SkillsShCandidateDto[]>("skills_sh_search", { query });
  }
  return [];
}

export async function skillsShInstall(
  source: string,
  skillId: string,
  displayName?: string | null,
): Promise<SkillDetailDto> {
  if (isTauriRuntime()) {
    return invoke<SkillDetailDto>("skills_sh_install", {
      source,
      skillId,
      displayName: displayName ?? null,
    });
  }
  throw new Error("Tauri runtime required");
}

export async function skillsTriggerOpt(
  workspacePath: string,
  runId: string | null,
  slug: string,
): Promise<SkillOptProposal> {
  if (isTauriRuntime()) {
    return invoke<SkillOptProposal>("skills_trigger_opt", {
      workspacePath,
      runId,
      slug,
    });
  }
  throw new Error("Tauri runtime required");
}

// ---- Docker Workbench ----

export async function dockerGetOverview(): Promise<DockerOverviewDto> {
  if (isTauriRuntime()) {
    return invoke<DockerOverviewDto>("docker_get_overview");
  }
  return {
    available: false,
    version: null,
    error: "Browser demo mode",
    work_root: "~/.handler/ctf_work",
    slots: [],
    challenge_images: [],
    managed_containers: [],
    active_sessions: [],
  };
}

export async function dockerSetWorkRoot(newRoot: string): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>("docker_set_work_root", { newRoot });
  }
  return newRoot;
}

export async function dockerUpsertSlot(
  request: DockerUpsertSlotRequest,
): Promise<DockerToolSlotRecord[]> {
  if (isTauriRuntime()) {
    return invoke<DockerToolSlotRecord[]>("docker_upsert_slot", { request });
  }
  return [];
}

export async function dockerPullSlotImage(imageRef: string): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>("docker_pull_slot_image", { imageRef });
  }
  return "pulled";
}

export async function dockerImportArchive(
  archivePath: string,
): Promise<DockerArchiveImportResult> {
  if (isTauriRuntime()) {
    return invoke<DockerArchiveImportResult>("docker_import_archive", {
      archivePath,
    });
  }
  throw new Error("Tauri runtime required");
}

export async function subscribeDockerImportProgress(
  handler: (ev: { done_bytes: number; total_bytes: number; percent: number }) => void,
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<{ done_bytes: number; total_bytes: number; percent: number }>(
      "handler://docker-import-progress",
      (e) => handler(e.payload),
    );
  }
  return () => {};
}

export async function dockerSessionStart(
  slotOrImage: string,
  workdirRel?: string | null,
  network?: string | null,
): Promise<DockerSessionRecord> {
  if (isTauriRuntime()) {
    return invoke<DockerSessionRecord>("docker_session_start", {
      slotOrImage,
      workdirRel: workdirRel ?? null,
      network: network ?? null,
    });
  }
  throw new Error("Tauri runtime required");
}

export async function dockerSessionStop(sessionId: string): Promise<unknown> {
  if (isTauriRuntime()) {
    return invoke("docker_session_stop", { sessionId });
  }
  return {};
}

export async function dockerOpenPty(params: {
  sessionKey: string;
  containerId?: string | null;
  slotOrImage?: string | null;
  workdirRel?: string | null;
  shell?: string | null;
  cols?: number;
  rows?: number;
}): Promise<HostPtyOpenResultDto> {
  if (isTauriRuntime()) {
    return invoke<HostPtyOpenResultDto>("docker_open_pty", {
      sessionKey: params.sessionKey,
      containerId: params.containerId ?? null,
      slotOrImage: params.slotOrImage ?? null,
      workdirRel: params.workdirRel ?? null,
      shell: params.shell ?? null,
      cols: params.cols ?? 100,
      rows: params.rows ?? 28,
    });
  }
  return {
    host_id: params.sessionKey,
    shell_label: "Docker Demo PTY",
    reused: false,
    scrollback_b64: "",
  };
}

export async function dockerKillContainer(containerId: string): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("docker_kill_container", { containerId });
  }
}

export async function dockerRemoveImage(imageRef: string): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("docker_remove_image", { imageRef });
  }
}

// ---- KB v2 & CVE Settings ----

export async function kbGetTree(
  relDir?: string | null,
  depth = 4,
): Promise<KbTreeNode[]> {
  if (isTauriRuntime()) {
    return invoke<KbTreeNode[]>("kb_get_tree", {
      relDir: relDir ?? null,
      depth,
    });
  }
  return [];
}

export async function kbPasteImage(
  docRelPath: string,
  ext: string,
  contentBase64: string,
): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>("kb_paste_image", {
      docRelPath,
      ext,
      contentBase64,
    });
  }
  return "assets/img_demo.png";
}

export async function cveGetSettings(): Promise<CveSettingsDto> {
  if (isTauriRuntime()) {
    return invoke<CveSettingsDto>("cve_get_settings");
  }
  return { enabled: true, has_nvd_api_key: false, has_github_token: false };
}

export async function cveSetSettings(
  request: UpdateCveSettingsRequest,
): Promise<CveSettingsDto> {
  if (isTauriRuntime()) {
    return invoke<CveSettingsDto>("cve_set_settings", { request });
  }
  return {
    enabled: request.enabled,
    has_nvd_api_key: Boolean(request.nvd_api_key),
    has_github_token: Boolean(request.github_token),
  };
}

export async function writeWorkspaceFile(
  workspacePath: string,
  relPath: string,
  content: string,
): Promise<WorkspaceFileDto> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceFileDto>("write_workspace_file", {
      workspacePath,
      relPath,
      content,
    });
  }
  return {
    name: relPath.split("/").pop() || relPath,
    relative_path: relPath,
    is_dir: false,
    size_bytes: content.length,
  };
}

export async function createWorkspaceEntry(
  workspacePath: string,
  relPath: string,
  isDir: boolean,
): Promise<WorkspaceFileDto> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceFileDto>("create_workspace_entry", {
      workspacePath,
      relPath,
      isDir,
    });
  }
  return {
    name: relPath.split("/").pop() || relPath,
    relative_path: relPath,
    is_dir: isDir,
    size_bytes: 0,
  };
}

export async function readAboutFile(
  kind: "config" | "log",
): Promise<[string, string]> {
  if (isTauriRuntime()) {
    return invoke<[string, string]>("read_about_file", { kind });
  }
  return [kind, ""];
}

export async function saveAboutFile(
  kind: "config" | "log",
  content: string,
): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>("save_about_file", { kind, content });
  }
  return kind;
}

export async function updateAboutPaths(params: {
  configDir?: string | null;
  configPath?: string | null;
  logFilePath?: string | null;
}): Promise<AboutInfoDto> {
  if (isTauriRuntime()) {
    return invoke<AboutInfoDto>("update_about_paths", {
      configDir: params.configDir ?? null,
      configPath: params.configPath ?? null,
      logFilePath: params.logFilePath ?? null,
    });
  }
  return getAboutInfo();
}

// ---- v0.6.1 6-Dim Model Persistence, JEV Default Mode & Run Observability ----

export async function updateSessionModelState(
  request: UpdateSessionModelStateRequest,
): Promise<RunRecord> {
  if (isTauriRuntime()) {
    return invoke<RunRecord>("update_session_model_state", { request });
  }
  return {
    id: request.run_id,
    target: "",
    goal: "",
    mode: "offline_solo",
    model_profile: request.model_id ?? "auto",
    status: "completed",
    created_at: new Date().toISOString(),
    model_id: request.model_id ?? null,
    subagent_model_id: request.subagent_model_id ?? null,
    effort: request.effort ?? null,
    context_tier: request.context_tier ?? null,
    execution_mode: request.mode ?? null,
    jev_guard_mode: request.jev_guard_mode ?? "request_review",
  };
}

export async function setDefaultJevGuardMode(mode: JevGuardMode): Promise<JevGuardMode> {
  if (isTauriRuntime()) {
    return invoke<JevGuardMode>("set_default_jev_guard_mode", { mode });
  }
  return mode;
}

export async function getRunObservability(
  workspacePath: string,
  runId: string,
): Promise<RunObservabilityDto> {
  if (isTauriRuntime()) {
    return invoke<RunObservabilityDto>("get_run_observability", {
      workspacePath,
      runId,
    });
  }
  return { run_id: runId, capabilities: [], steps: [] };
}

export async function listRunBackgroundTasks(
  runId: string,
): Promise<BackgroundTaskDto[]> {
  if (!runId) return [];
  if (isTauriRuntime()) {
    return invoke<BackgroundTaskDto[]>("list_run_background_tasks", { runId });
  }
  return [];
}

export async function startRunBackgroundTask(params: {
  workspacePath: string;
  runId: string;
  hostEnv?: string | null;
  title?: string | null;
  command: string;
  timeoutSecs?: number | null;
}): Promise<BackgroundTaskDto> {
  if (isTauriRuntime()) {
    return invoke<BackgroundTaskDto>("start_run_background_task", {
      workspacePath: params.workspacePath,
      runId: params.runId,
      hostEnv: params.hostEnv ?? null,
      title: params.title ?? null,
      command: params.command,
      timeoutSecs: params.timeoutSecs ?? null,
    });
  }
  return {
    id: `bg_${Date.now()}`,
    run_id: params.runId,
    workspace_path: params.workspacePath,
    title: params.title || params.command.slice(0, 40),
    kind: "shell",
    command: params.command,
    status: "completed",
    output_preview: "[Demo mode background task]",
    log_path: null,
    exit_code: 0,
    started_at: Math.floor(Date.now() / 1000),
    finished_at: Math.floor(Date.now() / 1000),
    elapsed_ms: 120,
  };
}

export async function getBackgroundTaskOutput(taskId: string): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>("get_background_task_output", { taskId });
  }
  return "";
}

export async function cancelBackgroundTask(taskId: string): Promise<void> {
  if (isTauriRuntime()) {
    await invoke<void>("cancel_background_task", { taskId });
  }
}

export async function subscribeSubagentsUpdated(
  handler: (payload: { run_id: string }) => void,
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<{ run_id: string }>("handler://subagents-updated", (e) =>
      handler(e.payload),
    );
  }
  return () => {};
}

export async function subscribeBackgroundTasksUpdated(
  handler: (payload: { run_id: string; tasks: BackgroundTaskDto[] }) => void,
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<{ run_id: string; tasks: BackgroundTaskDto[] }>(
      "handler://background-tasks-updated",
      (e) => handler(e.payload),
    );
  }
  return () => {};
}

export async function injectRunUserMessage(
  workspacePath: string,
  runId: string,
  content: string,
): Promise<InjectedUserMessageDto> {
  if (isTauriRuntime()) {
    return invoke<InjectedUserMessageDto>("inject_run_user_message", {
      workspacePath,
      runId,
      content,
    });
  }
  return {
    id: `inj_${Date.now()}`,
    run_id: runId,
    content,
    created_at: new Date().toISOString(),
  };
}

export async function listPendingUserInjections(
  runId: string,
): Promise<InjectedUserMessageDto[]> {
  if (!runId) return [];
  if (isTauriRuntime()) {
    return invoke<InjectedUserMessageDto[]>("list_pending_user_injections", {
      runId,
    });
  }
  return [];
}

export async function subscribeUserInjectionUpdated(
  handler: (payload: {
    run_id: string;
    pending: InjectedUserMessageDto[];
    consumed?: InjectedUserMessageDto | null;
  }) => void,
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<{
      run_id: string;
      pending: InjectedUserMessageDto[];
      consumed?: InjectedUserMessageDto | null;
    }>("handler://user-injection-updated", (e) => handler(e.payload));
  }
  return () => {};
}

// ---- v0.6.4 Kali Store Tool Packs & Tool Installer ----

export async function listKaliToolPacks(): Promise<KaliToolPackDto[]> {
  if (isTauriRuntime()) {
    return invoke<KaliToolPackDto[]>("list_kali_tool_packs");
  }
  return [];
}

export async function installSecurityTool(
  toolId: string,
  preferredChannel?: string | null,
): Promise<ToolInstallResultDto> {
  if (isTauriRuntime()) {
    return invoke<ToolInstallResultDto>("install_security_tool", {
      toolId,
      preferredChannel: preferredChannel ?? null,
    });
  }
  throw new Error("Tauri runtime required");
}

export async function installKaliToolPack(
  packId: string,
  selectedIds: string[],
): Promise<ToolInstallResultDto> {
  if (isTauriRuntime()) {
    return invoke<ToolInstallResultDto>("install_kali_tool_pack", {
      packId,
      selectedIds,
    });
  }
  throw new Error("Tauri runtime required");
}

export async function cancelToolInstall(): Promise<boolean> {
  if (isTauriRuntime()) {
    return invoke<boolean>("cancel_tool_install");
  }
  return false;
}

export async function subscribeToolInstallProgress(
  handler: (payload: ToolInstallProgressEvent) => void,
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<ToolInstallProgressEvent>("handler://tool-install-progress", (e) =>
      handler(e.payload),
    );
  }
  return () => {};
}

// ---- v0.6.4 Magpie-Style MCP Bus ----

export async function mcpBusGetState(): Promise<McpBusStateDto> {
  if (isTauriRuntime()) {
    return invoke<McpBusStateDto>("mcp_bus_get_state");
  }
  return {
    router_enabled: false,
    router_mode: "global_write",
    router_http_endpoint: "http://127.0.0.1:6520/mcp",
    router_stdio_command: "handler-cli mcp-proxy --url http://127.0.0.1:6520/mcp",
    wired_agents: [],
    library: [],
    discover: [],
    call_stats_7d: [],
    recent_logs: [],
  };
}

export async function mcpRouterToggle(
  enabled: boolean,
  mode?: string | null,
): Promise<McpBusStateDto> {
  if (isTauriRuntime()) {
    return invoke<McpBusStateDto>("mcp_router_toggle", {
      enabled,
      mode: mode ?? null,
    });
  }
  throw new Error("Tauri runtime required");
}

export async function mcpLibraryToggle(
  id: string,
  enabled: boolean,
): Promise<McpBusStateDto> {
  if (isTauriRuntime()) {
    return invoke<McpBusStateDto>("mcp_library_toggle", { id, enabled });
  }
  throw new Error("Tauri runtime required");
}

export async function mcpLibrarySetAgents(
  id: string,
  allowedAgents: string[],
): Promise<McpBusStateDto> {
  if (isTauriRuntime()) {
    return invoke<McpBusStateDto>("mcp_library_set_agents", { id, allowedAgents });
  }
  throw new Error("Tauri runtime required");
}

export async function mcpLibraryProbe(id: string): Promise<McpLibraryProbeResultDto> {
  if (isTauriRuntime()) {
    return invoke<McpLibraryProbeResultDto>("mcp_library_probe", { id });
  }
  throw new Error("Tauri runtime required");
}

export async function mcpLibraryDelete(id: string): Promise<McpBusStateDto> {
  if (isTauriRuntime()) {
    return invoke<McpBusStateDto>("mcp_library_delete", { id });
  }
  throw new Error("Tauri runtime required");
}

export async function mcpLibraryUpdate(
  req: import("../types/handler").McpLibraryUpdateRequest,
): Promise<McpBusStateDto> {
  if (isTauriRuntime()) {
    return invoke<McpBusStateDto>("mcp_library_update", { req });
  }
  throw new Error("Tauri runtime required");
}

export async function mcpLibrarySwitchDocker(
  id: string,
  useDocker: boolean,
  pullImage = true,
): Promise<McpBusStateDto> {
  if (isTauriRuntime()) {
    return invoke<McpBusStateDto>("mcp_library_switch_docker", {
      id,
      useDocker,
      pullImage,
    });
  }
  throw new Error("Tauri runtime required");
}

export async function mcpPreflightDiscover(id: string): Promise<McpPreflightCheckDto> {
  if (isTauriRuntime()) {
    return invoke<McpPreflightCheckDto>("mcp_preflight_discover", { id });
  }
  throw new Error("Tauri runtime required");
}

export async function mcpInstallDiscover(
  req: McpInstallDiscoverRequest,
): Promise<McpBusStateDto> {
  if (isTauriRuntime()) {
    return invoke<McpBusStateDto>("mcp_install_discover", { req });
  }
  throw new Error("Tauri runtime required");
}

// ---- v0.6.7 Master Asset Graph, Composer Attachments & KB Self-Evolution Bridge ----

const emptyAssetSummary = (): AssetGraphSummary => ({
  critical_count: 0,
  high_count: 0,
  medium_count: 0,
  low_count: 0,
  verify_count: 0,
  domain_count: 0,
  site_count: 0,
  endpoint_count: 0,
  parameter_count: 0,
  fingerprint_count: 0,
  service_count: 0,
  total_in_scope: 0,
  tested_in_scope: 0,
  coverage_pct: 0,
});

export async function assetGraphGet(workspacePath: string): Promise<AssetGraphViewDto> {
  if (isTauriRuntime()) {
    return invoke<AssetGraphViewDto>("asset_graph_get", { workspacePath });
  }
  return {
    project_id: "demo",
    project_mode: "src",
    summary: emptyAssetSummary(),
    nodes: [],
    anchors: [],
    traffic: [],
  };
}

export async function assetGraphGetAll(modeFilter = "pentest"): Promise<AssetGraphViewDto> {
  if (isTauriRuntime()) {
    return invoke<AssetGraphViewDto>("asset_graph_get_all", { modeFilter });
  }
  return {
    project_id: "*",
    project_mode: "pentest",
    summary: emptyAssetSummary(),
    nodes: [],
    anchors: [],
    traffic: [],
  };
}

export async function assetGraphSummary(workspacePath: string): Promise<AssetGraphSummary> {
  if (isTauriRuntime()) {
    return invoke<AssetGraphSummary>("asset_graph_summary", { workspacePath });
  }
  return emptyAssetSummary();
}

export async function assetNodeUpsert(
  workspacePath: string,
  request: UpsertAssetNodeRequest,
): Promise<AssetNodeRecord> {
  return invoke<AssetNodeRecord>("asset_node_upsert", { workspacePath, request });
}

export async function assetNodeUpdateManual(
  workspacePath: string,
  request: ManualUpdateAssetNodeRequest,
): Promise<AssetNodeRecord> {
  return invoke<AssetNodeRecord>("asset_node_update_manual", { workspacePath, request });
}

export async function assetNodeDelete(workspacePath: string, assetId: string): Promise<boolean> {
  return invoke<boolean>("asset_node_delete", { workspacePath, assetId });
}

export async function assetAnchorOverrideSeverity(
  workspacePath: string,
  anchorId: string,
  severity: string,
): Promise<boolean> {
  return invoke<boolean>("asset_anchor_override_severity", {
    workspacePath,
    anchorId,
    severity,
  });
}

export async function assetAnchorHumanVerify(
  workspacePath: string,
  anchorId: string,
  decision: "confirm" | "reject",
): Promise<boolean> {
  return invoke<boolean>("asset_anchor_human_verify", {
    workspacePath,
    anchorId,
    decision,
  });
}

export async function assetImportBatch(
  workspacePath: string,
  format: "scope_txt" | "httpx" | "burp_xml" | "har",
  content: string,
): Promise<AssetImportResultDto> {
  return invoke<AssetImportResultDto>("asset_import_batch", {
    workspacePath,
    format,
    content,
  });
}

export async function trafficReadPair(
  workspacePath: string,
  trafficId: string,
): Promise<TrafficPairDto> {
  return invoke<TrafficPairDto>("traffic_read_pair", { workspacePath, trafficId });
}

export async function uploadComposerAttachment(
  workspacePath: string | null,
  fileName: string,
  contentBase64: string,
): Promise<ChatAttachmentItem> {
  if (isTauriRuntime()) {
    return invoke<ChatAttachmentItem>("upload_composer_attachment", {
      workspacePath: workspacePath || null,
      fileName,
      contentBase64,
    });
  }
  return {
    path: `uploads/${fileName}`,
    name: fileName,
    sha256: "demo000000000000",
    file_type: fileName.split(".").pop()?.toLowerCase() || "file",
    size_bytes: Math.floor((contentBase64.length * 3) / 4),
    status: "ready",
  };
}

export async function uploadAttachmentChunk(
  uploadId: string,
  chunkIndex: number,
  contentBase64: string,
): Promise<number> {
  if (isTauriRuntime()) {
    return invoke<number>("upload_attachment_chunk", {
      uploadId,
      chunkIndex,
      contentBase64,
    });
  }
  return Math.floor((contentBase64.length * 3) / 4);
}

export async function finalizeChunkedAttachment(
  uploadId: string,
  workspacePath: string | null,
  fileName: string,
): Promise<ChatAttachmentItem> {
  if (isTauriRuntime()) {
    return invoke<ChatAttachmentItem>("finalize_chunked_attachment", {
      uploadId,
      workspacePath: workspacePath || null,
      fileName,
    });
  }
  return {
    path: `uploads/${fileName}`,
    name: fileName,
    sha256: "demo000000000000",
    file_type: fileName.split(".").pop()?.toLowerCase() || "file",
    size_bytes: 0,
    status: "ready",
  };
}

export async function stageLocalAttachmentPaths(
  workspacePath: string | null,
  sourcePaths: string[],
): Promise<ChatAttachmentItem[]> {
  if (isTauriRuntime()) {
    return invoke<ChatAttachmentItem[]>("stage_local_attachment_paths", {
      workspacePath: workspacePath || null,
      sourcePaths,
    });
  }
  return [];
}

export async function stageWorkspaceFilesFromPaths(
  workspacePath: string,
  sourcePaths: string[],
): Promise<WorkspaceFileDto[]> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceFileDto[]>("stage_workspace_files_from_paths", {
      workspacePath,
      sourcePaths,
    });
  }
  return [];
}

export async function pickLocalFilesDialog(title?: string): Promise<string[] | null> {
  if (!isTauriRuntime()) return null;
  try {
    return await invoke<string[]>("pick_local_files_dialog", {
      title: title ?? null,
    });
  } catch {
    return null;
  }
}

export interface NativeDragDropEventPayload {
  kind: "enter" | "over" | "drop" | "leave";
  paths: string[];
  x: number;
  y: number;
}

export async function subscribeNativeDragDrop(
  onHoverChange: (hovering: boolean, info?: { paths: string[]; x: number; y: number }) => void,
  onDropPaths: (paths: string[], pos?: { x: number; y: number }) => void,
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    return () => {};
  }
  const unlisteners: UnlistenFn[] = [];
  let lastDropKey = "";
  let lastDropTs = 0;

  const emitDropOnce = (paths: string[], x = 0, y = 0) => {
    const clean = paths.map((p) => p.trim()).filter(Boolean);
    if (clean.length === 0) return;
    const key = clean.join("|");
    const now = Date.now();
    if (key === lastDropKey && now - lastDropTs < 500) {
      return;
    }
    lastDropKey = key;
    lastDropTs = now;
    onDropPaths(clean, { x, y });
  };

  try {
    // 1. Primary: Guaranteed Rust WindowEvent::DragDrop bridge (`handler://native-drag-drop`)
    const unlistenBridge = await listen<NativeDragDropEventPayload>(
      "handler://native-drag-drop",
      (ev) => {
        const p = ev.payload;
        if (!p) return;
        if (p.kind === "enter" || p.kind === "over") {
          onHoverChange(true, { paths: p.paths ?? [], x: p.x ?? 0, y: p.y ?? 0 });
        } else if (p.kind === "leave") {
          onHoverChange(false);
        } else if (p.kind === "drop") {
          onHoverChange(false);
          emitDropOnce(p.paths ?? [], p.x ?? 0, p.y ?? 0);
        }
      },
    );
    unlisteners.push(unlistenBridge);
  } catch {
    // fallback below
  }

  try {
    // 2. Secondary fallback: Tauri v2 JS window/webview drag-drop listener (deduplicated)
    const win = getCurrentWindow();
    if (typeof (win as unknown as { onDragDropEvent?: unknown }).onDragDropEvent === "function") {
      const u = await win.onDragDropEvent((event) => {
        const payload = event.payload as {
          type: string;
          paths?: string[];
          position?: { x?: number; y?: number };
        };
        const x = payload.position?.x ?? 0;
        const y = payload.position?.y ?? 0;
        if (payload.type === "enter" || payload.type === "over") {
          onHoverChange(true, { paths: payload.paths ?? [], x, y });
        } else if (payload.type === "leave") {
          onHoverChange(false);
        } else if (payload.type === "drop") {
          onHoverChange(false);
          if (Array.isArray(payload.paths) && payload.paths.length > 0) {
            emitDropOnce(payload.paths, x, y);
          }
        }
      });
      unlisteners.push(u);
    }
  } catch {
    // ignore if capability restricts direct JS window drag-drop; Rust bridge handles it
  }

  return () => {
    for (const u of unlisteners) {
      try {
        u();
      } catch {
        // ignore cleanup error
      }
    }
  };
}

export async function kbEvolutionListProposals(
  statusFilter?: string | null,
  limit = 50,
): Promise<KbEvolutionProposalRecord[]> {
  if (isTauriRuntime()) {
    return invoke<KbEvolutionProposalRecord[]>("kb_evolution_list_proposals", {
      statusFilter: statusFilter ?? null,
      limit,
    });
  }
  return [];
}

export async function kbEvolutionApprove(
  proposalId: string,
  editedContent?: string | null,
  workspacePath?: string | null,
): Promise<KbApplyResult> {
  return invoke<KbApplyResult>("kb_evolution_approve", {
    proposalId,
    editedContent: editedContent ?? null,
    workspacePath: workspacePath ?? null,
  });
}

export async function kbEvolutionReject(
  proposalId: string,
  reason: string,
): Promise<boolean> {
  return invoke<boolean>("kb_evolution_reject", { proposalId, reason });
}

export async function kbEvolutionRollback(proposalId: string): Promise<boolean> {
  return invoke<boolean>("kb_evolution_rollback", { proposalId });
}

export async function evolutionGetSkilloptTelemetry(
  limit = 100,
): Promise<SkillOptTelemetrySummary[]> {
  if (isTauriRuntime()) {
    return invoke<SkillOptTelemetrySummary[]>("evolution_get_skillopt_telemetry", { limit });
  }
  return [];
}

export async function readAttachmentDataUrl(
  workspacePath: string | null | undefined,
  filePath: string,
): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>("read_attachment_data_url", {
      workspacePath: workspacePath ?? null,
      filePath,
    });
  }
  return "";
}

// ---- v0.6.8 Asset Graph Extensions, Scoring Policy, Slash Commands, Anti-Honeypot & Layout ----

export async function setAssetManualOverride(
  workspacePath: string,
  assetId: string,
  manualOverride: boolean,
): Promise<AssetNodeRecord> {
  if (isTauriRuntime()) {
    return invoke<AssetNodeRecord>("set_asset_manual_override", {
      workspacePath,
      assetId,
      manualOverride,
    });
  }
  throw new Error("Tauri runtime required");
}

export async function updateAssetBusinessTier(
  workspacePath: string,
  assetId: string,
  businessTier: BusinessTier,
): Promise<AssetNodeRecord> {
  if (isTauriRuntime()) {
    return invoke<AssetNodeRecord>("update_asset_business_tier", {
      workspacePath,
      assetId,
      businessTier,
    });
  }
  throw new Error("Tauri runtime required");
}

export async function generateSrcReport(
  workspacePath: string,
  assetId: string,
  anchorId?: string | null,
): Promise<GeneratedSrcReportDto> {
  if (isTauriRuntime()) {
    return invoke<GeneratedSrcReportDto>("generate_src_report", {
      workspacePath,
      assetId,
      anchorId: anchorId ?? null,
    });
  }
  return {
    report_path: "reports/src_report_demo.md",
    fields: {
      program_name: "Demo SRC",
      vuln_title: "Demo-功能点-安全漏洞",
      vuln_domain: "example.com",
      vuln_category_l1: "Web漏洞",
      vuln_category_l2: "逻辑漏洞",
      severity: "medium",
      policy_clause_basis: "依据默认评分标准",
      summary: "目标业务接口存在访问控制缺陷，可能导致未授权信息泄露。",
      repro_steps_markdown: "1. 访问目标功能模块\n2. 构造测试请求并验证响应差异",
      remediation: "在服务端补充细粒度鉴权校验，并验证当前登录主体归属。",
    },
    markdown: "# Demo SRC 漏洞报告",
    summary_validation_passed: true,
    summary_validation_warnings: [],
  };
}

export async function honeypotAction(
  workspacePath: string,
  assetId: string,
  action: HoneypotActionKind,
  runId?: string | null,
): Promise<AssetNodeRecord> {
  if (isTauriRuntime()) {
    return invoke<AssetNodeRecord>("honeypot_action", {
      workspacePath,
      assetId,
      action,
      runId: runId ?? null,
    });
  }
  throw new Error("Tauri runtime required");
}

export async function importProjectPolicyPdf(
  workspacePath: string,
  params: {
    filePath?: string | null;
    fileName?: string | null;
    contentBase64?: string | null;
  } = {},
): Promise<ImportPolicyResultDto> {
  if (isTauriRuntime()) {
    return invoke<ImportPolicyResultDto>("import_project_policy_pdf", {
      workspacePath,
      filePath: params.filePath ?? null,
      fileName: params.fileName ?? null,
      contentBase64: params.contentBase64 ?? null,
    });
  }
  const policy: ScoringPolicy = {
    program_name: "Demo SRC",
    version: "1.0",
    authorized_scope: ["*.example.com"],
    business_tiers: { L0: ["主站/支付"], L1: ["用户中心"], L2: ["管理后台"], L3: ["测试环境"] },
    severity_rubric: {
      critical: ["核心系统 RCE"],
      high: ["核心越权/SSRF"],
      medium: ["普通越权/存储 XSS"],
      low: ["轻微信息泄露"],
      ignore: ["仅内网 IP 泄露", "Self-XSS"],
    },
    dedup_rules: ["同一漏洞源计 1 个"],
    prohibited_actions: ["严禁拖库", "严禁上传 webshell"],
    source_file: params.fileName ?? params.filePath ?? null,
    updated_at: new Date().toISOString(),
  };
  return {
    policy,
    source_path: params.filePath ?? params.fileName ?? "uploads/policy.pdf",
    extracted_chars: 1024,
    redline_summary: "严禁拖库；严禁上传 webshell。",
    warnings: [],
  };
}

export async function getProjectPolicy(
  workspacePath: string,
): Promise<ScoringPolicy | null> {
  if (isTauriRuntime()) {
    return invoke<ScoringPolicy | null>("get_project_policy", { workspacePath });
  }
  return null;
}

export async function saveProjectPolicy(
  workspacePath: string,
  policy: ScoringPolicy,
): Promise<ScoringPolicy> {
  if (isTauriRuntime()) {
    return invoke<ScoringPolicy>("save_project_policy", { workspacePath, policy });
  }
  return policy;
}

export async function setPromptProfile(
  workspacePath: string,
  profile: PromptProfile,
  runId?: string | null,
): Promise<PromptProfile> {
  if (isTauriRuntime()) {
    return invoke<PromptProfile>("set_prompt_profile", {
      workspacePath,
      profile,
      runId: runId ?? null,
    });
  }
  return profile;
}

export async function getPromptProfile(
  workspacePath: string,
  runId?: string | null,
): Promise<PromptProfile> {
  if (isTauriRuntime()) {
    return invoke<PromptProfile>("get_prompt_profile", {
      workspacePath,
      runId: runId ?? null,
    });
  }
  return "minimal";
}

// ---- v0.7.1 Real-Data 7-Category CTF Board & Editable Prompt Profile Overlays ----

export interface CtfCategorySummaryDto {
  category: string;
  label: string;
  solved: number;
  recorded: number;
  known_total?: number | null;
  earned_score: number;
  max_score?: number | null;
}

export interface CtfChallengeLedgerEntryDto {
  challenge_id: string;
  title: string;
  category: string;
  score: number;
  total_flags: number;
  verified_flags: string[];
  submitted_flags: string[];
  status: "unsolved" | "solving" | "partial" | "solved" | "closed" | "stalled";
  container_state: "stopped" | "running" | "closed";
  container_addr?: string | null;
  challenge_dir?: string | null;
  run_id?: string | null;
  updated_at: string;
}

export interface CtfBoardSnapshotDto {
  solved_count: number;
  recorded_count: number;
  known_total_challenges?: number | null;
  earned_score: number;
  known_max_score?: number | null;
  active_containers: number;
  max_containers: number;
  total_verified_flags: number;
  categories: CtfCategorySummaryDto[];
  challenges: CtfChallengeLedgerEntryDto[];
}

export async function getCtfBoardSnapshot(
  workspacePath: string,
): Promise<CtfBoardSnapshotDto> {
  if (isTauriRuntime()) {
    return invoke<CtfBoardSnapshotDto>("get_ctf_board_snapshot", {
      workspacePath,
    });
  }
  return {
    solved_count: 0,
    recorded_count: 0,
    known_total_challenges: null,
    earned_score: 0,
    known_max_score: null,
    active_containers: 0,
    max_containers: 3,
    total_verified_flags: 0,
    categories: [
      { category: "web", label: "Web", solved: 0, recorded: 0, known_total: null, earned_score: 0, max_score: null },
      { category: "pwn", label: "Pwn", solved: 0, recorded: 0, known_total: null, earned_score: 0, max_score: null },
      { category: "reverse", label: "Reverse", solved: 0, recorded: 0, known_total: null, earned_score: 0, max_score: null },
      { category: "crypto", label: "Crypto", solved: 0, recorded: 0, known_total: null, earned_score: 0, max_score: null },
      { category: "misc", label: "Misc", solved: 0, recorded: 0, known_total: null, earned_score: 0, max_score: null },
      { category: "ai", label: "AI", solved: 0, recorded: 0, known_total: null, earned_score: 0, max_score: null },
      { category: "other", label: "其他", solved: 0, recorded: 0, known_total: null, earned_score: 0, max_score: null },
    ],
    challenges: [],
  };
}

export async function getPromptProfileOverlay(
  profile: PromptProfile,
): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>("get_prompt_profile_overlay", { profile });
  }
  return profile === "guided"
    ? "# Profile Overlay: Guided\n- Follow structured workflow.\n"
    : "# Profile Overlay: Minimal\n- Prefer native shell + h.py + submit_flag().\n";
}

export async function savePromptProfileOverlay(
  profile: PromptProfile,
  content: string,
): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>("save_prompt_profile_overlay", { profile, content });
  }
  return `~/.handler/prompts/profiles/${profile}.md`;
}

export async function executeSlashCommand(params: {
  workspacePath: string;
  runId?: string | null;
  rawCommand: string;
  target?: string | null;
  goal?: string | null;
  modelLabel?: string | null;
  groupName?: string | null;
}): Promise<SlashCommandResultDto> {
  if (isTauriRuntime()) {
    return invoke<SlashCommandResultDto>("execute_slash_command", {
      workspacePath: params.workspacePath,
      runId: params.runId ?? null,
      rawCommand: params.rawCommand,
      target: params.target ?? null,
      goal: params.goal ?? null,
      modelLabel: params.modelLabel ?? null,
      groupName: params.groupName ?? null,
    });
  }
  return {
    command: params.rawCommand,
    action_kind: "compact",
    handled: true,
    message: `Demo executed ${params.rawCommand}`,
  };
}

export async function mountSessionMcp(
  runId: string,
  serverName: string,
  workspacePath?: string | null,
): Promise<SessionMcpMountResultDto> {
  if (isTauriRuntime()) {
    return invoke<SessionMcpMountResultDto>("mount_session_mcp", {
      runId,
      serverName,
      workspacePath: workspacePath ?? null,
    });
  }
  return { server_name: serverName, tools: [], mounted_servers: [serverName] };
}

export async function unmountSessionMcp(
  runId: string,
  serverName: string,
  workspacePath?: string | null,
): Promise<string[]> {
  if (isTauriRuntime()) {
    return invoke<string[]>("unmount_session_mcp", {
      runId,
      serverName,
      workspacePath: workspacePath ?? null,
    });
  }
  return [];
}

export async function truncateChatTurn(
  workspacePath: string,
  runId: string,
  messageId: string,
): Promise<number> {
  if (isTauriRuntime()) {
    return invoke<number>("truncate_chat_turn", {
      workspacePath,
      runId,
      messageId,
    });
  }
  return 0;
}

export async function stageWorkspaceFolderFromPath(
  workspacePath: string,
  sourceDir: string,
  subdir?: string | null,
): Promise<WorkspaceFileDto[]> {
  if (isTauriRuntime()) {
    return invoke<WorkspaceFileDto[]>("stage_workspace_folder_from_path", {
      workspacePath,
      subdir: subdir ?? null,
      sourceDir,
    });
  }
  return [];
}

export async function listMountedSessionMcps(runId: string): Promise<string[]> {
  if (!runId) return [];
  if (isTauriRuntime()) {
    return invoke<string[]>("list_mounted_session_mcps", { runId });
  }
  return [];
}

export async function subscribeSecurityAlerts(
  handler: (ev: SecurityAlertEvent) => void,
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<SecurityAlertEvent>("handler://security-alert", (e) =>
      handler(e.payload),
    );
  }
  return () => {};
}

export async function updateMemoryItem(
  request: UpdateMemoryItemRequest,
): Promise<SharedMemoryRecord> {
  if (isTauriRuntime()) {
    return invoke<SharedMemoryRecord>("update_memory_item", { request });
  }
  return {
    slug: request.slug,
    scope: request.scope ?? "project",
    project_id: request.project_id ?? null,
    agent_id: null,
    kind: request.kind,
    title: request.title,
    description: request.description,
    content: request.content,
    file_path: `.handler/memory/${request.slug}.md`,
    tags: [],
    verdict: null,
    evidence_path: null,
    pinned: request.pinned,
    strength: 1,
    access_count: 1,
    updated_at: Math.floor(Date.now() / 1000),
    last_accessed_at: Math.floor(Date.now() / 1000),
    links: [],
    gate_downgraded: false,
    gate_note: null,
  };
}

export async function deleteMemoryItem(slug: string): Promise<boolean> {
  return memoryDelete(slug);
}

export async function migrateProjectToV068(
  workspacePath: string,
): Promise<ProjectLayoutMigrationResultDto> {
  if (isTauriRuntime()) {
    return invoke<ProjectLayoutMigrationResultDto>("migrate_project_to_v068", {
      workspacePath,
    });
  }
  return {
    workspace_path: workspacePath,
    migrated: true,
    already_v068: false,
    moved_entries: [],
    warnings: [],
    layout_version: "v0.9.0",
  };
}

export async function getProjectLayoutStatus(
  workspacePath: string,
): Promise<ProjectLayoutStatusDto> {
  if (isTauriRuntime()) {
    return invoke<ProjectLayoutStatusDto>("get_project_layout_status", {
      workspacePath,
    });
  }
  return {
    workspace_path: workspacePath,
    layout_version: "v0.9.0",
    is_legacy: false,
    has_hidden_handler_dir: true,
    has_policy_json: false,
  };
}

// ---- Embedded Hacker Browser (Persistent Proxy + WebView2 Cookie Engine) ----

export async function hackerBrowserGetState(): Promise<HackerBrowserStateDto> {
  if (isTauriRuntime()) {
    return invoke<HackerBrowserStateDto>("hacker_browser_get_state");
  }
  return {
    active: false,
    visible: false,
    current_url: "",
    proxy_mode: "system",
    active_proxy_url: "http://127.0.0.1:6521",
    builtin_proxy_listen: "http://127.0.0.1:6521",
    custom_proxy_url: "http://127.0.0.1:8080",
    upstream_proxy_url: "",
    profile_dir: "~/.handler/browser_profiles/shared",
    proxy_log_count: 0,
    profile_mode: "project",
    active_project_slug: null,
    browser_binary: null,
    cdp_port: null,
    start_page_url: null,
    tabs: [],
  };
}

export async function hackerBrowserOpenOrSync(params: {
  url?: string;
  x: number;
  y: number;
  width: number;
  height: number;
  visible: boolean;
}): Promise<HackerBrowserStateDto> {
  if (isTauriRuntime()) {
    return invoke<HackerBrowserStateDto>("hacker_browser_open_or_sync", {
      url: params.url ?? null,
      x: params.x,
      y: params.y,
      width: params.width,
      height: params.height,
      visible: params.visible,
    });
  }
  return hackerBrowserGetState();
}

export async function hackerBrowserHide(): Promise<HackerBrowserStateDto> {
  if (isTauriRuntime()) {
    return invoke<HackerBrowserStateDto>("hacker_browser_hide");
  }
  return hackerBrowserGetState();
}

export async function hackerBrowserNavigate(url: string): Promise<HackerBrowserStateDto> {
  if (isTauriRuntime()) {
    return invoke<HackerBrowserStateDto>("hacker_browser_navigate", { url });
  }
  const st = await hackerBrowserGetState();
  return { ...st, current_url: url };
}

export async function hackerBrowserAction(
  action: string,
): Promise<HackerBrowserStateDto> {
  if (isTauriRuntime()) {
    return invoke<HackerBrowserStateDto>("hacker_browser_action", { action });
  }
  return hackerBrowserGetState();
}

export async function hackerBrowserSetProxy(
  proxyMode: string,
  customProxyUrl?: string,
  upstreamProxyUrl?: string,
): Promise<HackerBrowserStateDto> {
  if (isTauriRuntime()) {
    return invoke<HackerBrowserStateDto>("hacker_browser_set_proxy", {
      proxyMode,
      customProxyUrl: customProxyUrl ?? null,
      upstreamProxyUrl: upstreamProxyUrl ?? null,
    });
  }
  return hackerBrowserGetState();
}

export async function hackerBrowserGetCookies(
  url?: string,
): Promise<HackerBrowserCookiesResultDto> {
  if (isTauriRuntime()) {
    return invoke<HackerBrowserCookiesResultDto>("hacker_browser_get_cookies", {
      url: url ?? null,
    });
  }
  return {
    url: url || "",
    cookie_header: "",
    count: 0,
    http_only_count: 0,
    cookies: [],
  };
}

export async function hackerBrowserSyncCookiesToWorkspace(
  workspacePath: string,
  url?: string,
): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>("hacker_browser_sync_cookies_to_workspace", {
      workspacePath,
      url: url ?? null,
    });
  }
  return `${workspacePath}/scratch/hacker_browser_cookies.json`;
}

export async function hackerBrowserGetProxyLog(
  limit = 100,
): Promise<HackerProxyEntryDto[]> {
  if (isTauriRuntime()) {
    return invoke<HackerProxyEntryDto[]>("hacker_browser_get_proxy_log", { limit });
  }
  return [];
}

export async function hackerBrowserClearProxyLog(): Promise<boolean> {
  if (isTauriRuntime()) {
    return invoke<boolean>("hacker_browser_clear_proxy_log");
  }
  return true;
}

export async function hackerBrowserSetZoom(scaleFactor: number): Promise<HackerBrowserStateDto> {
  if (isTauriRuntime()) {
    return invoke<HackerBrowserStateDto>("hacker_browser_set_zoom", { scaleFactor });
  }
  return hackerBrowserGetState();
}

export async function hackerBrowserFindInPage(
  query: string,
  forward = true,
): Promise<boolean> {
  if (isTauriRuntime()) {
    return invoke<boolean>("hacker_browser_find_in_page", { query, forward });
  }
  return false;
}

export async function hackerBrowserSetDeviceMode(
  preset: "desktop" | "iphone" | "ipad" | "android" | string,
): Promise<HackerBrowserStateDto> {
  if (isTauriRuntime()) {
    return invoke<HackerBrowserStateDto>("hacker_browser_set_device_mode", { preset });
  }
  return hackerBrowserGetState();
}

export async function hackerBrowserCaptureScreenshot(
  workspacePath?: string | null,
): Promise<BrowserScreenshotResultDto> {
  if (isTauriRuntime()) {
    return invoke<BrowserScreenshotResultDto>("hacker_browser_capture_screenshot", {
      workspacePath: workspacePath ?? null,
    });
  }
  return { path: "", data_url: "", bytes: 0 };
}

export async function hackerBrowserClearBrowsingData(
  request: ClearBrowsingDataRequestDto,
): Promise<HackerBrowserStateDto> {
  if (isTauriRuntime()) {
    return invoke<HackerBrowserStateDto>("hacker_browser_clear_browsing_data", { request });
  }
  return hackerBrowserGetState();
}

export const DEFAULT_BROWSER_SETTINGS: HackerBrowserConfigDto = {
  proxy_mode: "system",
  custom_proxy_url: "http://127.0.0.1:8080",
  upstream_proxy_url: "",
  profile_mode: "project",
  agent_control_enabled: true,
  external_link_target: "builtin",
  local_link_target: "builtin",
  search_engine: "bing",
  show_full_url: true,
  annotate_screenshot_mode: "always",
  ask_download_location: false,
  agent_history_access: "ask",
  default_allow_web_tools: true,
  site_permissions: [
    { pattern: "default", browse: "ask", download: "ask", upload: "ask" },
  ],
  full_cdp_enabled: false,
};

export async function hackerBrowserGetSettings(): Promise<HackerBrowserConfigDto> {
  if (isTauriRuntime()) {
    return invoke<HackerBrowserConfigDto>("hacker_browser_get_settings");
  }
  return DEFAULT_BROWSER_SETTINGS;
}

export async function hackerBrowserUpdateSettings(
  settings: HackerBrowserConfigDto,
): Promise<HackerBrowserStateDto> {
  if (isTauriRuntime()) {
    return invoke<HackerBrowserStateDto>("hacker_browser_update_settings", { settings });
  }
  return hackerBrowserGetState();
}

export async function hackerBrowserListHistory(
  limit = 150,
): Promise<BrowserHistoryEntryDto[]> {
  if (isTauriRuntime()) {
    return invoke<BrowserHistoryEntryDto[]>("hacker_browser_list_history", { limit });
  }
  return [];
}

export async function hackerBrowserDeleteHistoryItem(
  id: string,
): Promise<BrowserHistoryEntryDto[]> {
  if (isTauriRuntime()) {
    return invoke<BrowserHistoryEntryDto[]>("hacker_browser_delete_history_item", { id });
  }
  return [];
}

export async function hackerBrowserClearHistory(): Promise<boolean> {
  if (isTauriRuntime()) {
    return invoke<boolean>("hacker_browser_clear_history");
  }
  return true;
}

export async function hackerBrowserListDownloads(
  limit = 100,
): Promise<BrowserDownloadEntryDto[]> {
  if (isTauriRuntime()) {
    return invoke<BrowserDownloadEntryDto[]>("hacker_browser_list_downloads", { limit });
  }
  return [];
}

export async function hackerBrowserClearDownloads(): Promise<boolean> {
  if (isTauriRuntime()) {
    return invoke<boolean>("hacker_browser_clear_downloads");
  }
  return true;
}

export async function hackerBrowserDetectExternalProfiles(): Promise<ExternalBrowserProfileDto[]> {
  if (isTauriRuntime()) {
    return invoke<ExternalBrowserProfileDto[]>("hacker_browser_detect_external_profiles");
  }
  return [];
}

export async function hackerBrowserImportBrowserData(
  request: BrowserImportRequestDto,
): Promise<BrowserImportResultDto> {
  if (isTauriRuntime()) {
    return invoke<BrowserImportResultDto>("hacker_browser_import_browser_data", { request });
  }
  return {
    ok: false,
    imported_history: 0,
    imported_bookmarks: 0,
    imported_cookies: 0,
    imported_extensions: 0,
    imported_passwords: 0,
    warnings: [],
    message: "仅桌面端可用",
  };
}

export async function hackerBrowserImportCookiesRaw(
  rawText: string,
  targetUrl?: string | null,
): Promise<number> {
  if (isTauriRuntime()) {
    return invoke<number>("hacker_browser_import_cookies_raw", {
      rawText,
      targetUrl: targetUrl ?? null,
    });
  }
  return 0;
}

export async function hackerBrowserCdpCall(
  method: string,
  paramsJson?: string,
): Promise<unknown> {
  if (isTauriRuntime()) {
    return invoke<unknown>("hacker_browser_cdp_call", {
      method,
      paramsJson: paramsJson ?? "{}",
    });
  }
  return {};
}

export async function hackerBrowserDeleteDownloadItem(
  id: string,
): Promise<BrowserDownloadEntryDto[]> {
  if (isTauriRuntime()) {
    return invoke<BrowserDownloadEntryDto[]>("hacker_browser_delete_download_item", { id });
  }
  return [];
}

export async function hackerBrowserAddExtension(
  dirPath: string,
): Promise<HackerBrowserStateDto> {
  if (isTauriRuntime()) {
    return invoke<HackerBrowserStateDto>("hacker_browser_add_extension", { dirPath });
  }
  return hackerBrowserGetState();
}

export async function hackerBrowserRemoveExtension(
  id: string,
): Promise<HackerBrowserStateDto> {
  if (isTauriRuntime()) {
    return invoke<HackerBrowserStateDto>("hacker_browser_remove_extension", { id });
  }
  return hackerBrowserGetState();
}

export async function hackerBrowserUpdateExtension(params: {
  id: string;
  enabled?: boolean;
  pinned?: boolean;
  shortcut?: string;
}): Promise<HackerBrowserStateDto> {
  if (isTauriRuntime()) {
    return invoke<HackerBrowserStateDto>("hacker_browser_update_extension", {
      id: params.id,
      enabled: params.enabled ?? null,
      pinned: params.pinned ?? null,
      shortcut: params.shortcut ?? null,
    });
  }
  return hackerBrowserGetState();
}

export async function hackerBrowserDevtoolsEval(expression: string): Promise<any> {
  if (isTauriRuntime()) {
    return invoke<any>("hacker_browser_devtools_eval", { expression });
  }
  return {};
}

export async function hackerBrowserDevtoolsSnapshot(): Promise<any> {
  if (isTauriRuntime()) {
    return invoke<any>("hacker_browser_devtools_snapshot");
  }
  return {};
}

export async function hackerBrowserQuickFrame(): Promise<string | null> {
  if (isTauriRuntime()) {
    try {
      return await invoke<string>("hacker_browser_quick_frame");
    } catch {
      return null;
    }
  }
  return null;
}

export async function hackerBrowserDevtoolsCdp(
  method: string,
  params?: Record<string, unknown>,
): Promise<any> {
  if (isTauriRuntime()) {
    return invoke<any>("hacker_browser_devtools_cdp", {
      method,
      paramsJson: params ? JSON.stringify(params) : "{}",
    });
  }
  return {};
}

export async function subscribeSecurityToolsUpdated(
  handler: (tools: SecurityToolStatus[]) => void,
): Promise<() => void> {
  if (!isTauriRuntime()) return () => {};
  const unlisten = await listen<SecurityToolStatus[]>(
    "handler://security-tools-updated",
    (ev) => {
      if (Array.isArray(ev.payload)) handler(ev.payload);
    },
  );
  return unlisten;
}

export async function subscribeWorkspacesUpdated(
  handler: (payload: { path?: string }) => void,
): Promise<() => void> {
  if (!isTauriRuntime()) return () => {};
  return listen<{ path?: string }>("handler://workspaces-updated", (ev) => {
    handler(ev.payload ?? {});
  });
}

export async function subscribeRunsUpdated(
  handler: (payload: {
    workspace_path?: string;
    run_id?: string;
    running?: boolean;
    title?: string;
  }) => void,
): Promise<() => void> {
  if (!isTauriRuntime()) return () => {};
  return listen<{
    workspace_path?: string;
    run_id?: string;
    running?: boolean;
    title?: string;
  }>("handler://runs-updated", (ev) => {
    handler(ev.payload ?? {});
  });
}

export async function subscribeCliFocusSession(
  handler: (payload: { workspace_path?: string; run_id?: string }) => void,
): Promise<() => void> {
  if (!isTauriRuntime()) return () => {};
  return listen<{ workspace_path?: string; run_id?: string }>(
    "handler://cli-focus-session",
    (ev) => {
      handler(ev.payload ?? {});
    },
  );
}

// ---- v0.9.0 /btw Companion Side Chat, Cluster PTY Takeover, Browser Snapshots & Human Writeup ----

const demoSideChatStore = new Map<
  string,
  {
    messages: import("../types/handler").SideChatMessageDto[];
    blackboard: import("../types/handler").BlackboardFactDto[];
    pending_steering: import("../types/handler").SteeringDirectiveDto[];
  }
>();

function getDemoSideBucket(runId: string) {
  let b = demoSideChatStore.get(runId);
  if (!b) {
    b = { messages: [], blackboard: [], pending_steering: [] };
    demoSideChatStore.set(runId, b);
  }
  return b;
}

export interface SideChatDeltaEvent {
  run_id: string;
  kind: "content" | "thought";
  text: string;
}

export async function subscribeSideChatDelta(
  handler: (ev: SideChatDeltaEvent) => void,
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<SideChatDeltaEvent>("handler://side-chat-delta", (e) =>
      handler(e.payload),
    );
  }
  return () => {};
}

export async function sideChatAsk(params: {
  workspacePath: string;
  runId: string;
  question: string;
  model?: string;
  planSummary?: string;
  executionMode?: string;
  reasoningEffort?: string;
  contextBudget?: string;
  promptProfile?: string;
}): Promise<import("../types/handler").SideChatMessageDto> {
  if (isTauriRuntime()) {
    return invoke<import("../types/handler").SideChatMessageDto>("side_chat_ask", {
      workspacePath: params.workspacePath,
      runId: params.runId,
      question: params.question,
      model: params.model ?? null,
      planSummary: params.planSummary ?? null,
      executionMode: params.executionMode ?? null,
      reasoningEffort: params.reasoningEffort ?? null,
      contextBudget: params.contextBudget ?? null,
      promptProfile: params.promptProfile ?? null,
    });
  }
  const bucket = getDemoSideBucket(params.runId);
  const now = new Date().toISOString();
  const model = params.model || "judge/fast";
  bucket.messages.push({
    id: `btw_u_${Date.now()}`,
    thread_id: params.runId,
    role: "user",
    content: params.question,
    model_used: model,
    created_at: now,
  });
  const reply: import("../types/handler").SideChatMessageDto = {
    id: `btw_a_${Date.now() + 1}`,
    thread_id: params.runId,
    role: "assistant",
    content: `针对「${params.question}」的只读黑板快照回复（0 主线污染）。可点击下方按钮注入主线指令或沉淀到黑板。`,
    model_used: model,
    created_at: now,
  };
  bucket.messages.push(reply);
  return reply;
}

export async function sideChatList(runId: string): Promise<{
  messages: import("../types/handler").SideChatMessageDto[];
  blackboard: import("../types/handler").BlackboardFactDto[];
  pending_steering: import("../types/handler").SteeringDirectiveDto[];
}> {
  if (isTauriRuntime()) {
    return invoke("side_chat_list", { runId });
  }
  const b = getDemoSideBucket(runId);
  return {
    messages: [...b.messages],
    blackboard: [...b.blackboard],
    pending_steering: [...b.pending_steering],
  };
}

export async function sideChatSteerMain(
  runId: string,
  directive: string,
  messageId?: string,
): Promise<import("../types/handler").SteeringDirectiveDto> {
  if (isTauriRuntime()) {
    return invoke("side_chat_steer_main", {
      runId,
      directive,
      messageId: messageId ?? null,
    });
  }
  const b = getDemoSideBucket(runId);
  const item: import("../types/handler").SteeringDirectiveDto = {
    id: `steer_${Date.now()}`,
    thread_id: runId,
    source: "side_chat_btw",
    directive,
    created_at: new Date().toISOString(),
  };
  b.pending_steering.push(item);
  if (messageId) {
    const m = b.messages.find((x) => x.id === messageId);
    if (m) m.steered_to_main = true;
  }
  return item;
}

export async function sideChatPinBlackboard(
  runId: string,
  fact: string,
  evidencePath?: string,
  messageId?: string,
): Promise<import("../types/handler").BlackboardFactDto> {
  if (isTauriRuntime()) {
    return invoke("side_chat_pin_blackboard", {
      runId,
      fact,
      evidencePath: evidencePath ?? null,
      messageId: messageId ?? null,
    });
  }
  const b = getDemoSideBucket(runId);
  const item: import("../types/handler").BlackboardFactDto = {
    id: `bb_${Date.now()}`,
    thread_id: runId,
    fact,
    source: "side_chat_btw",
    evidence_path: evidencePath ?? null,
    created_at: new Date().toISOString(),
  };
  b.blackboard.push(item);
  if (messageId) {
    const m = b.messages.find((x) => x.id === messageId);
    if (m) m.pinned_to_blackboard = true;
  }
  return item;
}

export async function clusterFreezeWorker(
  workerId: string,
  freeze: boolean,
): Promise<boolean> {
  if (isTauriRuntime()) {
    return invoke<boolean>("cluster_freeze_worker", { workerId, freeze });
  }
  return freeze;
}

export async function clusterPtyTakeoverSet(
  sessionId: string,
  humanOwned: boolean,
): Promise<boolean> {
  if (isTauriRuntime()) {
    return invoke<boolean>("cluster_pty_takeover_set", { sessionId, humanOwned });
  }
  return humanOwned;
}
