use serde::{Deserialize, Serialize};

use crate::error::{LlmError, LlmResult};

/// OpenAI-compatible chat message role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    System,
    User,
    Assistant,
    Tool,
}

/// OpenAI-compatible chat message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::System,
            content: content.into(),
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::User,
            content: content.into(),
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::Assistant,
            content: content.into(),
        }
    }
}

/// Optional response format hint for OpenAI-compatible endpoints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResponseFormat {
    #[serde(rename = "type")]
    pub kind: String,
}

impl ResponseFormat {
    pub fn json_object() -> Self {
        Self {
            kind: "json_object".to_string(),
        }
    }
}

/// OpenAI-compatible `/v1/chat/completions` request payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatCompletionRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_format: Option<ResponseFormat>,
}

/// OpenAI-compatible `/v1/chat/completions` response payload.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ChatCompletionResponse {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub choices: Vec<ChatChoice>,
    #[serde(default)]
    pub usage: Option<UsageStats>,
}

impl ChatCompletionResponse {
    pub fn first_content(&self) -> Option<&str> {
        self.choices
            .first()
            .and_then(|c| c.message.content.as_deref())
            .filter(|s| !s.trim().is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ChatChoice {
    #[serde(default)]
    pub index: usize,
    pub message: ChoiceMessage,
    #[serde(default)]
    pub finish_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ChoiceMessage {
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub content: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UsageStats {
    #[serde(default)]
    pub prompt_tokens: u32,
    #[serde(default)]
    pub completion_tokens: u32,
    #[serde(default)]
    pub total_tokens: u32,
}

/// Strata & Cloud KV-cache context budget tiers (`16K` .. `1M`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContextTier {
    #[default]
    Tier1,
    Tier2,
    Tier3,
    Tier4,
    Tier5,
}

impl ContextTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Tier1 => "tier1",
            Self::Tier2 => "tier2",
            Self::Tier3 => "tier3",
            Self::Tier4 => "tier4",
            Self::Tier5 => "tier5",
        }
    }

    pub fn default_token_limit(&self) -> usize {
        match self {
            Self::Tier1 => 16_384,
            Self::Tier2 => 48_000,
            Self::Tier3 => 262_144,
            Self::Tier4 => 524_288,
            Self::Tier5 => 1_048_576,
        }
    }

    pub fn from_context_tokens(tokens: usize) -> Self {
        if tokens <= 32_768 {
            Self::Tier1
        } else if tokens <= 131_072 {
            Self::Tier2
        } else if tokens <= 262_144 {
            Self::Tier3
        } else if tokens <= 524_288 {
            Self::Tier4
        } else {
            Self::Tier5
        }
    }

    pub fn effective_limit(&self, model_max_ctx: usize) -> usize {
        let tier_cap = self.default_token_limit();
        if model_max_ctx == 0 {
            tier_cap
        } else {
            tier_cap.min(model_max_ctx)
        }
    }

    /// Computes input token budget ensuring `input_budget + reserve_output_tokens <= model_max_ctx`
    /// while respecting the selected Tier cap (and without collapsing Tier1/Tier2 on 256K models).
    pub fn input_budget(&self, model_max_ctx: usize, reserve_output_tokens: usize) -> usize {
        let tier_cap = self.default_token_limit();
        if model_max_ctx == 0 {
            tier_cap.saturating_sub(reserve_output_tokens)
        } else {
            tier_cap.min(model_max_ctx.saturating_sub(reserve_output_tokens))
        }
    }
}

/// Probe mechanism selected by the Planner for an atomic micro-task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeKind {
    #[default]
    Bash,
    Skill,
    Mcp,
}

impl ProbeKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Bash => "bash",
            Self::Skill => "skill",
            Self::Mcp => "mcp",
        }
    }
}

/// Atomic, falsifiable micro-task produced by the Planner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MicroTask {
    pub title: String,
    pub hypothesis: String,
    #[serde(default)]
    pub probe_kind: ProbeKind,
    #[serde(default)]
    pub skill_name: Option<String>,
    pub command_or_tool: String,
    pub success_criteria: String,
    #[serde(default)]
    pub tier: ContextTier,
}

/// Structured plan returned by the Planner (`1..=5` micro-tasks).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MicroTaskPlan {
    pub tasks: Vec<MicroTask>,
}

impl MicroTaskPlan {
    pub const MAX_PARALLEL_TASKS: usize = 5;

    pub fn validate(&self) -> LlmResult<()> {
        if self.tasks.is_empty() {
            return Err(LlmError::Validation(
                "micro-task plan must contain at least 1 task".to_string(),
            ));
        }
        if self.tasks.len() > Self::MAX_PARALLEL_TASKS {
            return Err(LlmError::Validation(format!(
                "micro-task plan has {} tasks, exceeding limit of {}",
                self.tasks.len(),
                Self::MAX_PARALLEL_TASKS
            )));
        }
        for (idx, task) in self.tasks.iter().enumerate() {
            if task.title.trim().is_empty() {
                return Err(LlmError::Validation(format!(
                    "task[{idx}] has empty title"
                )));
            }
            if task.hypothesis.trim().is_empty() {
                return Err(LlmError::Validation(format!(
                    "task[{idx}] ('{}') has empty hypothesis",
                    task.title
                )));
            }
            if task.command_or_tool.trim().is_empty() {
                return Err(LlmError::Validation(format!(
                    "task[{idx}] ('{}') has empty command_or_tool",
                    task.title
                )));
            }
            if task.success_criteria.trim().is_empty() {
                return Err(LlmError::Validation(format!(
                    "task[{idx}] ('{}') has empty success_criteria",
                    task.title
                )));
            }
        }
        Ok(())
    }
}

/// Compact recalled experience hint injected into the Planner prompt from `handler-brain`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannerMemoryHint {
    pub card_id: String,
    pub title: String,
    pub category: String,
    pub target_fingerprint: String,
    pub trigger_condition: String,
    pub payload_template: String,
    #[serde(default)]
    pub pitfalls: Vec<String>,
    pub confidence: f32,
}
