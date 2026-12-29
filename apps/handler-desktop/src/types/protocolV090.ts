/**
 * Handler v0.9.0 Frontend Protocol Schema (1:1 mirror of `crates/handler-protocol`,
 * `handler-exec`, `handler-policy`, and `handler-memory`).
 *
 * UI-1 / UI-5 invariant: Never hide security degradations (`unisolated`, hook degradation,
 * `indexNotUpdated`, `async_started`) behind generic "success" badges.
 */

export type IsolationLevelV090 =
  | "hard_os_topic_jail"
  | "compat_landlock_only"
  | "container_managed"
  | "unisolated";

export type IsolationBackendV090 =
  | "linux_bwrap"
  | "linux_landlock_compat"
  | "windows_app_container"
  | "macos_seatbelt"
  | "docker_container"
  | "none";

export interface PlatformReadinessV090 {
  os: string;
  backend: IsolationBackendV090;
  isolation_level: IsolationLevelV090;
  network_namespace_supported: boolean;
  detail: string;
}

export type ToolStatusV090 =
  | "succeeded"
  | "failed"
  | "denied"
  | "timed_out"
  | "cancelled"
  | "async_started";

export type AsyncTaskStatusV090 =
  | "started"
  | "running"
  | "waiting_approval"
  | "completed"
  | "failed"
  | "cancelled";

export type VerificationBadgeV090 =
  | "verified"
  | "unverified"
  | "failed"
  | "not_run";

export interface TimelineToolStepV090 {
  tool_call_id: string;
  attempt_id: string;
  tool_name: string;
  read_only: boolean;
  label: string;
  status: ToolStatusV090;
  exit_code?: number | null;
  elapsed_ms?: number;
  request_preview?: string;
  response_preview?: string;
  blob_sha256?: string | null;
  blob_byte_len?: number;
  artifact_name?: string | null;
}

export interface ApprovalEnvelopeV090 {
  approval_id: string;
  kind: "command_execution" | "file_change" | "permissions" | "user_input";
  tool_call_id: string;
  parent_tool_use_id?: string | null;
  tool_name: string;
  action: "read" | "write" | "exec_local" | "network_egress" | "destructive";
  resource: string;
  args_digest: string;
  workspace_id: string;
  topic_id?: string | null;
  agent_id: string;
  policy_revision: number;
  isolation_level: IsolationLevelV090;
  non_escalatable: boolean;
  rewritten_by_hook?: boolean;
  expires_at: string;
}

export interface HonestSystemStatusV090 {
  isolation?: PlatformReadinessV090 | null;
  hookDegradedWarnings: string[];
  memoryIndexNotUpdated?: {
    revision: number;
    notePath: string;
    error: string;
  } | null;
  activeAsyncTaskCount: number;
}
