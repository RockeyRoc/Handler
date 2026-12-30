//! Prompt section primitives, KV-Cache dynamic boundary sentinel, and `/context` audit DTOs.

use serde::{Deserialize, Serialize};

use crate::hash::{estimate_tokens, sha256_hex};

/// Sentinel separating globally cacheable static prefix sections from session-dynamic sections.
/// Downstream LLM adapters (Anthropic Messages / OpenAI Responses) place `cache_control: ephemeral`
/// immediately before this boundary so dynamic tail updates never invalidate static KV-Cache.
pub const SYSTEM_PROMPT_DYNAMIC_BOUNDARY: &str = "__SYSTEM_PROMPT_DYNAMIC_BOUNDARY__";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CachePolicy {
    /// Byte-stable across turns and sessions (placed before `SYSTEM_PROMPT_DYNAMIC_BOUNDARY`).
    StaticGlobal,
    /// Computed once per session and cached until `/clear`, `/compact`, or workspace switch.
    SessionCached,
    /// Explicitly allowed to recompute per turn with a documented cache-break reason.
    DangerousUncached { reason: String },
}

impl CachePolicy {
    pub fn label(&self) -> &'static str {
        match self {
            Self::StaticGlobal => "StaticGlobal",
            Self::SessionCached => "SessionCached",
            Self::DangerousUncached { .. } => "Uncached",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptSection {
    pub name: String,
    pub cache_policy: CachePolicy,
    pub content: String,
    pub byte_len: usize,
    pub estimated_tokens: usize,
}

impl PromptSection {
    pub fn static_global(name: impl Into<String>, content: impl Into<String>) -> Self {
        Self::new(name, CachePolicy::StaticGlobal, content)
    }

    pub fn session_cached(name: impl Into<String>, content: impl Into<String>) -> Self {
        Self::new(name, CachePolicy::SessionCached, content)
    }

    pub fn dangerous_uncached(
        name: impl Into<String>,
        reason: impl Into<String>,
        content: impl Into<String>,
    ) -> Self {
        Self::new(
            name,
            CachePolicy::DangerousUncached {
                reason: reason.into(),
            },
            content,
        )
    }

    pub fn new(
        name: impl Into<String>,
        cache_policy: CachePolicy,
        content: impl Into<String>,
    ) -> Self {
        let content = content.into();
        let byte_len = content.len();
        let estimated_tokens = estimate_tokens(&content);
        Self {
            name: name.into(),
            cache_policy,
            content,
            byte_len,
            estimated_tokens,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextSectionAudit {
    pub name: String,
    pub cache_policy: String,
    pub uncached_reason: Option<String>,
    pub bytes: usize,
    pub estimated_tokens: usize,
    pub before_boundary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptContextSnapshot {
    pub static_prefix_sha256: String,
    pub static_bytes: usize,
    pub static_estimated_tokens: usize,
    pub dynamic_bytes: usize,
    pub dynamic_estimated_tokens: usize,
    pub total_estimated_tokens: usize,
    pub cache_break_detected: bool,
    pub cache_break_reason: Option<String>,
    pub sections: Vec<ContextSectionAudit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssembledSystemPrompt {
    pub static_prefix: String,
    pub dynamic_tail: String,
    pub static_prefix_sha256: String,
    pub sections: Vec<PromptSection>,
    pub cache_break_detected: bool,
    pub cache_break_reason: Option<String>,
    pub total_estimated_tokens: usize,
}

impl AssembledSystemPrompt {
    /// Builds an assembled system prompt from ordered sections, partitioning strictly
    /// around `SYSTEM_PROMPT_DYNAMIC_BOUNDARY`.
    pub fn from_sections(
        sections: Vec<PromptSection>,
        previous_static_sha256: Option<&str>,
    ) -> Self {
        let mut static_parts = Vec::new();
        let mut dynamic_parts = Vec::new();
        let mut ordered = Vec::with_capacity(sections.len());

        // StaticGlobal sections always precede the boundary to guarantee KV-Cache prefix stability.
        for sec in sections.iter().filter(|s| matches!(s.cache_policy, CachePolicy::StaticGlobal)) {
            if !sec.content.trim().is_empty() {
                static_parts.push(sec.content.trim().to_string());
                ordered.push(sec.clone());
            }
        }
        for sec in sections.iter().filter(|s| !matches!(s.cache_policy, CachePolicy::StaticGlobal)) {
            if !sec.content.trim().is_empty() {
                dynamic_parts.push(sec.content.trim().to_string());
                ordered.push(sec.clone());
            }
        }

        let static_prefix = static_parts.join("\n\n");
        let dynamic_tail = dynamic_parts.join("\n\n");
        let static_prefix_sha256 = sha256_hex(static_prefix.as_bytes());

        let (cache_break_detected, cache_break_reason) = match previous_static_sha256 {
            Some(prev) if !prev.is_empty() && prev != static_prefix_sha256 => (
                true,
                Some(format!(
                    "static prefix SHA-256 changed ({} -> {})",
                    &prev[..prev.len().min(12)],
                    &static_prefix_sha256[..12]
                )),
            ),
            _ => (false, None),
        };

        let total_estimated_tokens =
            estimate_tokens(&static_prefix) + estimate_tokens(&dynamic_tail);

        Self {
            static_prefix,
            dynamic_tail,
            static_prefix_sha256,
            sections: ordered,
            cache_break_detected,
            cache_break_reason,
            total_estimated_tokens,
        }
    }

    /// Returns `(static_prefix, dynamic_tail)` for explicit cache-control breakpoint adapters.
    pub fn split_for_cache_control(&self) -> (&str, &str) {
        (&self.static_prefix, &self.dynamic_tail)
    }

    /// Renders the complete system prompt with `SYSTEM_PROMPT_DYNAMIC_BOUNDARY` between static and dynamic layers.
    pub fn render_with_boundary(&self) -> String {
        if self.dynamic_tail.trim().is_empty() {
            self.static_prefix.clone()
        } else {
            format!(
                "{}\n\n{}\n\n{}",
                self.static_prefix, SYSTEM_PROMPT_DYNAMIC_BOUNDARY, self.dynamic_tail
            )
        }
    }

    /// Renders the plain system prompt without the internal boundary marker (for single-string APIs).
    pub fn render_plain(&self) -> String {
        if self.dynamic_tail.trim().is_empty() {
            self.static_prefix.clone()
        } else {
            format!("{}\n\n{}", self.static_prefix, self.dynamic_tail)
        }
    }

    /// Produces a `/context` audit snapshot for CLI and Desktop UI inspection.
    pub fn audit_snapshot(&self) -> PromptContextSnapshot {
        let mut static_bytes = 0usize;
        let mut static_estimated_tokens = 0usize;
        let mut dynamic_bytes = 0usize;
        let mut dynamic_estimated_tokens = 0usize;
        let mut audits = Vec::with_capacity(self.sections.len());

        for sec in &self.sections {
            let before = matches!(sec.cache_policy, CachePolicy::StaticGlobal);
            if before {
                static_bytes += sec.byte_len;
                static_estimated_tokens += sec.estimated_tokens;
            } else {
                dynamic_bytes += sec.byte_len;
                dynamic_estimated_tokens += sec.estimated_tokens;
            }
            let uncached_reason = match &sec.cache_policy {
                CachePolicy::DangerousUncached { reason } => Some(reason.clone()),
                _ => None,
            };
            audits.push(ContextSectionAudit {
                name: sec.name.clone(),
                cache_policy: sec.cache_policy.label().to_string(),
                uncached_reason,
                bytes: sec.byte_len,
                estimated_tokens: sec.estimated_tokens,
                before_boundary: before,
            });
        }

        PromptContextSnapshot {
            static_prefix_sha256: self.static_prefix_sha256.clone(),
            static_bytes,
            static_estimated_tokens,
            dynamic_bytes,
            dynamic_estimated_tokens,
            total_estimated_tokens: self.total_estimated_tokens,
            cache_break_detected: self.cache_break_detected,
            cache_break_reason: self.cache_break_reason.clone(),
            sections: audits,
        }
    }
}
