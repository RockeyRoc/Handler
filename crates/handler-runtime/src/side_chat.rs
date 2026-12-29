//! Real `/btw` Companion Side-Chat Engine (`side_chat.rs`, Handler v0.8.0).
//!
//! Guarantees:
//! 1. Independent execution coroutine — NEVER queues behind or interrupts the active main turn.
//! 2. Zero main-history pollution — reads only a read-only `SideChatContextSnapshot` (compressed
//!    blackboard + plan summary + artifact index); main thread message list & KV-Cache prefix
//!    remain byte-for-byte untouched.
//! 3. Two high-value feedback actions into the running main thread:
//!    - `steer_main`: enqueues a high-priority Steering directive applied on the next main turn.
//!    - `pin_blackboard`: writes a verified fact to the shared Sapper-v2 blackboard visible to
//!      all native subagents and Swarm external CLIs.

use chrono::Utc;
use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Read-only snapshot of main task state supplied to `/btw` side chat.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SideChatContextSnapshot {
    pub thread_id: String,
    #[serde(default)]
    pub blackboard_facts: Vec<String>,
    #[serde(default)]
    pub plan_summary: String,
    #[serde(default)]
    pub artifact_paths: Vec<String>,
    #[serde(default)]
    pub active_model: Option<String>,
}

/// Single message in the independent `/btw` companion conversation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SideChatMessage {
    pub id: String,
    pub thread_id: String,
    pub role: String, // "user" | "assistant"
    pub content: String,
    pub model_used: String,
    pub created_at: String,
    #[serde(default)]
    pub steered_to_main: bool,
    #[serde(default)]
    pub pinned_to_blackboard: bool,
}

/// High-priority steering instruction delivered from `/btw` to the active main Agent / Commander.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SteeringDirective {
    pub id: String,
    pub thread_id: String,
    pub source: String,
    pub directive: String,
    pub created_at: String,
}

/// Structured fact pinned onto the shared Sapper-v2 blackboard.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlackboardFact {
    pub id: String,
    pub thread_id: String,
    pub fact: String,
    pub source: String,
    #[serde(default)]
    pub evidence_path: Option<String>,
    pub created_at: String,
}

/// Thread-safe side-chat + steering + blackboard coordinator owned by `HandlerRuntime` / `handler-server`.
#[derive(Default)]
pub struct SideChatEngine {
    histories: DashMap<String, Vec<SideChatMessage>>,
    steering_queues: DashMap<String, Vec<SteeringDirective>>,
    blackboard: DashMap<String, Vec<BlackboardFact>>,
    selected_models: DashMap<String, String>,
}

impl SideChatEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_model(&self, thread_id: &str, model: impl Into<String>) {
        self.selected_models
            .insert(thread_id.to_string(), model.into());
    }

    pub fn model_for(&self, thread_id: &str) -> String {
        self.selected_models
            .get(thread_id)
            .map(|v| v.value().clone())
            .unwrap_or_else(|| "judge/fast".to_string())
    }

    /// Processes a `/btw <question>` query against a read-only context snapshot without touching
    /// main thread messages. Uses `custom_answer` if provided by an upstream fast LLM call,
    /// otherwise synthesizes a deterministic grounded response from the snapshot & `@` references.
    pub fn ask(
        &self,
        snapshot: &SideChatContextSnapshot,
        question: &str,
        model_override: Option<&str>,
        custom_answer: Option<String>,
    ) -> SideChatMessage {
        let model_used = model_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| self.model_for(&snapshot.thread_id));

        let user_msg = SideChatMessage {
            id: format!("btw_u_{}", &Uuid::new_v4().simple().to_string()[..8]),
            thread_id: snapshot.thread_id.clone(),
            role: "user".to_string(),
            content: question.trim().to_string(),
            model_used: model_used.clone(),
            created_at: Utc::now().to_rfc3339(),
            steered_to_main: false,
            pinned_to_blackboard: false,
        };

        let answer_body = custom_answer.unwrap_or_else(|| {
            let mut parts = Vec::new();
            parts.push(format!("针对你的侧聊问题「{}」：", question.trim()));
            let pinned = self.list_blackboard(&snapshot.thread_id);
            let total_facts = snapshot.blackboard_facts.len() + pinned.len();
            if total_facts > 0 {
                parts.push(format!(
                    "当前黑板已记录 {} 条核实事实（主线只读快照未受干扰）。",
                    total_facts
                ));
                for f in snapshot.blackboard_facts.iter().take(3) {
                    parts.push(format!("- [黑板] {f}"));
                }
                for f in pinned.iter().rev().take(3) {
                    parts.push(format!("- [侧聊沉淀] {}", f.fact));
                }
            }
            if !snapshot.plan_summary.trim().is_empty() {
                parts.push(format!("当前主线计划：{}", snapshot.plan_summary.trim()));
            }
            let mentioned_artifacts: Vec<&String> = snapshot
                .artifact_paths
                .iter()
                .filter(|p| {
                    question.contains('@')
                        && question
                            .to_ascii_lowercase()
                            .contains(&p.to_ascii_lowercase())
                })
                .collect();
            if !mentioned_artifacts.is_empty() {
                parts.push(format!(
                    "已关联引用交付物：{}",
                    mentioned_artifacts
                        .iter()
                        .map(|s| format!("`{s}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            } else if !snapshot.artifact_paths.is_empty() {
                parts.push(format!(
                    "可用交付物索引（{} 项，可用 `@` 引用）：{}",
                    snapshot.artifact_paths.len(),
                    snapshot
                        .artifact_paths
                        .iter()
                        .take(4)
                        .map(|s| format!("`{s}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
            parts.push(
                "如需让正在运行的主 Agent / Commander 立即采纳此结论，可点击「注入主线指令 (Steer)」或「沉淀到黑板 (Pin)」。"
                    .to_string(),
            );
            parts.join("\n")
        });

        let assistant_msg = SideChatMessage {
            id: format!("btw_a_{}", &Uuid::new_v4().simple().to_string()[..8]),
            thread_id: snapshot.thread_id.clone(),
            role: "assistant".to_string(),
            content: answer_body,
            model_used,
            created_at: Utc::now().to_rfc3339(),
            steered_to_main: false,
            pinned_to_blackboard: false,
        };

        let mut entry = self
            .histories
            .entry(snapshot.thread_id.clone())
            .or_default();
        entry.push(user_msg);
        entry.push(assistant_msg.clone());
        assistant_msg
    }

    pub fn list_messages(&self, thread_id: &str) -> Vec<SideChatMessage> {
        self.histories
            .get(thread_id)
            .map(|v| v.value().clone())
            .unwrap_or_default()
    }

    /// Action 1: Enqueues a high-priority Steering directive to be injected into the main thread's next turn.
    pub fn steer_main(
        &self,
        thread_id: &str,
        directive: impl Into<String>,
        message_id: Option<&str>,
    ) -> SteeringDirective {
        let item = SteeringDirective {
            id: format!("steer_{}", &Uuid::new_v4().simple().to_string()[..8]),
            thread_id: thread_id.to_string(),
            source: "side_chat_btw".to_string(),
            directive: directive.into(),
            created_at: Utc::now().to_rfc3339(),
        };
        self.steering_queues
            .entry(thread_id.to_string())
            .or_default()
            .push(item.clone());
        if let Some(mid) = message_id {
            if let Some(mut hist) = self.histories.get_mut(thread_id) {
                if let Some(m) = hist.iter_mut().find(|m| m.id == mid) {
                    m.steered_to_main = true;
                }
            }
        }
        item
    }

    /// Consumes all pending Steering directives for `thread_id` at the start of the next main turn.
    pub fn drain_steering_directives(&self, thread_id: &str) -> Vec<SteeringDirective> {
        self.steering_queues
            .remove(thread_id)
            .map(|(_, v)| v)
            .unwrap_or_default()
    }

    /// Peeks pending Steering directives without draining them.
    pub fn pending_steering_directives(&self, thread_id: &str) -> Vec<SteeringDirective> {
        self.steering_queues
            .get(thread_id)
            .map(|v| v.value().clone())
            .unwrap_or_default()
    }

    /// Action 2: Pins a verified fact into the thread's shared Sapper-v2 blackboard.
    pub fn pin_blackboard(
        &self,
        thread_id: &str,
        fact: impl Into<String>,
        source: impl Into<String>,
        evidence_path: Option<String>,
        message_id: Option<&str>,
    ) -> BlackboardFact {
        let item = BlackboardFact {
            id: format!("bb_{}", &Uuid::new_v4().simple().to_string()[..8]),
            thread_id: thread_id.to_string(),
            fact: fact.into(),
            source: source.into(),
            evidence_path,
            created_at: Utc::now().to_rfc3339(),
        };
        self.blackboard
            .entry(thread_id.to_string())
            .or_default()
            .push(item.clone());
        if let Some(mid) = message_id {
            if let Some(mut hist) = self.histories.get_mut(thread_id) {
                if let Some(m) = hist.iter_mut().find(|m| m.id == mid) {
                    m.pinned_to_blackboard = true;
                }
            }
        }
        item
    }

    pub fn list_blackboard(&self, thread_id: &str) -> Vec<BlackboardFact> {
        self.blackboard
            .get(thread_id)
            .map(|v| v.value().clone())
            .unwrap_or_default()
    }
}
