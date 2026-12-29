//! Native Fused Cluster Control Plane, Hard Mode Boundary, Zero-Baggage Reviewer,
//! Sapper-v2 Blackboard Relay & Zero-Trust Remote Runner Pool (Handler v0.8.0).
//!
//! Clean-room Apache-2.0 implementation built natively on Handler's existing routing groups,
//! Agent Gateway (`:6520/v1`), and Sapper-v2 blackboard.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use chrono::{DateTime, Duration, Utc};
use handler_core::{AgentGroupConfig, ExecutionMode, sha256_hex};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

// ============================================================================
// 1. Hard Execution Mode Boundary (`MasterWorker` vs `Swarm`)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ExecutorOrigin {
    NativeSingle,
    InternalPresetSubagent { specialist_id: String },
    ExternalCli { cli_id: String },
    RemoteRunner { runner_id: String },
}

pub struct ModeExecutorPolicy;

impl ModeExecutorPolicy {
    /// Enforces the strict v0.8.0 boundary:
    /// - `Fast` / `Solo`: only single native executor.
    /// - `MasterWorker`: ONLY Handler internal preset subagents (100% rejects External CLI & Remote Runners).
    /// - `Swarm`: full cluster — internal subagents + enabled External CLIs + Remote Runners.
    pub fn validate_dispatch(mode: ExecutionMode, origin: &ExecutorOrigin) -> Result<(), String> {
        match (mode, origin) {
            (ExecutionMode::Fast | ExecutionMode::Solo, ExecutorOrigin::NativeSingle) => Ok(()),
            (ExecutionMode::Fast | ExecutionMode::Solo, other) => Err(format!(
                "模式 `{}` 仅允许单核原生执行器，拒绝调度 {:?}",
                mode.as_str(),
                other
            )),
            (
                ExecutionMode::MasterWorker,
                ExecutorOrigin::NativeSingle | ExecutorOrigin::InternalPresetSubagent { .. },
            ) => Ok(()),
            (ExecutionMode::MasterWorker, ExecutorOrigin::ExternalCli { cli_id }) => Err(format!(
                "MasterWorker（主从模式）仅允许内部预设子智能体，严禁拉起外部 CLI `{cli_id}`；如需联动外部 CLI 请切换至 Swarm（集群模式）。"
            )),
            (ExecutionMode::MasterWorker, ExecutorOrigin::RemoteRunner { runner_id }) => {
                Err(format!(
                    "MasterWorker（主从模式）严禁调度远程 Runner `{runner_id}`；请切换至 Swarm（集群模式）。"
                ))
            }
            (ExecutionMode::Swarm, _) => Ok(()),
        }
    }
}

// ============================================================================
// 2. Stagnation-Triggered Zero-Baggage Reviewer
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewerInvocation {
    pub thread_id: String,
    pub reviewer_source: String, // explicit member id or "judge(borrowed)"
    pub no_evidence_streak: u32,
    pub zero_baggage_prompt: String,
    pub injected_hypothesis: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StagnationTracker {
    pub threshold: u32,
    pub streak_by_thread: HashMap<String, u32>,
}

impl Default for StagnationTracker {
    fn default() -> Self {
        Self::new(5)
    }
}

impl StagnationTracker {
    pub fn new(threshold: u32) -> Self {
        Self {
            threshold: threshold.max(1),
            streak_by_thread: HashMap::new(),
        }
    }

    /// Records a step outcome. Returns `true` when `no_evidence_streak >= threshold`.
    pub fn record_step(&mut self, thread_id: &str, produced_new_evidence: bool) -> bool {
        let entry = self
            .streak_by_thread
            .entry(thread_id.to_string())
            .or_insert(0);
        if produced_new_evidence {
            *entry = 0;
            false
        } else {
            *entry += 1;
            *entry >= self.threshold
        }
    }

    pub fn streak(&self, thread_id: &str) -> u32 {
        self.streak_by_thread.get(thread_id).copied().unwrap_or(0)
    }

    pub fn reset(&mut self, thread_id: &str) {
        self.streak_by_thread.insert(thread_id.to_string(), 0);
    }
}

/// Resolves the Reviewer member from the routing group (auto-borrowing `judge` if unset)
/// and synthesizes a zero-baggage prompt (compressed blackboard + failed hypotheses ONLY — zero raw history).
pub struct StallReviewerDispatcher;

impl StallReviewerDispatcher {
    pub fn resolve_reviewer_source(group: Option<&AgentGroupConfig>) -> String {
        if let Some(g) = group {
            if let Some(ref explicit) = g.reviewer_member {
                if !explicit.trim().is_empty() {
                    return explicit.trim().to_string();
                }
            }
            if let Some(m) = g
                .members
                .iter()
                .find(|m| m.role == handler_core::RouteMemberRole::Reviewer)
            {
                return m.id.clone().unwrap_or_else(|| m.model.clone());
            }
        }
        "judge(borrowed)".to_string()
    }

    /// Builds a zero-baggage Reviewer invocation that never inherits raw failed conversation turns.
    pub fn invoke_zero_baggage(
        thread_id: &str,
        group: Option<&AgentGroupConfig>,
        no_evidence_streak: u32,
        blackboard_facts: &[String],
        failed_hypotheses: &[String],
        orthogonal_suggestion: Option<String>,
    ) -> ReviewerInvocation {
        let reviewer_source = Self::resolve_reviewer_source(group);
        let facts_block = if blackboard_facts.is_empty() {
            "- (暂无已验证事实)".to_string()
        } else {
            blackboard_facts
                .iter()
                .take(12)
                .map(|f| format!("- {f}"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let failed_block = if failed_hypotheses.is_empty() {
            "- (无)".to_string()
        } else {
            failed_hypotheses
                .iter()
                .take(12)
                .map(|h| format!("- [已排除] {h}"))
                .collect::<Vec<_>>()
                .join("\n")
        };

        let zero_baggage_prompt = format!(
            "[REVIEWER · ZERO-BAGGAGE MODE]\n\
             主线已连续 {no_evidence_streak} 步无新证据，你未继承任何失败历史对话。\n\
             ## 压缩黑板事实\n{facts_block}\n\n\
             ## 已排除的失败假设（禁止重复）\n{failed_block}\n\n\
             请基于上述事实在 1 轮内提出至少 1 条与历史思路正交的反直觉新攻击假设。"
        );

        let injected_hypothesis = orthogonal_suggestion.unwrap_or_else(|| {
            format!(
                "[REVIEWER][{reviewer_source}] 检测到连续 {no_evidence_streak} 步停滞，建议放弃已排除的 {} 条旧路径，切入正交攻击面（检查非默认 HTTP 方法/隐藏内部接口/认证边界或源码配置泄露）。",
                failed_hypotheses.len()
            )
        });

        ReviewerInvocation {
            thread_id: thread_id.to_string(),
            reviewer_source,
            no_evidence_streak,
            zero_baggage_prompt,
            injected_hypothesis,
            created_at: Utc::now().to_rfc3339(),
        }
    }
}

// ============================================================================
// 3. Single-Turn External CLI Blackboard Relay (`SapperBlackboardRelay`)
// ============================================================================

/// Supports single-turn external CLIs (Codex CLI / Grok) that do not retain multi-turn history
/// by injecting a compact Sapper-v2 blackboard relay summary on every fresh launch.
pub struct SapperBlackboardRelay;

impl SapperBlackboardRelay {
    pub fn is_single_turn_cli(cli_id: &str) -> bool {
        matches!(
            cli_id.trim().to_ascii_lowercase().as_str(),
            "codex" | "codex-cli" | "grok" | "grok-cli"
        )
    }

    pub fn build_relay_prompt(
        cli_id: &str,
        thread_id: &str,
        verified_facts: &[String],
        failed_hypotheses: &[String],
        evidence_paths: &[String],
        next_objective: &str,
    ) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "[SAPPER-V2 BLACKBOARD RELAY · cli={cli_id} · thread={thread_id}]\n"
        ));
        out.push_str("## 已核实事实（接力上下文，勿重复探测）\n");
        if verified_facts.is_empty() {
            out.push_str("- (尚无历史事实)\n");
        } else {
            for fact in verified_facts.iter().take(16) {
                out.push_str(&format!("- {fact}\n"));
            }
        }
        if !failed_hypotheses.is_empty() {
            out.push_str("\n## 已排除失败假设\n");
            for h in failed_hypotheses.iter().take(12) {
                out.push_str(&format!("- {h}\n"));
            }
        }
        if !evidence_paths.is_empty() {
            out.push_str("\n## 已有证据文件\n");
            for p in evidence_paths.iter().take(12) {
                out.push_str(&format!("- `{p}`\n"));
            }
        }
        out.push_str(&format!("\n## 本轮接力目标\n{}\n", next_objective.trim()));
        out
    }
}

// ============================================================================
// 4. Cluster Control Plane: Freeze/Unfreeze, False-Positive Flag Reopen & Cost Budget
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupBudgetLedger {
    pub group_id: String,
    pub limit_usd: f64,
    pub spent_usd: f64,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub frozen_by_budget: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChallengeBlackboardState {
    pub challenge_id: String,
    pub status: String, // "in_progress" | "solved" | "reopened"
    pub verified_facts: Vec<String>,
    pub rejected_flags: Vec<String>,
    pub active_flag: Option<String>,
}

#[derive(Default)]
pub struct ClusterControlPlane {
    frozen_workers: Mutex<HashSet<String>>,
    budgets: Mutex<HashMap<String, GroupBudgetLedger>>,
    challenges: Mutex<HashMap<String, ChallengeBlackboardState>>,
    pty_takeover: Mutex<HashMap<String, bool>>,
}

impl ClusterControlPlane {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn freeze_worker(&self, worker_id: &str) {
        if let Ok(mut g) = self.frozen_workers.lock() {
            g.insert(worker_id.to_string());
        }
    }

    pub fn unfreeze_worker(&self, worker_id: &str) {
        if let Ok(mut g) = self.frozen_workers.lock() {
            g.remove(worker_id);
        }
    }

    pub fn is_worker_frozen(&self, worker_id: &str) -> bool {
        self.frozen_workers
            .lock()
            .ok()
            .map(|g| g.contains(worker_id))
            .unwrap_or(false)
    }

    pub fn set_pty_takeover(&self, session_id: &str, human_owned: bool) {
        if let Ok(mut g) = self.pty_takeover.lock() {
            g.insert(session_id.to_string(), human_owned);
        }
    }

    pub fn is_pty_human_owned(&self, session_id: &str) -> bool {
        self.pty_takeover
            .lock()
            .ok()
            .and_then(|g| g.get(session_id).copied())
            .unwrap_or(false)
    }

    pub fn set_group_budget(&self, group_id: &str, limit_usd: f64) {
        let mut g = self.budgets.lock().unwrap_or_else(|e| e.into_inner());
        let entry = g
            .entry(group_id.to_string())
            .or_insert_with(|| GroupBudgetLedger {
                group_id: group_id.to_string(),
                limit_usd,
                spent_usd: 0.0,
                tokens_in: 0,
                tokens_out: 0,
                frozen_by_budget: false,
            });
        entry.limit_usd = limit_usd.max(0.0);
        entry.frozen_by_budget = entry.limit_usd > 0.0 && entry.spent_usd >= entry.limit_usd;
    }

    /// Records token/cost consumption for a turn. Automatically trips `Freeze` on the group
    /// the instant `spent_usd >= limit_usd` (precision `< 1` turn).
    pub fn record_group_spend(
        &self,
        group_id: &str,
        cost_usd: f64,
        tokens_in: u64,
        tokens_out: u64,
    ) -> GroupBudgetLedger {
        let mut g = self.budgets.lock().unwrap_or_else(|e| e.into_inner());
        let entry = g
            .entry(group_id.to_string())
            .or_insert_with(|| GroupBudgetLedger {
                group_id: group_id.to_string(),
                limit_usd: 0.0,
                spent_usd: 0.0,
                tokens_in: 0,
                tokens_out: 0,
                frozen_by_budget: false,
            });
        entry.spent_usd += cost_usd.max(0.0);
        entry.tokens_in += tokens_in;
        entry.tokens_out += tokens_out;
        if entry.limit_usd > 0.0 && entry.spent_usd >= entry.limit_usd {
            entry.frozen_by_budget = true;
            drop(g);
            self.freeze_worker(group_id);
            return self
                .budget_status(group_id)
                .expect("group budget must exist");
        }
        entry.clone()
    }

    pub fn budget_status(&self, group_id: &str) -> Option<GroupBudgetLedger> {
        self.budgets.lock().ok()?.get(group_id).cloned()
    }

    pub fn upsert_challenge_fact(&self, challenge_id: &str, fact: impl Into<String>) {
        let mut g = self.challenges.lock().unwrap_or_else(|e| e.into_inner());
        let st = g
            .entry(challenge_id.to_string())
            .or_insert_with(|| ChallengeBlackboardState {
                challenge_id: challenge_id.to_string(),
                status: "in_progress".to_string(),
                verified_facts: Vec::new(),
                rejected_flags: Vec::new(),
                active_flag: None,
            });
        st.verified_facts.push(fact.into());
    }

    pub fn mark_challenge_solved(&self, challenge_id: &str, flag: impl Into<String>) {
        let mut g = self.challenges.lock().unwrap_or_else(|e| e.into_inner());
        let st = g
            .entry(challenge_id.to_string())
            .or_insert_with(|| ChallengeBlackboardState {
                challenge_id: challenge_id.to_string(),
                status: "solved".to_string(),
                verified_facts: Vec::new(),
                rejected_flags: Vec::new(),
                active_flag: None,
            });
        st.status = "solved".to_string();
        st.active_flag = Some(flag.into());
    }

    /// Marks a submitted Flag as a false positive, reopens the challenge immediately, and
    /// retains 100% of previously verified blackboard evidence.
    pub fn mark_false_positive_flag(
        &self,
        challenge_id: &str,
        bad_flag: &str,
        reason: &str,
    ) -> ChallengeBlackboardState {
        let mut g = self.challenges.lock().unwrap_or_else(|e| e.into_inner());
        let st = g
            .entry(challenge_id.to_string())
            .or_insert_with(|| ChallengeBlackboardState {
                challenge_id: challenge_id.to_string(),
                status: "reopened".to_string(),
                verified_facts: Vec::new(),
                rejected_flags: Vec::new(),
                active_flag: None,
            });
        st.status = "reopened".to_string();
        if st.active_flag.as_deref() == Some(bad_flag) {
            st.active_flag = None;
        }
        st.rejected_flags
            .push(format!("{} ({})", bad_flag.trim(), reason.trim()));
        st.clone()
    }

    pub fn challenge_state(&self, challenge_id: &str) -> Option<ChallengeBlackboardState> {
        self.challenges.lock().ok()?.get(challenge_id).cloned()
    }
}

// ============================================================================
// 5. Zero-Trust Remote Runner Pool (SSH / WSL / Execd / Docker)
// ============================================================================

/// Maximum lifetime of a single-use runner registration token (15 minutes).
pub const MAX_RUNNER_TOKEN_TTL_SECS: i64 = 15 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteRunnerKind {
    Ssh,
    Wsl,
    Execd,
    Docker,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteRunnerStatus {
    Active,
    Draining,
    Revoked,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunnerRegistrationToken {
    pub token: String,
    pub kind: RemoteRunnerKind,
    pub expected_ca_fingerprint: String,
    pub issued_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub consumed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteRunnerNode {
    pub runner_id: String,
    pub label: String,
    pub kind: RemoteRunnerKind,
    pub endpoint: String,
    pub ca_fingerprint: String,
    pub credential_hash: String,
    pub credential_generation: u32,
    pub status: RemoteRunnerStatus,
    pub registered_at: String,
}

#[derive(Default)]
pub struct ZeroTrustRunnerPool {
    tokens: Mutex<HashMap<String, RunnerRegistrationToken>>,
    runners: Mutex<HashMap<String, RemoteRunnerNode>>,
}

impl ZeroTrustRunnerPool {
    pub fn new() -> Self {
        Self::default()
    }

    /// Issues a single-use registration token capped strictly at `<= 15 minutes` (900s).
    pub fn issue_token(
        &self,
        kind: RemoteRunnerKind,
        expected_ca_fingerprint: impl Into<String>,
        ttl_secs: i64,
    ) -> RunnerRegistrationToken {
        let clamped_ttl = ttl_secs.clamp(1, MAX_RUNNER_TOKEN_TTL_SECS);
        let now = Utc::now();
        let token = format!("hrt_{}", Uuid::new_v4().simple());
        let rec = RunnerRegistrationToken {
            token: token.clone(),
            kind,
            expected_ca_fingerprint: expected_ca_fingerprint.into(),
            issued_at: now,
            expires_at: now + Duration::seconds(clamped_ttl),
            consumed: false,
        };
        let mut g = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
        g.insert(token, rec.clone());
        rec
    }

    /// Registers a runner at `now` (injectable timestamp for deterministic expiry tests).
    pub fn register_at(
        &self,
        token: &str,
        presented_ca_fingerprint: &str,
        endpoint: impl Into<String>,
        label: impl Into<String>,
        now: DateTime<Utc>,
    ) -> Result<(RemoteRunnerNode, String), String> {
        let mut tg = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
        let tok = tg
            .get_mut(token)
            .ok_or_else(|| "registration token not found".to_string())?;
        if tok.consumed {
            return Err("registration token already consumed (single-use)".to_string());
        }
        if now > tok.expires_at {
            return Err("registration token expired (>15m TTL)".to_string());
        }
        if !tok
            .expected_ca_fingerprint
            .eq_ignore_ascii_case(presented_ca_fingerprint.trim())
        {
            return Err("CA fingerprint mismatch".to_string());
        }
        tok.consumed = true;
        let kind = tok.kind;
        let ca_fp = tok.expected_ca_fingerprint.clone();
        drop(tg);

        let raw_cred = format!("hrc_{}", Uuid::new_v4().simple());
        let cred_hash = sha256_hex(raw_cred.as_bytes());
        let runner_id = format!("runner_{}", &Uuid::new_v4().simple().to_string()[..8]);
        let node = RemoteRunnerNode {
            runner_id: runner_id.clone(),
            label: label.into(),
            kind,
            endpoint: endpoint.into(),
            ca_fingerprint: ca_fp,
            credential_hash: cred_hash,
            credential_generation: 1,
            status: RemoteRunnerStatus::Active,
            registered_at: now.to_rfc3339(),
        };
        let mut rg = self.runners.lock().unwrap_or_else(|e| e.into_inner());
        rg.insert(runner_id, node.clone());
        Ok((node, raw_cred))
    }

    pub fn register(
        &self,
        token: &str,
        presented_ca_fingerprint: &str,
        endpoint: impl Into<String>,
        label: impl Into<String>,
    ) -> Result<(RemoteRunnerNode, String), String> {
        self.register_at(token, presented_ca_fingerprint, endpoint, label, Utc::now())
    }

    pub fn can_accept_task(&self, runner_id: &str) -> bool {
        self.runners
            .lock()
            .ok()
            .and_then(|g| g.get(runner_id).map(|n| n.status == RemoteRunnerStatus::Active))
            .unwrap_or(false)
    }

    pub fn verify_credential(&self, runner_id: &str, raw_cred: &str) -> bool {
        let hash = sha256_hex(raw_cred.as_bytes());
        self.runners
            .lock()
            .ok()
            .and_then(|g| {
                g.get(runner_id).map(|n| {
                    n.status != RemoteRunnerStatus::Revoked && n.credential_hash == hash
                })
            })
            .unwrap_or(false)
    }

    pub fn drain(&self, runner_id: &str) -> Result<RemoteRunnerNode, String> {
        let mut g = self.runners.lock().unwrap_or_else(|e| e.into_inner());
        let node = g
            .get_mut(runner_id)
            .ok_or_else(|| format!("runner `{runner_id}` not found"))?;
        if node.status == RemoteRunnerStatus::Revoked {
            return Err("cannot drain a revoked runner".to_string());
        }
        node.status = RemoteRunnerStatus::Draining;
        Ok(node.clone())
    }

    pub fn resume(&self, runner_id: &str) -> Result<RemoteRunnerNode, String> {
        let mut g = self.runners.lock().unwrap_or_else(|e| e.into_inner());
        let node = g
            .get_mut(runner_id)
            .ok_or_else(|| format!("runner `{runner_id}` not found"))?;
        if node.status == RemoteRunnerStatus::Revoked {
            return Err("cannot resume an irreversibly revoked runner".to_string());
        }
        node.status = RemoteRunnerStatus::Active;
        Ok(node.clone())
    }

    pub fn rotate_credentials(&self, runner_id: &str) -> Result<(RemoteRunnerNode, String), String> {
        let mut g = self.runners.lock().unwrap_or_else(|e| e.into_inner());
        let node = g
            .get_mut(runner_id)
            .ok_or_else(|| format!("runner `{runner_id}` not found"))?;
        if node.status == RemoteRunnerStatus::Revoked {
            return Err("cannot rotate credentials for a revoked runner".to_string());
        }
        let new_cred = format!("hrc_{}", Uuid::new_v4().simple());
        node.credential_hash = sha256_hex(new_cred.as_bytes());
        node.credential_generation += 1;
        Ok((node.clone(), new_cred))
    }

    /// Irreversibly revokes a runner and clears its credential hash.
    pub fn revoke(&self, runner_id: &str) -> Result<RemoteRunnerNode, String> {
        let mut g = self.runners.lock().unwrap_or_else(|e| e.into_inner());
        let node = g
            .get_mut(runner_id)
            .ok_or_else(|| format!("runner `{runner_id}` not found"))?;
        node.status = RemoteRunnerStatus::Revoked;
        node.credential_hash.clear();
        Ok(node.clone())
    }

    pub fn list_runners(&self) -> Vec<RemoteRunnerNode> {
        self.runners
            .lock()
            .ok()
            .map(|g| g.values().cloned().collect())
            .unwrap_or_default()
    }
}
