use std::collections::{BTreeMap, BTreeSet};

use chrono::Utc;
use handler_core::{ProjectMode, VulnSeverity};
use handler_store::{EvolutionTelemetryRecord, GraphStore};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::BrainResult;
use crate::shared_memory::{
    MemoryKind, MemoryScope, MemoryVerdict, SharedMemoryEngine, SharedMemoryWriteRequest,
};

/// Input signals for deterministic Titans/MIRAS Surprise Score computation (`S in [0, 1]`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SurpriseInput {
    pub jev_confirmed: bool,
    pub bypass_after_block: bool,
    /// Normalized BM25/FTS5 similarity against existing KB entries (`[0.0, 1.0]`).
    pub kb_max_similarity: f64,
    pub severity: Option<VulnSeverity>,
    /// Marks expensive failure / WAF trap trajectories eligible for negative project lessons.
    pub is_high_cost_failure: bool,
}

/// Gate decision produced by `compute_surprise_score`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurpriseDecision {
    /// `S >= 0.60`, `jev_confirmed == true`, `kb_max_similarity < 0.85`: stage global KB proposal.
    GlobalKbEvolution,
    /// `0.30 <= S < 0.60` or high-cost failure lesson: write to project episodic memory (`lesson_learned`).
    ProjectEpisodicMemory,
    /// `kb_max_similarity >= 0.85`: increment existing KB entry hit count, skip creating duplicate doc.
    DuplicateKbHit,
    /// `S < 0.30`: retain only in raw `runs/` logs.
    LogOnly,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SurpriseEvaluation {
    pub score: f64,
    pub novelty: f64,
    pub decision: SurpriseDecision,
}

/// Deterministic zero-LLM Surprise Score (`design-v0-6-7.md` §5.3.2 Stage 1):
/// `S = clamp(0.35 * I_jev + 0.25 * I_bypass + 0.25 * (1 - sim_max) + 0.15 * W_sev, 0, 1)`.
pub fn compute_surprise_score(input: &SurpriseInput) -> SurpriseEvaluation {
    let sim = input.kb_max_similarity.clamp(0.0, 1.0);
    let novelty = (1.0 - sim).clamp(0.0, 1.0);
    let i_jev = if input.jev_confirmed { 1.0 } else { 0.0 };
    let i_bypass = if input.bypass_after_block { 1.0 } else { 0.0 };
    let w_sev = input
        .severity
        .map(|s| s.surprise_weight())
        .unwrap_or(0.0);

    let score = (0.35 * i_jev + 0.25 * i_bypass + 0.25 * novelty + 0.15 * w_sev).clamp(0.0, 1.0);

    // Hard gate 1: Unverified `Raw` findings NEVER enter GlobalKbEvolution.
    if !input.jev_confirmed {
        let decision = if input.is_high_cost_failure || score >= 0.30 {
            SurpriseDecision::ProjectEpisodicMemory
        } else {
            SurpriseDecision::LogOnly
        };
        return SurpriseEvaluation {
            score,
            novelty,
            decision,
        };
    }

    // Hard gate 2: High similarity to existing KB document (>= 0.85) skips duplicate creation.
    if sim >= 0.85 {
        return SurpriseEvaluation {
            score,
            novelty,
            decision: SurpriseDecision::DuplicateKbHit,
        };
    }

    let decision = if score >= 0.60 {
        SurpriseDecision::GlobalKbEvolution
    } else if score >= 0.30 {
        SurpriseDecision::ProjectEpisodicMemory
    } else {
        SurpriseDecision::LogOnly
    };

    SurpriseEvaluation {
        score,
        novelty,
        decision,
    }
}

/// Single step in an agent's execution trajectory used by ReasoningBank dual-track distillation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrajectoryEvent {
    pub endpoint: String,
    pub method: String,
    pub payload: String,
    pub status_code: Option<u16>,
    pub response_snippet: String,
    pub waf_blocked: bool,
    pub jev_confirmed: bool,
    pub severity: Option<VulnSeverity>,
    pub tech_stack: Vec<String>,
    pub evidence_sha256: Option<String>,
}

/// Distilled positive exploitation/bypass strategy.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PositivePattern {
    pub title: String,
    pub endpoint: String,
    pub tech_stack: Vec<String>,
    pub precondition: String,
    pub bypass_principle: String,
    pub effective_payload: String,
    pub verification_rule: String,
    pub severity: Option<VulnSeverity>,
    pub bypass_after_block: bool,
    pub evidence_sha256: Option<String>,
}

/// Distilled negative / WAF / false-positive avoidance pattern (ReasoningBank failure learning).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NegativeAntiPattern {
    pub title: String,
    pub endpoint: String,
    pub waf_or_risk_signature: String,
    pub false_positive_pattern: String,
    pub failed_payloads: Vec<String>,
    pub avoidance_strategy: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DualTrackDistillation {
    pub surprise: SurpriseEvaluation,
    pub positive_patterns: Vec<PositivePattern>,
    pub negative_patterns: Vec<NegativeAntiPattern>,
}

/// ReasoningBank dual-track experience distiller (both positive successes and negative WAF/failure traps).
pub struct DualTrackDistiller;

impl DualTrackDistiller {
    /// Deterministically distills positive exploitation chains (including WAF bypass-after-block
    /// breakthroughs) and negative anti-patterns from a run's execution trajectory.
    pub fn distill(
        events: &[TrajectoryEvent],
        kb_max_similarity: f64,
    ) -> DualTrackDistillation {
        let mut blocked_endpoints: BTreeMap<String, Vec<&TrajectoryEvent>> = BTreeMap::new();
        for ev in events {
            if is_waf_or_block(ev) {
                blocked_endpoints
                    .entry(ev.endpoint.clone())
                    .or_default()
                    .push(ev);
            }
        }

        let mut positive_patterns = Vec::new();
        let mut negative_patterns = Vec::new();
        let mut any_jev_confirmed = false;
        let mut any_bypass_after_block = false;
        let mut max_severity: Option<VulnSeverity> = None;

        for ev in events {
            if ev.jev_confirmed {
                any_jev_confirmed = true;
                if let Some(sev) = ev.severity {
                    let replace = max_severity
                        .map(|cur| sev.surprise_weight() > cur.surprise_weight())
                        .unwrap_or(true);
                    if replace {
                        max_severity = Some(sev);
                    }
                }
                let had_block = blocked_endpoints.contains_key(&ev.endpoint);
                if had_block {
                    any_bypass_after_block = true;
                }
                let bypass_principle = if had_block {
                    "同一端点先触发 WAF/风控拦截（403/429），随后通过变体编码或结构绕过实现 JEV 确认"
                        .to_string()
                } else {
                    "经 JEV 确定性验证器确认的有效利用路径".to_string()
                };
                positive_patterns.push(PositivePattern {
                    title: format!("{} {} 利用模式", ev.method.to_ascii_uppercase(), ev.endpoint),
                    endpoint: ev.endpoint.clone(),
                    tech_stack: ev.tech_stack.clone(),
                    precondition: if ev.tech_stack.is_empty() {
                        "目标接口可达且参数未充分校验".to_string()
                    } else {
                        format!("目标组件指纹命中: {}", ev.tech_stack.join(", "))
                    },
                    bypass_principle,
                    effective_payload: ev.payload.clone(),
                    verification_rule: format!(
                        "HTTP {} + 响应特征命中 (SHA-256: {})",
                        ev.status_code.unwrap_or(200),
                        ev.evidence_sha256.as_deref().unwrap_or("unhashed")
                    ),
                    severity: ev.severity,
                    bypass_after_block: had_block,
                    evidence_sha256: ev.evidence_sha256.clone(),
                });
            }
        }

        for (ep, blocked_list) in &blocked_endpoints {
            let mut failed_payloads = Vec::new();
            let mut sigs = BTreeSet::new();
            for b in blocked_list {
                if !b.payload.trim().is_empty() {
                    failed_payloads.push(b.payload.clone());
                }
                if let Some(code) = b.status_code {
                    sigs.insert(format!("HTTP {code}"));
                }
                let snippet: String = b.response_snippet.chars().take(80).collect();
                if !snippet.trim().is_empty() {
                    sigs.insert(snippet.trim().to_string());
                }
            }
            let was_bypassed = positive_patterns.iter().any(|p| p.endpoint == *ep);
            negative_patterns.push(NegativeAntiPattern {
                title: format!("{} 拦截与误报避坑", ep),
                endpoint: ep.clone(),
                waf_or_risk_signature: sigs.into_iter().collect::<Vec<_>>().join(" | "),
                false_positive_pattern: "直接高频重试原始载荷易触发 WAF 封禁或返回通用 403/429 拦截页"
                    .to_string(),
                failed_payloads,
                avoidance_strategy: if was_bypassed {
                    "避开已拦截原始特征，直接采用经验证的变体载荷并降低探测速率".to_string()
                } else {
                    "该路径存在强 WAF/风控拦截，后续降低并发或改换参数/内容类型（JSON/Multipart/Chunked）测试"
                        .to_string()
                },
            });
        }

        let surprise = compute_surprise_score(&SurpriseInput {
            jev_confirmed: any_jev_confirmed,
            bypass_after_block: any_bypass_after_block,
            kb_max_similarity,
            severity: max_severity,
            is_high_cost_failure: !negative_patterns.is_empty(),
        });

        DualTrackDistillation {
            surprise,
            positive_patterns,
            negative_patterns,
        }
    }

    /// Persists distilled dual-track lessons into project episodic memory (`lesson_learned`).
    pub fn persist_lessons_to_memory(
        memory: &SharedMemoryEngine,
        project_id: &str,
        run_id: &str,
        distilled: &DualTrackDistillation,
    ) -> BrainResult<usize> {
        let mut written = 0usize;
        if distilled.positive_patterns.is_empty() && distilled.negative_patterns.is_empty() {
            return Ok(0);
        }
        let mut body = format!(
            "**Why:** 对话 `{run_id}` 经过 ReasoningBank 正反双轨蒸馏（Surprise={:.2}）。\n\n\
             **How to apply:** 后续攻击同技术栈或同端点前优先参考正向突破手法并避开已知 WAF 拦截陷阱。\n\n",
            distilled.surprise.score
        );
        if !distilled.positive_patterns.is_empty() {
            body.push_str("## 正向利用模式 (Positive Patterns)\n");
            for p in &distilled.positive_patterns {
                body.push_str(&format!(
                    "- **{}** (`{}`): {} | 有效载荷: `{}` | 判据: {}\n",
                    p.title, p.endpoint, p.bypass_principle, p.effective_payload, p.verification_rule
                ));
            }
            body.push('\n');
        }
        if !distilled.negative_patterns.is_empty() {
            body.push_str("## 负向避坑模式 (Negative / Anti-Patterns)\n");
            for n in &distilled.negative_patterns {
                body.push_str(&format!(
                    "- **{}**: 拦截特征 `{}` | 规避策略: {}\n",
                    n.title, n.waf_or_risk_signature, n.avoidance_strategy
                ));
            }
        }

        let slug = format!("lesson-{}-{}", sanitize_slug(project_id), sanitize_slug(run_id));
        memory.write(SharedMemoryWriteRequest {
            slug: Some(slug),
            scope: MemoryScope::Project,
            project_id: Some(project_id.to_string()),
            agent_id: Some("main".to_string()),
            kind: MemoryKind::LessonLearned,
            title: format!("攻防教训蒸馏 ({run_id})"),
            body,
            tags: vec!["lesson_learned".to_string(), "reasoning_bank".to_string()],
            verdict: Some(MemoryVerdict::Confirmed),
            evidence_path: None,
            pinned: false,
            human_confirmed: true,
            strict_gate: false,
        })?;
        written += 1;
        Ok(written)
    }
}

fn is_waf_or_block(ev: &TrajectoryEvent) -> bool {
    if ev.waf_blocked {
        return true;
    }
    if matches!(ev.status_code, Some(403) | Some(429) | Some(406) | Some(451)) {
        return true;
    }
    let lower = ev.response_snippet.to_ascii_lowercase();
    lower.contains("waf")
        || lower.contains("access denied")
        || lower.contains("cloudflare")
        || lower.contains("blocked")
        || lower.contains("拦截")
}

fn sanitize_slug(raw: &str) -> String {
    let s: String = raw
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let trimmed = s.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "run".to_string()
    } else {
        trimmed.chars().take(32).collect()
    }
}

/// Per-run telemetry emitted at run completion for decoupled `skillopt` optimization.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunTelemetryInput {
    pub project_id: Option<String>,
    pub run_id: String,
    pub project_mode: ProjectMode,
    pub active_skills: Vec<String>,
    pub kb_hit_count: i64,
    pub jev_confirmed_count: i64,
    pub jev_rejected_count: i64,
    pub waf_block_count: i64,
    pub bypass_after_block_count: i64,
    pub token_usage: i64,
    pub elapsed_ms: i64,
}

/// Aggregated skill telemetry ready for `SkillOptEngine` consumption.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SkillOptTelemetrySummary {
    pub skill_slug: String,
    pub run_count: usize,
    pub jev_confirmed_total: i64,
    pub jev_rejected_total: i64,
    pub waf_block_total: i64,
    pub bypass_success_total: i64,
    pub kb_hit_total: i64,
    pub avg_token_usage: i64,
}

/// Records `RunTelemetryInput` into `evolution_telemetry` for `skillopt` consumption.
pub fn record_run_telemetry(
    store: &GraphStore,
    input: &RunTelemetryInput,
) -> BrainResult<EvolutionTelemetryRecord> {
    let rec = EvolutionTelemetryRecord {
        id: format!("tel_{}", &Uuid::new_v4().simple().to_string()[..12]),
        project_id: input.project_id.clone(),
        run_id: input.run_id.clone(),
        project_mode: input.project_mode.as_str().to_string(),
        active_skills_json: serde_json::to_string(&input.active_skills)
            .unwrap_or_else(|_| "[]".to_string()),
        kb_hit_count: input.kb_hit_count,
        jev_confirmed_count: input.jev_confirmed_count,
        jev_rejected_count: input.jev_rejected_count,
        waf_block_count: input.waf_block_count,
        bypass_after_block_count: input.bypass_after_block_count,
        token_usage: input.token_usage,
        elapsed_ms: input.elapsed_ms,
        created_at: Utc::now().to_rfc3339(),
    };
    store.insert_evolution_telemetry(&rec)?;
    Ok(rec)
}

/// Aggregates `evolution_telemetry` rows by skill slug for `skillopt` prompt/trigger tuning.
pub fn summarize_telemetry_for_skillopt(
    store: &GraphStore,
    limit: usize,
) -> BrainResult<Vec<SkillOptTelemetrySummary>> {
    let rows = store.list_evolution_telemetry(limit)?;
    let mut map: BTreeMap<String, (SkillOptTelemetrySummary, i64)> = BTreeMap::new();
    for r in rows {
        let skills: Vec<String> =
            serde_json::from_str(&r.active_skills_json).unwrap_or_default();
        for slug in skills {
            let entry = map.entry(slug.clone()).or_insert_with(|| {
                (
                    SkillOptTelemetrySummary {
                        skill_slug: slug,
                        ..Default::default()
                    },
                    0,
                )
            });
            entry.0.run_count += 1;
            entry.0.jev_confirmed_total += r.jev_confirmed_count;
            entry.0.jev_rejected_total += r.jev_rejected_count;
            entry.0.waf_block_total += r.waf_block_count;
            entry.0.bypass_success_total += r.bypass_after_block_count;
            entry.0.kb_hit_total += r.kb_hit_count;
            entry.1 += r.token_usage;
        }
    }
    let mut out = Vec::new();
    for (_, (mut s, total_tokens)) in map {
        if s.run_count > 0 {
            s.avg_token_usage = total_tokens / (s.run_count as i64);
        }
        out.push(s);
    }
    Ok(out)
}
