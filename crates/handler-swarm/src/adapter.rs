use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use handler_core::GlobalConfig;
use handler_gateway::{resolve_secret_ref, GatewayLlmClient, GatewayState};
use handler_llm::{
    estimate_tokens, ChatCompletionRequest, ChatMessage, LlmClient, LlmError, OpenAiCompatClient,
};
use handler_runner::win_to_wsl_path;
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;

use crate::error::{SwarmError, SwarmResult};
use crate::pty_channel::{run_host_pty, PtyCommandSpec};
use crate::types::{
    detect_rate_limit_signal, now_epoch_ms, AgentTaskOutcome, CliAgentKind, ExecEnv, SwarmTask,
    WorkerHeartbeat, WorkerLifecycleState, WorkerOutputChunk,
};
use crate::wsl_tmux_channel::{run_wsl_tmux, WslTmuxCommandSpec};

/// Execution context passed by the Watchdog to an `AgentAdapter`.
pub struct AdapterExecContext {
    pub worker_id: String,
    pub task: SwarmTask,
    pub scratch_dir: PathBuf,
    pub artifacts_dir: PathBuf,
    pub max_inline_bytes: usize,
    pub cancel: CancellationToken,
    pub output_tx: mpsc::Sender<WorkerOutputChunk>,
    pub heartbeat_tx: watch::Sender<WorkerHeartbeat>,
    pub env_overrides: HashMap<String, String>,
}

/// Unified asynchronous adapter trait for host ConPTY, WSL2 Kali tmux, and native Strata experts.
#[async_trait]
pub trait AgentAdapter: Send + Sync {
    fn adapter_id(&self) -> &str;
    fn kind(&self) -> CliAgentKind;
    fn exec_env(&self) -> ExecEnv;
    fn max_ctx(&self) -> usize;
    fn specialties(&self) -> &[String];
    async fn execute_task(&self, ctx: AdapterExecContext) -> SwarmResult<AgentTaskOutcome>;
}

/// CyberStrike offensive CLI adapter supporting both Channel A (`host` ConPTY) and Channel B (`wsl_kali` tmux).
#[derive(Debug, Clone)]
pub struct CyberStrikeAdapter {
    id: String,
    exec_env: ExecEnv,
    program: String,
    extra_args: Vec<String>,
    wsl_command_override: Option<String>,
    wsl_distro: String,
    wsl_proxy_inherit: bool,
    max_ctx: usize,
    specialties: Vec<String>,
}

impl CyberStrikeAdapter {
    pub fn new(
        id: impl Into<String>,
        exec_env: ExecEnv,
        wsl_distro: impl Into<String>,
        wsl_proxy_inherit: bool,
        max_ctx: usize,
        specialties: Vec<String>,
    ) -> SwarmResult<Self> {
        if exec_env == ExecEnv::NativeApi {
            return Err(SwarmError::ExecEnvUnsupported(
                "CyberStrikeAdapter requires exec_env = host or wsl_kali".to_string(),
            ));
        }
        Ok(Self {
            id: id.into(),
            exec_env,
            program: "cyberstrike".to_string(),
            extra_args: Vec::new(),
            wsl_command_override: None,
            wsl_distro: wsl_distro.into(),
            wsl_proxy_inherit,
            max_ctx,
            specialties,
        })
    }

    pub fn with_program(mut self, program: impl Into<String>, args: Vec<String>) -> Self {
        self.program = program.into();
        self.extra_args = args;
        self
    }

    pub fn with_wsl_command(mut self, command: impl Into<String>) -> Self {
        self.wsl_command_override = Some(command.into());
        self
    }
}

#[async_trait]
impl AgentAdapter for CyberStrikeAdapter {
    fn adapter_id(&self) -> &str {
        &self.id
    }

    fn kind(&self) -> CliAgentKind {
        CliAgentKind::CyberStrike
    }

    fn exec_env(&self) -> ExecEnv {
        self.exec_env
    }

    fn max_ctx(&self) -> usize {
        self.max_ctx
    }

    fn specialties(&self) -> &[String] {
        &self.specialties
    }

    async fn execute_task(&self, ctx: AdapterExecContext) -> SwarmResult<AgentTaskOutcome> {
        let prompt = compose_task_prompt(&ctx.task);
        let prompt_file = write_prompt_file(&ctx.scratch_dir, &ctx.task.task_id, &prompt)?;

        match self.exec_env {
            ExecEnv::Host => {
                let mut args = Vec::new();
                if self.extra_args.is_empty() {
                    args.push("--prompt-file".to_string());
                    args.push(prompt_file.display().to_string());
                } else {
                    for arg in &self.extra_args {
                        args.push(substitute_placeholders(
                            arg,
                            &prompt,
                            &prompt_file,
                            &ctx.scratch_dir,
                            &ctx.task.task_id,
                        ));
                    }
                }
                let spec = PtyCommandSpec {
                    program: self.program.clone(),
                    args,
                    cwd: ctx.scratch_dir.clone(),
                    env: ctx.env_overrides.clone(),
                    stdin_payload: None,
                    timeout_secs: ctx.task.timeout_secs,
                    ..PtyCommandSpec::default()
                };
                let res = run_host_pty(
                    spec,
                    ctx.worker_id.clone(),
                    ctx.task.task_id.clone(),
                    ctx.cancel.clone(),
                    ctx.output_tx.clone(),
                    ctx.heartbeat_tx.clone(),
                )
                .await?;
                finalize_pty_outcome(self.adapter_id(), self.exec_env, &ctx, res)
            }
            ExecEnv::WslKali => {
                let target_prompt_file = to_wsl_or_native_path(&prompt_file)?;
                let target_scratch = to_wsl_or_native_path(&ctx.scratch_dir)?;
                let cmd = match &self.wsl_command_override {
                    Some(tpl) => substitute_placeholders_unix(
                        tpl,
                        &prompt,
                        &target_prompt_file,
                        &target_scratch,
                        &ctx.task.task_id,
                    ),
                    None => format!(
                        "{} --prompt-file '{}'",
                        self.program,
                        target_prompt_file.replace('\'', "'\\''")
                    ),
                };
                let spec = WslTmuxCommandSpec {
                    distro: self.wsl_distro.clone(),
                    command: cmd,
                    scratch_dir: ctx.scratch_dir.clone(),
                    env: ctx.env_overrides.clone(),
                    proxy_inherit: self.wsl_proxy_inherit,
                    timeout_secs: ctx.task.timeout_secs,
                };
                let res = run_wsl_tmux(
                    spec,
                    ctx.worker_id.clone(),
                    ctx.task.task_id.clone(),
                    ctx.cancel.clone(),
                    ctx.output_tx.clone(),
                    ctx.heartbeat_tx.clone(),
                )
                .await?;
                finalize_tmux_outcome(self.adapter_id(), self.exec_env, &ctx, res)
            }
            ExecEnv::NativeApi => Err(SwarmError::ExecEnvUnsupported(
                "CyberStrikeAdapter does not support native_api".to_string(),
            )),
        }
    }
}

/// Generic dual-channel external CLI adapter supporting Claude Code, Codex CLI, Gemini CLI, and custom CLIs.
#[derive(Debug, Clone)]
pub struct PtyCliAdapter {
    id: String,
    kind: CliAgentKind,
    exec_env: ExecEnv,
    program: String,
    args_template: Vec<String>,
    wsl_command_template: Option<String>,
    wsl_distro: String,
    wsl_proxy_inherit: bool,
    max_ctx: usize,
    specialties: Vec<String>,
}

impl PtyCliAdapter {
    pub fn claude_code(
        id: impl Into<String>,
        exec_env: ExecEnv,
        wsl_distro: impl Into<String>,
        max_ctx: usize,
        specialties: Vec<String>,
    ) -> SwarmResult<Self> {
        Self::custom(
            id,
            CliAgentKind::ClaudeCode,
            exec_env,
            "claude",
            vec![
                "-p".to_string(),
                "{prompt}".to_string(),
                "--output-format".to_string(),
                "text".to_string(),
            ],
            Some("claude -p \"$(cat '{prompt_file}')\" --output-format text".to_string()),
            wsl_distro,
            false,
            max_ctx,
            specialties,
        )
    }

    pub fn codex(
        id: impl Into<String>,
        exec_env: ExecEnv,
        wsl_distro: impl Into<String>,
        max_ctx: usize,
        specialties: Vec<String>,
    ) -> SwarmResult<Self> {
        Self::custom(
            id,
            CliAgentKind::Codex,
            exec_env,
            "codex",
            vec!["exec".to_string(), "{prompt}".to_string()],
            Some("codex exec \"$(cat '{prompt_file}')\"".to_string()),
            wsl_distro,
            false,
            max_ctx,
            specialties,
        )
    }

    pub fn gemini_cli(
        id: impl Into<String>,
        exec_env: ExecEnv,
        wsl_distro: impl Into<String>,
        max_ctx: usize,
        specialties: Vec<String>,
    ) -> SwarmResult<Self> {
        Self::custom(
            id,
            CliAgentKind::GeminiCli,
            exec_env,
            "gemini",
            vec!["-p".to_string(), "{prompt}".to_string()],
            Some("gemini -p \"$(cat '{prompt_file}')\"".to_string()),
            wsl_distro,
            false,
            max_ctx,
            specialties,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn custom(
        id: impl Into<String>,
        kind: CliAgentKind,
        exec_env: ExecEnv,
        program: impl Into<String>,
        args_template: Vec<String>,
        wsl_command_template: Option<String>,
        wsl_distro: impl Into<String>,
        wsl_proxy_inherit: bool,
        max_ctx: usize,
        specialties: Vec<String>,
    ) -> SwarmResult<Self> {
        if exec_env == ExecEnv::NativeApi {
            return Err(SwarmError::ExecEnvUnsupported(
                "PtyCliAdapter requires exec_env = host or wsl_kali".to_string(),
            ));
        }
        Ok(Self {
            id: id.into(),
            kind,
            exec_env,
            program: program.into(),
            args_template,
            wsl_command_template,
            wsl_distro: wsl_distro.into(),
            wsl_proxy_inherit,
            max_ctx,
            specialties,
        })
    }

    /// Magpie + Sapper-v2 unified non-interactive multi-agent constructor supporting
    /// `claude`, `codex`, `opencode`, `gemini`, `openclaw`, `grok`, and custom CLI agents.
    pub fn for_unified_agent(
        agent_id: impl Into<String>,
        program: impl Into<String>,
        exec_env: ExecEnv,
        wsl_distro: impl Into<String>,
        model_override: Option<&str>,
        max_ctx: usize,
        specialties: Vec<String>,
    ) -> SwarmResult<Self> {
        let id = agent_id.into();
        let prog = program.into();
        let lower = id.to_ascii_lowercase();
        let model_clean = model_override
            .map(str::trim)
            .filter(|m| !m.is_empty());

        let (kind, args_template, wsl_tpl) = match lower.as_str() {
            "claude" | "claude_code" => {
                let mut args = vec![
                    "-p".to_string(),
                    "{prompt}".to_string(),
                    "--output-format".to_string(),
                    "json".to_string(),
                ];
                let wsl = if let Some(m) = model_clean {
                    args.push("--model".to_string());
                    args.push(m.to_string());
                    Some(format!(
                        "{prog} -p \"$(cat '{{prompt_file}}')\" --output-format json --model {m}"
                    ))
                } else {
                    Some(format!(
                        "{prog} -p \"$(cat '{{prompt_file}}')\" --output-format json"
                    ))
                };
                (CliAgentKind::ClaudeCode, args, wsl)
            }
            "codex" => {
                let mut args = vec!["exec".to_string()];
                let wsl = if let Some(m) = model_clean {
                    args.push("--model".to_string());
                    args.push(m.to_string());
                    args.push("{prompt}".to_string());
                    Some(format!("{prog} exec --model {m} \"$(cat '{{prompt_file}}')\""))
                } else {
                    args.push("{prompt}".to_string());
                    Some(format!("{prog} exec \"$(cat '{{prompt_file}}')\""))
                };
                (CliAgentKind::Codex, args, wsl)
            }
            "gemini" | "gemini_cli" => {
                let mut args = vec!["-p".to_string(), "{prompt}".to_string()];
                let wsl = if let Some(m) = model_clean {
                    args.push("-m".to_string());
                    args.push(m.to_string());
                    Some(format!("{prog} -m {m} -p \"$(cat '{{prompt_file}}')\""))
                } else {
                    Some(format!("{prog} -p \"$(cat '{{prompt_file}}')\""))
                };
                (CliAgentKind::GeminiCli, args, wsl)
            }
            "opencode" => {
                let args = vec!["run".to_string(), "{prompt}".to_string()];
                let wsl = Some(format!("{prog} run \"$(cat '{{prompt_file}}')\""));
                (CliAgentKind::Custom("opencode".to_string()), args, wsl)
            }
            "openclaw" => {
                let args = vec![
                    "agent".to_string(),
                    "--message".to_string(),
                    "{prompt}".to_string(),
                ];
                let wsl = Some(format!("{prog} agent --message \"$(cat '{{prompt_file}}')\""));
                (CliAgentKind::Custom("openclaw".to_string()), args, wsl)
            }
            _ => {
                let args = vec!["-p".to_string(), "{prompt}".to_string()];
                let wsl = Some(format!("{prog} -p \"$(cat '{{prompt_file}}')\""));
                (CliAgentKind::Custom(lower), args, wsl)
            }
        };

        Self::custom(
            id,
            kind,
            exec_env,
            prog,
            args_template,
            wsl_tpl,
            wsl_distro,
            false,
            max_ctx,
            specialties,
        )
    }
}

/// Computes Magpie-style unified gateway environment overrides pointing an external CLI agent
/// at the Handler local gateway (`/v1`).
pub fn unified_gateway_env(
    agent_id: &str,
    gateway_endpoint: &str,
    model_override: Option<&str>,
) -> HashMap<String, String> {
    let mut env = HashMap::new();
    let lower = agent_id.to_ascii_lowercase();
    let ep = gateway_endpoint.trim_end_matches('/');
    let root_ep = ep.strip_suffix("/v1").unwrap_or(ep);
    match lower.as_str() {
        "claude" | "claude_code" | "claude_desktop" => {
            env.insert("ANTHROPIC_BASE_URL".to_string(), root_ep.to_string());
            env.insert(
                "ANTHROPIC_API_KEY".to_string(),
                "handler-local-gateway".to_string(),
            );
            env.insert(
                "ANTHROPIC_AUTH_TOKEN".to_string(),
                "handler-local-gateway".to_string(),
            );
        }
        "gemini" | "gemini_cli" => {
            env.insert("GEMINI_API_BASE".to_string(), ep.to_string());
            env.insert(
                "OPENAI_BASE_URL".to_string(),
                ep.to_string(),
            );
            env.insert(
                "OPENAI_API_KEY".to_string(),
                "handler-local-gateway".to_string(),
            );
        }
        _ => {
            env.insert("OPENAI_BASE_URL".to_string(), ep.to_string());
            env.insert(
                "OPENAI_API_KEY".to_string(),
                "handler-local-gateway".to_string(),
            );
        }
    }
    if let Some(m) = model_override.map(str::trim).filter(|m| !m.is_empty()) {
        env.insert("HANDLER_AGENT_MODEL".to_string(), m.to_string());
    }
    env
}

/// Sapper-v2 `run_claude` JSON envelope extractor: cleanly extracts `result` / `structured_output`
/// when a CLI returns JSON lines or a structured envelope, otherwise returns trimmed raw text.
pub fn parse_sapper_envelope(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
        if let Some(s) = val.get("result").and_then(|v| v.as_str()) {
            return s.to_string();
        }
        if let Some(obj) = val.get("structured_output") {
            if !obj.is_null() {
                return serde_json::to_string_pretty(obj).unwrap_or_else(|_| trimmed.to_string());
            }
        }
        if let Some(err) = val.get("error").and_then(|v| v.as_str()) {
            return format!("Agent error: {err}");
        }
    }
    // Parse NDJSON streams from Claude Code (`stream-json`), Codex (`--json`), and Grok (`stream-json`)
    let mut assistant_chunks: Vec<String> = Vec::new();
    let mut final_result: Option<String> = None;
    for line in trimmed.lines() {
        let lt = line.trim();
        if !lt.starts_with('{') {
            continue;
        }
        let Ok(val) = serde_json::from_str::<serde_json::Value>(lt) else {
            continue;
        };
        // Claude / Grok final result event
        if let Some(s) = val.get("result").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
            final_result = Some(s.to_string());
        }
        // Claude / Grok assistant message event: {"type":"assistant","message":{"content":[{"type":"text","text":"..."}]}}
        if val.get("type").and_then(|v| v.as_str()) == Some("assistant") {
            if let Some(blocks) = val
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(|c| c.as_array())
            {
                for b in blocks {
                    if b.get("type").and_then(|v| v.as_str()) == Some("text") {
                        if let Some(t) = b.get("text").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
                            assistant_chunks.push(t.to_string());
                        }
                    }
                }
            } else if let Some(t) = val.get("text").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
                assistant_chunks.push(t.to_string());
            }
        }
        // Codex `--json` JSONL event: {"type":"item.completed","item":{"type":"agent_message","text":"..."}}
        if val.get("type").and_then(|v| v.as_str()) == Some("item.completed") {
            if let Some(item) = val.get("item") {
                if item.get("type").and_then(|v| v.as_str()) == Some("agent_message") {
                    if let Some(t) = item.get("text").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
                        assistant_chunks.push(t.to_string());
                    }
                }
            }
        }
    }
    if let Some(res) = final_result {
        return res;
    }
    if !assistant_chunks.is_empty() {
        return assistant_chunks.join("\n\n");
    }
    trimmed.to_string()
}

#[async_trait]
impl AgentAdapter for PtyCliAdapter {
    fn adapter_id(&self) -> &str {
        &self.id
    }

    fn kind(&self) -> CliAgentKind {
        self.kind.clone()
    }

    fn exec_env(&self) -> ExecEnv {
        self.exec_env
    }

    fn max_ctx(&self) -> usize {
        self.max_ctx
    }

    fn specialties(&self) -> &[String] {
        &self.specialties
    }

    async fn execute_task(&self, ctx: AdapterExecContext) -> SwarmResult<AgentTaskOutcome> {
        let prompt = compose_task_prompt(&ctx.task);
        let prompt_file = write_prompt_file(&ctx.scratch_dir, &ctx.task.task_id, &prompt)?;

        match self.exec_env {
            ExecEnv::Host => {
                let args: Vec<String> = self
                    .args_template
                    .iter()
                    .map(|tpl| {
                        substitute_placeholders(
                            tpl,
                            &prompt,
                            &prompt_file,
                            &ctx.scratch_dir,
                            &ctx.task.task_id,
                        )
                    })
                    .collect();
                let spec = PtyCommandSpec {
                    program: self.program.clone(),
                    args,
                    cwd: ctx.scratch_dir.clone(),
                    env: ctx.env_overrides.clone(),
                    stdin_payload: None,
                    timeout_secs: ctx.task.timeout_secs,
                    ..PtyCommandSpec::default()
                };
                let res = run_host_pty(
                    spec,
                    ctx.worker_id.clone(),
                    ctx.task.task_id.clone(),
                    ctx.cancel.clone(),
                    ctx.output_tx.clone(),
                    ctx.heartbeat_tx.clone(),
                )
                .await?;
                finalize_pty_outcome(self.adapter_id(), self.exec_env, &ctx, res)
            }
            ExecEnv::WslKali => {
                let target_prompt_file = to_wsl_or_native_path(&prompt_file)?;
                let target_scratch = to_wsl_or_native_path(&ctx.scratch_dir)?;
                let cmd = match &self.wsl_command_template {
                    Some(tpl) => substitute_placeholders_unix(
                        tpl,
                        &prompt,
                        &target_prompt_file,
                        &target_scratch,
                        &ctx.task.task_id,
                    ),
                    None => format!(
                        "{} {}",
                        self.program,
                        self.args_template
                            .iter()
                            .map(|tpl| substitute_placeholders_unix(
                                tpl,
                                &prompt,
                                &target_prompt_file,
                                &target_scratch,
                                &ctx.task.task_id,
                            ))
                            .collect::<Vec<_>>()
                            .join(" ")
                    ),
                };
                let spec = WslTmuxCommandSpec {
                    distro: self.wsl_distro.clone(),
                    command: cmd,
                    scratch_dir: ctx.scratch_dir.clone(),
                    env: ctx.env_overrides.clone(),
                    proxy_inherit: self.wsl_proxy_inherit,
                    timeout_secs: ctx.task.timeout_secs,
                };
                let res = run_wsl_tmux(
                    spec,
                    ctx.worker_id.clone(),
                    ctx.task.task_id.clone(),
                    ctx.cancel.clone(),
                    ctx.output_tx.clone(),
                    ctx.heartbeat_tx.clone(),
                )
                .await?;
                finalize_tmux_outcome(self.adapter_id(), self.exec_env, &ctx, res)
            }
            ExecEnv::NativeApi => Err(SwarmError::ExecEnvUnsupported(
                "PtyCliAdapter does not support native_api".to_string(),
            )),
        }
    }
}

/// Native Strata / OpenAI-compatible LLM adapter operating directly via `LlmClient`.
#[derive(Clone)]
pub struct NativeStrataAdapter {
    id: String,
    client: Arc<dyn LlmClient>,
    max_ctx: usize,
    specialties: Vec<String>,
}

impl NativeStrataAdapter {
    pub fn new(
        id: impl Into<String>,
        client: Arc<dyn LlmClient>,
        max_ctx: usize,
        specialties: Vec<String>,
    ) -> Self {
        Self {
            id: id.into(),
            client,
            max_ctx,
            specialties,
        }
    }
}

#[async_trait]
impl AgentAdapter for NativeStrataAdapter {
    fn adapter_id(&self) -> &str {
        &self.id
    }

    fn kind(&self) -> CliAgentKind {
        CliAgentKind::NativeStrata
    }

    fn exec_env(&self) -> ExecEnv {
        ExecEnv::NativeApi
    }

    fn max_ctx(&self) -> usize {
        self.max_ctx
    }

    fn specialties(&self) -> &[String] {
        &self.specialties
    }

    async fn execute_task(&self, ctx: AdapterExecContext) -> SwarmResult<AgentTaskOutcome> {
        let start = Instant::now();
        let prompt = compose_task_prompt(&ctx.task);
        let prompt_tokens = estimate_tokens(&prompt);

        ctx.heartbeat_tx.send_modify(|hb| {
            hb.state = WorkerLifecycleState::Running;
            hb.estimated_tokens = prompt_tokens;
            hb.last_beat_at_ms = now_epoch_ms();
        });

        let req = ChatCompletionRequest {
            model: self.client.model_name().to_string(),
            messages: vec![
                ChatMessage::system(
                    "You are a Handler v0.2 Swarm specialist executing a focused security analysis micro-task. Report strictly verifiable facts and concrete outputs.",
                ),
                ChatMessage::user(prompt),
            ],
            temperature: Some(0.1),
            max_tokens: Some(self.client.max_output_tokens() as u32),
            response_format: None,
        };

        let timeout = Duration::from_secs(ctx.task.timeout_secs.max(1));
        let resp = tokio::select! {
            _ = ctx.cancel.cancelled() => {
                return Err(SwarmError::Cancelled);
            }
            _ = tokio::time::sleep(timeout) => {
                return Err(SwarmError::WorkerTimedOut {
                    worker_id: ctx.worker_id,
                    timeout_secs: ctx.task.timeout_secs,
                    partial_output: String::new(),
                });
            }
            res = self.client.chat(&req) => res,
        };

        match resp {
            Ok(chat_resp) => {
                let text = chat_resp.first_content().unwrap_or("").to_string();
                let total_tokens = prompt_tokens + estimate_tokens(&text);
                let now = now_epoch_ms();
                let _ = ctx.output_tx.try_send(WorkerOutputChunk {
                    worker_id: ctx.worker_id.clone(),
                    task_id: ctx.task.task_id.clone(),
                    text: text.clone(),
                    is_stderr: false,
                    timestamp_ms: now,
                });
                ctx.heartbeat_tx.send_modify(|hb| {
                    hb.estimated_tokens = total_tokens;
                    hb.last_output_at_ms = now;
                    hb.last_beat_at_ms = now;
                    hb.state = WorkerLifecycleState::Completed;
                });

                Ok(AgentTaskOutcome {
                    worker_id: ctx.worker_id,
                    task_id: ctx.task.task_id,
                    adapter: self.id.clone(),
                    exec_env: ExecEnv::NativeApi,
                    exit_code: Some(0),
                    timed_out: false,
                    rate_limited: false,
                    context_saturated: false,
                    output_text: text,
                    evidence_path: None,
                    estimated_tokens: total_tokens,
                    duration_ms: start.elapsed().as_millis() as u64,
                })
            }
            Err(LlmError::ApiError { status: 429, body }) => Ok(AgentTaskOutcome {
                worker_id: ctx.worker_id,
                task_id: ctx.task.task_id,
                adapter: self.id.clone(),
                exec_env: ExecEnv::NativeApi,
                exit_code: Some(1),
                timed_out: false,
                rate_limited: true,
                context_saturated: false,
                output_text: body,
                evidence_path: None,
                estimated_tokens: prompt_tokens,
                duration_ms: start.elapsed().as_millis() as u64,
            }),
            Err(err) => Err(SwarmError::WorkerCrashed {
                worker_id: ctx.worker_id,
                exit_code: Some(1),
                partial_output: err.to_string(),
            }),
        }
    }
}

/// Materializes all configured `[agent_groups]` into dual-channel `AgentAdapter` instances.
pub fn build_adapters_from_config(
    cfg: &GlobalConfig,
    gw_state: Option<Arc<GatewayState>>,
) -> SwarmResult<HashMap<String, Vec<Arc<dyn AgentAdapter>>>> {
    let mut map: HashMap<String, Vec<Arc<dyn AgentAdapter>>> = HashMap::new();

    for (group_name, group_cfg) in &cfg.agent_groups {
        let mut adapters: Vec<Arc<dyn AgentAdapter>> = Vec::new();
        for (idx, member) in group_cfg.members.iter().enumerate() {
            if member.kind == "cli_agent" {
                let adapter_name = member
                    .adapter
                    .as_deref()
                    .unwrap_or("custom")
                    .to_ascii_lowercase();
                let exec_env = member
                    .exec_env
                    .as_deref()
                    .map(ExecEnv::parse)
                    .transpose()?
                    .unwrap_or(ExecEnv::Host);
                let id = member
                    .id
                    .clone()
                    .unwrap_or_else(|| format!("{group_name}:{adapter_name}:{idx}"));
                let max_ctx = member.max_ctx;
                let specialties = member.specialties.clone();
                let distro = cfg.shell.wsl_distro.clone();

                let adapter: Arc<dyn AgentAdapter> = match adapter_name.as_str() {
                    "cyberstrike" => Arc::new(CyberStrikeAdapter::new(
                        id,
                        exec_env,
                        distro,
                        cfg.shell.wsl_proxy_inherit,
                        max_ctx,
                        specialties,
                    )?),
                    "claude_code" | "claude" => Arc::new(PtyCliAdapter::claude_code(
                        id,
                        exec_env,
                        distro,
                        max_ctx,
                        specialties,
                    )?),
                    "codex" => Arc::new(PtyCliAdapter::codex(
                        id,
                        exec_env,
                        distro,
                        max_ctx,
                        specialties,
                    )?),
                    "gemini_cli" | "gemini" => Arc::new(PtyCliAdapter::gemini_cli(
                        id,
                        exec_env,
                        distro,
                        max_ctx,
                        specialties,
                    )?),
                    other => Arc::new(PtyCliAdapter::custom(
                        id,
                        CliAgentKind::Custom(other.to_string()),
                        exec_env,
                        other,
                        vec!["{prompt}".to_string()],
                        None,
                        distro,
                        cfg.shell.wsl_proxy_inherit,
                        max_ctx,
                        specialties,
                    )?),
                };
                adapters.push(adapter);
            } else if member.kind == "native_llm" {
                let id = member
                    .id
                    .clone()
                    .unwrap_or_else(|| format!("{group_name}:{}:{idx}", member.model));
                let client: Arc<dyn LlmClient> = if let Some(ref state) = gw_state {
                    Arc::new(GatewayLlmClient::new(
                        Arc::clone(state),
                        format!("group/{group_name}"),
                        member.max_ctx,
                        member.max_output_tokens,
                    ))
                } else if let Some(provider) = cfg.providers.get(&member.provider) {
                    let api_key = if let Some(ref store) = gw_state {
                        resolve_secret_ref(provider.effective_key_ref(), store.secrets.as_ref())
                            .unwrap_or_default()
                    } else {
                        provider.api_key.clone()
                    };
                    Arc::new(
                        OpenAiCompatClient::new(
                            &provider.base_url,
                            api_key,
                            &member.model,
                            member.max_ctx,
                            cfg.runtime.default_timeout_secs.max(300),
                        )?
                        .with_max_output_tokens(member.max_output_tokens),
                    )
                } else {
                    continue;
                };

                adapters.push(Arc::new(NativeStrataAdapter::new(
                    id,
                    client,
                    member.max_ctx,
                    member.specialties.clone(),
                )));
            }
        }
        map.insert(group_name.clone(), adapters);
    }

    Ok(map)
}

fn finalize_pty_outcome(
    adapter_id: &str,
    exec_env: ExecEnv,
    ctx: &AdapterExecContext,
    res: crate::pty_channel::PtyExecutionResult,
) -> SwarmResult<AgentTaskOutcome> {
    if res.cancelled {
        return Err(SwarmError::Cancelled);
    }
    if res.timed_out {
        return Err(SwarmError::WorkerTimedOut {
            worker_id: ctx.worker_id.clone(),
            timeout_secs: ctx.task.timeout_secs,
            partial_output: res.output,
        });
    }
    let rate_limited = detect_rate_limit_signal(&res.output);
    let tokens = estimate_tokens(&res.output);
    if rate_limited {
        return Ok(AgentTaskOutcome {
            worker_id: ctx.worker_id.clone(),
            task_id: ctx.task.task_id.clone(),
            adapter: adapter_id.to_string(),
            exec_env,
            exit_code: res.exit_code,
            timed_out: false,
            rate_limited: true,
            context_saturated: false,
            output_text: res.output,
            evidence_path: None,
            estimated_tokens: tokens,
            duration_ms: res.duration_ms,
        });
    }
    if res.exit_code != Some(0) {
        return Err(SwarmError::WorkerCrashed {
            worker_id: ctx.worker_id.clone(),
            exit_code: res.exit_code,
            partial_output: res.output,
        });
    }

    ctx.heartbeat_tx.send_modify(|hb| {
        hb.state = WorkerLifecycleState::Completed;
        hb.last_beat_at_ms = now_epoch_ms();
    });

    Ok(AgentTaskOutcome {
        worker_id: ctx.worker_id.clone(),
        task_id: ctx.task.task_id.clone(),
        adapter: adapter_id.to_string(),
        exec_env,
        exit_code: res.exit_code,
        timed_out: false,
        rate_limited: false,
        context_saturated: false,
        output_text: res.output,
        evidence_path: None,
        estimated_tokens: tokens,
        duration_ms: res.duration_ms,
    })
}

fn finalize_tmux_outcome(
    adapter_id: &str,
    exec_env: ExecEnv,
    ctx: &AdapterExecContext,
    res: crate::wsl_tmux_channel::WslTmuxExecutionResult,
) -> SwarmResult<AgentTaskOutcome> {
    if res.cancelled {
        return Err(SwarmError::Cancelled);
    }
    if res.timed_out {
        return Err(SwarmError::WorkerTimedOut {
            worker_id: ctx.worker_id.clone(),
            timeout_secs: ctx.task.timeout_secs,
            partial_output: res.output,
        });
    }
    let rate_limited = detect_rate_limit_signal(&res.output);
    let tokens = estimate_tokens(&res.output);
    if rate_limited {
        return Ok(AgentTaskOutcome {
            worker_id: ctx.worker_id.clone(),
            task_id: ctx.task.task_id.clone(),
            adapter: adapter_id.to_string(),
            exec_env,
            exit_code: res.exit_code,
            timed_out: false,
            rate_limited: true,
            context_saturated: false,
            output_text: res.output,
            evidence_path: None,
            estimated_tokens: tokens,
            duration_ms: res.duration_ms,
        });
    }
    if res.crashed_without_exit_marker || res.exit_code != Some(0) {
        return Err(SwarmError::WorkerCrashed {
            worker_id: ctx.worker_id.clone(),
            exit_code: res.exit_code,
            partial_output: res.output,
        });
    }

    ctx.heartbeat_tx.send_modify(|hb| {
        hb.state = WorkerLifecycleState::Completed;
        hb.last_beat_at_ms = now_epoch_ms();
    });

    Ok(AgentTaskOutcome {
        worker_id: ctx.worker_id.clone(),
        task_id: ctx.task.task_id.clone(),
        adapter: adapter_id.to_string(),
        exec_env,
        exit_code: res.exit_code,
        timed_out: false,
        rate_limited: false,
        context_saturated: false,
        output_text: res.output,
        evidence_path: None,
        estimated_tokens: tokens,
        duration_ms: res.duration_ms,
    })
}

fn compose_task_prompt(task: &SwarmTask) -> String {
    match task.handoff_context.as_deref() {
        Some(handoff) if !handoff.trim().is_empty() => format!(
            "{}\n\n[WATCHDOG HANDOFF CONTEXT]\n{}",
            task.prompt,
            handoff.trim()
        ),
        _ => task.prompt.clone(),
    }
}

fn write_prompt_file(scratch_dir: &Path, task_id: &str, prompt: &str) -> SwarmResult<PathBuf> {
    fs::create_dir_all(scratch_dir).map_err(|source| SwarmError::Io {
        path: scratch_dir.to_path_buf(),
        source,
    })?;
    let safe_id: String = task_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let path = scratch_dir.join(format!(".prompt_{safe_id}.md"));
    fs::write(&path, prompt).map_err(|source| SwarmError::Io {
        path: path.clone(),
        source,
    })?;
    Ok(path)
}

fn to_wsl_or_native_path(path: &Path) -> SwarmResult<String> {
    if cfg!(windows) {
        Ok(win_to_wsl_path(&path.to_string_lossy())?)
    } else {
        Ok(path.to_string_lossy().into_owned())
    }
}

fn substitute_placeholders(
    tpl: &str,
    prompt: &str,
    prompt_file: &Path,
    scratch_dir: &Path,
    task_id: &str,
) -> String {
    tpl.replace("{prompt}", prompt)
        .replace("{prompt_file}", &prompt_file.display().to_string())
        .replace("{scratch}", &scratch_dir.display().to_string())
        .replace("{task_id}", task_id)
}

fn substitute_placeholders_unix(
    tpl: &str,
    prompt: &str,
    prompt_file_unix: &str,
    scratch_unix: &str,
    task_id: &str,
) -> String {
    tpl.replace("{prompt}", prompt)
        .replace("{prompt_file}", prompt_file_unix)
        .replace("{scratch}", scratch_unix)
        .replace("{task_id}", task_id)
}
