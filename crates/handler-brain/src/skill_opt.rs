use std::collections::HashSet;
use std::fs;
use std::path::Path;

use chrono::Utc;
use handler_core::{ResearchGraph, SkillRegistry, VerdictStatus};
use handler_llm::{estimate_tokens, parse_json_lenient, truncate_to_token_budget, ChatCompletionRequest, ChatMessage, LlmClient, PromptAssembler, PromptRole};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{BrainError, BrainResult};
use crate::store::BrainStore;

pub const SKILL_OPT_MAX_TOKENS: usize = 1_000;
pub const SKILL_OPT_MAX_OPS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PatchOpKind {
    Add,
    Delete,
    Replace,
}

impl PatchOpKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Delete => "delete",
            Self::Replace => "replace",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillPatchOp {
    #[serde(rename = "op")]
    pub kind: PatchOpKind,
    #[serde(default)]
    pub section: String,
    #[serde(default)]
    pub target_text: String,
    #[serde(default)]
    pub new_text: String,
}

impl SkillPatchOp {
    /// Deterministic fingerprint used by `Rejected-Edit Buffer` to prevent repeating rejected edits.
    pub fn fingerprint(&self) -> String {
        let norm_sec = self.section.trim().to_ascii_lowercase();
        let norm_new: String = self
            .new_text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        let norm_tgt: String = self
            .target_text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        let raw = format!("{}|{}|{}|{}", self.kind.as_str(), norm_sec, norm_tgt, norm_new);
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for b in raw.as_bytes() {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        format!("{:016x}", hash)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RejectedEditEntry {
    pub id: String,
    pub skill_name: String,
    pub fingerprint: String,
    pub op_kind: String,
    pub summary: String,
    pub rejection_reason: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillOptProposal {
    pub id: String,
    pub skill_name: String,
    pub skill_md_path: String,
    pub source_run_id: String,
    pub rationale: String,
    pub ops: Vec<SkillPatchOp>,
    pub staged_diff: String,
    pub proposed_markdown: String,
    pub token_estimate: usize,
    pub status: String,
    pub rejection_reason: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Deserialize)]
struct ReflectorLlmPayload {
    rationale: String,
    #[serde(default)]
    ops: Vec<SkillPatchOp>,
}

/// `SkillOpt-Sleep`: Trajectory-driven, token-budgeted (`<= 1,000 Token`), human-gated
/// textual-space optimizer inspired by `microsoft/SkillOpt` (`design_v0_4.md` §7).
pub struct SkillOptEngine;

impl SkillOptEngine {
    /// Generates a staged diff proposal (`status = "staged"`) without modifying disk `SKILL.md`.
    pub fn propose_deterministic(
        brain: &BrainStore,
        skill_name: &str,
        skill_md_path: &Path,
        graph: &ResearchGraph,
    ) -> BrainResult<SkillOptProposal> {
        let original = fs::read_to_string(skill_md_path).map_err(|source| BrainError::Io {
            path: skill_md_path.to_path_buf(),
            source,
        })?;
        let rejected = Self::list_rejected_edits(brain, skill_name)?;
        let rejected_fps: HashSet<String> =
            rejected.iter().map(|r| r.fingerprint.clone()).collect();

        let (rationale, mut candidate_ops) = reflect_trajectory_deterministic(graph, &original);
        candidate_ops.retain(|op| !rejected_fps.contains(&op.fingerprint()));
        candidate_ops.truncate(SKILL_OPT_MAX_OPS);

        if candidate_ops.is_empty() {
            return Err(BrainError::Validation(format!(
                "no new non-rejected optimization patches generated for '{skill_name}'"
            )));
        }

        let proposed_markdown = apply_ops_and_enforce_budget(&original, &candidate_ops);
        let token_estimate = estimate_tokens(&proposed_markdown);
        let staged_diff = render_unified_diff(&original, &proposed_markdown, skill_md_path);
        let now = Utc::now().to_rfc3339();

        let proposal = SkillOptProposal {
            id: format!("opt_{}", Uuid::new_v4().simple()),
            skill_name: skill_name.to_string(),
            skill_md_path: skill_md_path.display().to_string(),
            source_run_id: graph.run.id.clone(),
            rationale,
            ops: candidate_ops,
            staged_diff,
            proposed_markdown,
            token_estimate,
            status: "staged".to_string(),
            rejection_reason: None,
            created_at: now.clone(),
            updated_at: now,
        };
        Self::save_proposal(brain, &proposal)?;
        Ok(proposal)
    }

    /// LLM-assisted reflection using `prompts/skill_opt.md` + `Rejected-Edit Buffer` context,
    /// with automatic deterministic fallback and hard `<= 1,000` token + `1..=3` op enforcement.
    pub async fn propose_with_llm<C: LlmClient>(
        brain: &BrainStore,
        skill_name: &str,
        skill_md_path: &Path,
        graph: &ResearchGraph,
        client: &C,
        prompts_dir: &Path,
    ) -> BrainResult<SkillOptProposal> {
        let original = fs::read_to_string(skill_md_path).map_err(|source| BrainError::Io {
            path: skill_md_path.to_path_buf(),
            source,
        })?;
        let rejected = Self::list_rejected_edits(brain, skill_name)?;
        let rejected_fps: HashSet<String> =
            rejected.iter().map(|r| r.fingerprint.clone()).collect();

        let sys_prompt = PromptAssembler::new(prompts_dir)
            .load_system_prompt(PromptRole::SkillOpt)
            .unwrap_or_else(|_| {
                "Return JSON {rationale, ops} with 1-3 concise add/delete/replace ops keeping SKILL.md <= 1000 tokens.".to_string()
            });
        let user_prompt = format_reflector_input(skill_name, &original, graph, &rejected);

        let req = ChatCompletionRequest {
            model: client.model_name().to_string(),
            messages: vec![
                ChatMessage::system(sys_prompt),
                ChatMessage::user(user_prompt),
            ],
            temperature: Some(0.1),
            max_tokens: Some(1024),
            response_format: None,
        };

        let mut chosen: Option<(String, Vec<SkillPatchOp>)> = None;
        if let Ok(resp) = client.chat(&req).await {
            if let Some(raw) = resp.first_content() {
                if let Ok(parsed) = parse_json_lenient::<ReflectorLlmPayload>(raw) {
                    let mut filtered: Vec<SkillPatchOp> = parsed
                        .ops
                        .into_iter()
                        .filter(|op| !rejected_fps.contains(&op.fingerprint()))
                        .take(SKILL_OPT_MAX_OPS)
                        .collect();
                    if !filtered.is_empty() {
                        filtered.truncate(SKILL_OPT_MAX_OPS);
                        chosen = Some((parsed.rationale, filtered));
                    }
                }
            }
        }

        let (rationale, ops) = match chosen {
            Some(v) => v,
            None => {
                let (r, mut det_ops) = reflect_trajectory_deterministic(graph, &original);
                det_ops.retain(|op| !rejected_fps.contains(&op.fingerprint()));
                det_ops.truncate(SKILL_OPT_MAX_OPS);
                if det_ops.is_empty() {
                    return Err(BrainError::Validation(format!(
                        "no non-rejected SkillOpt patches available for '{skill_name}'"
                    )));
                }
                (r, det_ops)
            }
        };

        let proposed_markdown = apply_ops_and_enforce_budget(&original, &ops);
        let token_estimate = estimate_tokens(&proposed_markdown);
        let staged_diff = render_unified_diff(&original, &proposed_markdown, skill_md_path);
        let now = Utc::now().to_rfc3339();

        let proposal = SkillOptProposal {
            id: format!("opt_{}", Uuid::new_v4().simple()),
            skill_name: skill_name.to_string(),
            skill_md_path: skill_md_path.display().to_string(),
            source_run_id: graph.run.id.clone(),
            rationale,
            ops,
            staged_diff,
            proposed_markdown,
            token_estimate,
            status: "staged".to_string(),
            rejection_reason: None,
            created_at: now.clone(),
            updated_at: now,
        };
        Self::save_proposal(brain, &proposal)?;
        Ok(proposal)
    }

    /// Distills key workflow steps, commands, and verified checkpoints from a conversation/run
    /// (`ResearchGraph`) into a brand-new staged `SKILL.md` proposal under `user_skills_dir/<slug>/SKILL.md`.
    pub fn distill_conversation_to_new_skill(
        brain: &BrainStore,
        raw_skill_name: Option<&str>,
        category: &str,
        user_skills_dir: &Path,
        graph: &ResearchGraph,
        focus_hint: Option<&str>,
    ) -> BrainResult<SkillOptProposal> {
        let base_title = raw_skill_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                let seed = graph
                    .run
                    .title
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(&graph.run.goal);
                let slug: String = seed
                    .to_ascii_lowercase()
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                    .collect();
                let cleaned = slug
                    .split('-')
                    .filter(|p| !p.is_empty())
                    .take(5)
                    .collect::<Vec<_>>()
                    .join("-");
                if cleaned.is_empty() {
                    format!("run-skill-{}", &graph.run.id.chars().take(8).collect::<String>())
                } else {
                    cleaned
                }
            });

        let skill_slug: String = base_title
            .to_ascii_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
            .collect::<String>()
            .trim_matches('-')
            .to_string();
        let skill_slug = if skill_slug.is_empty() {
            format!("distilled-{}", &Uuid::new_v4().simple().to_string()[..6])
        } else {
            skill_slug
        };

        let target_md = user_skills_dir.join(&skill_slug).join("SKILL.md");
        let existing = fs::read_to_string(&target_md).unwrap_or_default();

        // Extract key procedural milestones & verified checkpoints from the conversation graph
        let mut key_steps: Vec<String> = Vec::new();
        let mut verified_notes: Vec<String> = Vec::new();
        let mut observed_tools: Vec<String> = Vec::new();
        let mut seen_steps: HashSet<String> = HashSet::new();

        for node in &graph.nodes {
            let title = node.title.trim();
            let summary = node.summary.trim();
            if !title.is_empty() && seen_steps.insert(title.to_ascii_lowercase()) {
                let bullet = if summary.is_empty() {
                    format!("- **{}**", title)
                } else {
                    let short_sum: String = summary.chars().take(140).collect();
                    format!("- **{}**: {}", title, short_sum)
                };
                if matches!(node.verdict_status, Some(VerdictStatus::Confirmed)) {
                    verified_notes.push(bullet);
                } else if key_steps.len() < 8 {
                    key_steps.push(bullet);
                }
            }
            if let Some(ref tool) = node.capability_id {
                let t = tool.trim();
                if !t.is_empty() && !observed_tools.iter().any(|x| x == t) {
                    observed_tools.push(t.to_string());
                }
            }
        }

        if key_steps.is_empty() {
            key_steps.push(format!(
                "- 明确任务目标与授权范围：{}",
                graph.run.goal.chars().take(120).collect::<String>()
            ));
            key_steps.push("- 按阶段采集结构化输出并保存可复核证据至工作区 `artifacts/`。".to_string());
        }
        if verified_notes.is_empty() {
            verified_notes.push("- 所有结论必须绑定原始输出、请求/响应或确定性差分结果。".to_string());
        }

        let clean_cat = if category.trim().is_empty() {
            "meta-orchestration"
        } else {
            category.trim()
        };
        let hint_line = focus_hint
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|h| format!("\n## 重点约束与经验\n- {}\n", h))
            .unwrap_or_default();
        let tools_line = if observed_tools.is_empty() {
            "标准工作区工具与结构化验证原语".to_string()
        } else {
            observed_tools.join(", ")
        };
        let desc: String = format!(
            "从对话任务 {} 提炼的可复用流程技能：{}",
            graph.run.id.chars().take(12).collect::<String>(),
            graph.run.goal.chars().take(90).collect::<String>()
        )
        .replace('"', "'")
        .replace('\n', " ");

        let raw_md = format!(
            "---\nname: {skill_slug}\ndisplay_name: {base_title}\ncategory: {clean_cat}\ndescription: \"{desc}\"\ntriggers:\n  - {skill_slug}\n  - {clean_cat}\noffline_ready: true\n---\n\n# {base_title}\n\n## 适用场景\n- 适用于与「{goal}」同类的多步骤分析与验证流程。\n- 关键工具与原语：{tools_line}\n\n## 核心执行流程\n{steps}\n{hint_line}\n## 验证与收尾检查\n{verified}\n",
            goal = graph.run.goal.chars().take(120).collect::<String>(),
            steps = key_steps.join("\n"),
            verified = verified_notes.join("\n"),
        );

        let (proposed_markdown, _) = truncate_to_token_budget(&raw_md, SKILL_OPT_MAX_TOKENS);
        let token_estimate = estimate_tokens(&proposed_markdown);
        let staged_diff = render_unified_diff(&existing, &proposed_markdown, &target_md);
        let now = Utc::now().to_rfc3339();
        let ops = vec![SkillPatchOp {
            kind: PatchOpKind::Add,
            section: "SKILL.md".to_string(),
            target_text: String::new(),
            new_text: format!("从对话 {} 提炼新建技能 {}", graph.run.id, skill_slug),
        }];

        let proposal = SkillOptProposal {
            id: format!("opt_{}", Uuid::new_v4().simple()),
            skill_name: skill_slug,
            skill_md_path: target_md.display().to_string(),
            source_run_id: graph.run.id.clone(),
            rationale: format!(
                "从对话「{}」提炼 {} 个关键步骤与 {} 条已验证检查点，生成可复用技能草案",
                graph.run.title.as_deref().unwrap_or(&graph.run.goal),
                key_steps.len(),
                verified_notes.len()
            ),
            ops,
            staged_diff,
            proposed_markdown,
            token_estimate,
            status: "staged".to_string(),
            rejection_reason: None,
            created_at: now.clone(),
            updated_at: now,
        };
        Self::save_proposal(brain, &proposal)?;
        Ok(proposal)
    }

    pub fn list_proposals(
        brain: &BrainStore,
        status: Option<&str>,
        limit: usize,
    ) -> BrainResult<Vec<SkillOptProposal>> {
        let conn = brain.lock_conn();
        let cap = limit.max(1) as i64;
        let mut out = Vec::new();
        if let Some(st) = status.map(str::trim).filter(|s| !s.is_empty() && *s != "all") {
            let mut stmt = conn.prepare(
                "SELECT id, skill_name, skill_md_path, source_run_id, rationale, ops_json,
                        staged_diff, proposed_markdown, token_estimate, status, rejection_reason,
                        created_at, updated_at
                 FROM skill_opt_proposals
                 WHERE status = ?1
                 ORDER BY updated_at DESC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![st, cap], row_to_proposal)?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, skill_name, skill_md_path, source_run_id, rationale, ops_json,
                        staged_diff, proposed_markdown, token_estimate, status, rejection_reason,
                        created_at, updated_at
                 FROM skill_opt_proposals
                 ORDER BY updated_at DESC
                 LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![cap], row_to_proposal)?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    pub fn list_rejected_edits(
        brain: &BrainStore,
        skill_name: &str,
    ) -> BrainResult<Vec<RejectedEditEntry>> {
        let conn = brain.lock_conn();
        let mut stmt = conn.prepare(
            "SELECT id, skill_name, fingerprint, op_kind, summary, rejection_reason, created_at
             FROM rejected_edit_buffer
             WHERE skill_name = ?1
             ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![skill_name], |row| {
            Ok(RejectedEditEntry {
                id: row.get(0)?,
                skill_name: row.get(1)?,
                fingerprint: row.get(2)?,
                op_kind: row.get(3)?,
                summary: row.get(4)?,
                rejection_reason: row.get(5)?,
                created_at: row.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Approves a staged proposal: atomically writes `~/.handler/skills/.../SKILL.md`
    /// (updating symlinked external agents instantaneously) and marks proposal `"approved"`.
    pub fn approve_proposal(brain: &BrainStore, proposal_id: &str) -> BrainResult<SkillOptProposal> {
        let mut proposal = Self::get_proposal(brain, proposal_id)?;
        let target_path = PathBuf::from(&proposal.skill_md_path);
        let parent_dir = target_path
            .parent()
            .ok_or_else(|| BrainError::Validation("invalid skill_md_path".to_string()))?;
        fs::create_dir_all(parent_dir).map_err(|source| BrainError::Io {
            path: parent_dir.to_path_buf(),
            source,
        })?;

        let tmp_path = parent_dir.join(format!(".SKILL.md.tmp.{}", Uuid::new_v4().simple()));
        fs::write(&tmp_path, &proposal.proposed_markdown).map_err(|source| BrainError::Io {
            path: tmp_path.clone(),
            source,
        })?;
        fs::rename(&tmp_path, &target_path).map_err(|source| BrainError::Io {
            path: target_path.clone(),
            source,
        })?;

        // Validate updated SKILL.md parses cleanly
        let _ = SkillRegistry::scan_dirs_merged(std::slice::from_ref(&parent_dir.to_path_buf()))?;

        let now = Utc::now().to_rfc3339();
        {
            let conn = brain.lock_conn();
            conn.execute(
                "UPDATE skill_opt_proposals SET status = 'approved', updated_at = ?2 WHERE id = ?1",
                params![proposal_id, now],
            )?;
        }
        proposal.status = "approved".to_string();
        proposal.updated_at = now;
        Ok(proposal)
    }

    /// Rejects a staged proposal and records its edit fingerprints in `rejected_edit_buffer`.
    pub fn reject_proposal(
        brain: &BrainStore,
        proposal_id: &str,
        reason: &str,
    ) -> BrainResult<SkillOptProposal> {
        let mut proposal = Self::get_proposal(brain, proposal_id)?;
        let clean_reason = if reason.trim().is_empty() {
            "Rejected by operator".to_string()
        } else {
            reason.trim().to_string()
        };
        let now = Utc::now().to_rfc3339();

        {
            let mut conn = brain.lock_conn();
            let tx = conn.transaction()?;
            tx.execute(
                "UPDATE skill_opt_proposals
                 SET status = 'rejected', rejection_reason = ?2, updated_at = ?3
                 WHERE id = ?1",
                params![proposal_id, clean_reason, now],
            )?;
            for op in &proposal.ops {
                let fp = op.fingerprint();
                let summary = if !op.new_text.trim().is_empty() {
                    op.new_text.trim().chars().take(180).collect::<String>()
                } else {
                    op.target_text.trim().chars().take(180).collect::<String>()
                };
                tx.execute(
                    "INSERT INTO rejected_edit_buffer (
                        id, skill_name, fingerprint, op_kind, summary, rejection_reason, created_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT(skill_name, fingerprint) DO UPDATE SET
                        rejection_reason = excluded.rejection_reason,
                        created_at = excluded.created_at",
                    params![
                        format!("rej_{}", Uuid::new_v4().simple()),
                        proposal.skill_name,
                        fp,
                        op.kind.as_str(),
                        summary,
                        clean_reason,
                        now,
                    ],
                )?;
            }
            tx.commit()?;
        }

        proposal.status = "rejected".to_string();
        proposal.rejection_reason = Some(clean_reason);
        proposal.updated_at = now;
        Ok(proposal)
    }

    fn get_proposal(brain: &BrainStore, id: &str) -> BrainResult<SkillOptProposal> {
        let conn = brain.lock_conn();
        let mut stmt = conn.prepare(
            "SELECT id, skill_name, skill_md_path, source_run_id, rationale, ops_json,
                    staged_diff, proposed_markdown, token_estimate, status, rejection_reason,
                    created_at, updated_at
             FROM skill_opt_proposals WHERE id = ?1",
        )?;
        stmt.query_row(params![id], row_to_proposal)
            .optional()?
            .ok_or_else(|| BrainError::NotFound(id.to_string()))
    }

    fn save_proposal(brain: &BrainStore, p: &SkillOptProposal) -> BrainResult<()> {
        let conn = brain.lock_conn();
        let ops_json = serde_json::to_string(&p.ops)?;
        conn.execute(
            "INSERT INTO skill_opt_proposals (
                id, skill_name, skill_md_path, source_run_id, rationale, ops_json,
                staged_diff, proposed_markdown, token_estimate, status, rejection_reason,
                created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                p.id,
                p.skill_name,
                p.skill_md_path,
                p.source_run_id,
                p.rationale,
                ops_json,
                p.staged_diff,
                p.proposed_markdown,
                p.token_estimate as i64,
                p.status,
                p.rejection_reason,
                p.created_at,
                p.updated_at,
            ],
        )?;
        Ok(())
    }
}

use std::path::PathBuf;

fn row_to_proposal(row: &rusqlite::Row<'_>) -> rusqlite::Result<SkillOptProposal> {
    let ops_json: String = row.get(5)?;
    let ops: Vec<SkillPatchOp> = serde_json::from_str(&ops_json).unwrap_or_default();
    Ok(SkillOptProposal {
        id: row.get(0)?,
        skill_name: row.get(1)?,
        skill_md_path: row.get(2)?,
        source_run_id: row.get(3)?,
        rationale: row.get(4)?,
        ops,
        staged_diff: row.get(6)?,
        proposed_markdown: row.get(7)?,
        token_estimate: row.get::<_, i64>(8)?.max(0) as usize,
        status: row.get(9)?,
        rejection_reason: row.get(10)?,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
    })
}

fn reflect_trajectory_deterministic(
    graph: &ResearchGraph,
    original_md: &str,
) -> (String, Vec<SkillPatchOp>) {
    let mut ops = Vec::new();
    let mut rationale_parts = Vec::new();

    if let Some(fail) = graph.nodes.iter().find(|n| {
        n.is_stale
            || matches!(
                n.verdict_status,
                Some(VerdictStatus::Rejected | VerdictStatus::NeedsVerify)
            )
    }) {
        let hint = fail
            .stale_reason
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&fail.summary);
        let bullet = format!("- 避坑校验 [{}]: {}", fail.title, hint.chars().take(120).collect::<String>());
        if !original_md.contains(&bullet) {
            ops.push(SkillPatchOp {
                kind: PatchOpKind::Add,
                section: "## SkillOpt Pitfalls".to_string(),
                target_text: String::new(),
                new_text: bullet,
            });
            rationale_parts.push(format!("从失败/过时节点「{}」提取反事实避坑约束", fail.title));
        }
    }

    if let Some(win) = graph.confirmed_nodes().into_iter().next() {
        let bullet = format!(
            "- 已验证基线 [{}]: {} (conf={:.2})",
            win.title,
            win.summary.chars().take(100).collect::<String>(),
            win.confidence.unwrap_or(0.95)
        );
        if !original_md.contains(&bullet) {
            ops.push(SkillPatchOp {
                kind: PatchOpKind::Add,
                section: "## SkillOpt Verified Pattern".to_string(),
                target_text: String::new(),
                new_text: bullet,
            });
            rationale_parts.push(format!("沉淀 Confirmed 成功路径「{}」", win.title));
        }
    }

    if ops.is_empty() {
        ops.push(SkillPatchOp {
            kind: PatchOpKind::Add,
            section: "## SkillOpt Pitfalls".to_string(),
            target_text: String::new(),
            new_text: format!(
                "- 强制三门控对比（Baseline vs Attack）后再提交裁决（run `{}`）。",
                graph.run.id
            ),
        });
        rationale_parts.push("强化 CyberStrike 三门控与零薛定谔取证纪律".to_string());
    }

    (rationale_parts.join("；"), ops)
}

fn format_reflector_input(
    skill_name: &str,
    original_md: &str,
    graph: &ResearchGraph,
    rejected: &[RejectedEditEntry],
) -> String {
    let rej_text = if rejected.is_empty() {
        "(none)".to_string()
    } else {
        rejected
            .iter()
            .take(10)
            .map(|r| format!("- [{}] {} (驳回原因: {})", r.op_kind, r.summary, r.rejection_reason))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let traj: String = graph
        .nodes
        .iter()
        .take(16)
        .map(|n| {
            format!(
                "- [{} | stale={} | verdict={:?}] {}: {}",
                n.node_type.as_str(),
                n.is_stale,
                n.verdict_status,
                n.title,
                n.summary.chars().take(100).collect::<String>()
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    format!(
        "Skill: {skill_name}\nRun: {} (target={}, goal={})\n\nCurrent SKILL.md:\n{original_md}\n\nTrajectory:\n{traj}\n\nRejected-Edit Buffer (DO NOT repeat these):\n{rej_text}",
        graph.run.id, graph.run.target, graph.run.goal
    )
}

/// Applies up to 3 constrained `add` / `delete` / `replace` ops and guarantees
/// `estimate_tokens(result) <= 1_000` while keeping valid YAML frontmatter intact.
pub fn apply_ops_and_enforce_budget(original: &str, ops: &[SkillPatchOp]) -> String {
    let mut doc = original.replace("\r\n", "\n");
    for op in ops.iter().take(SKILL_OPT_MAX_OPS) {
        match op.kind {
            PatchOpKind::Replace => {
                if !op.target_text.trim().is_empty() && doc.contains(&op.target_text) {
                    doc = doc.replacen(&op.target_text, &op.new_text, 1);
                } else if !op.new_text.trim().is_empty() {
                    append_under_section(&mut doc, &op.section, &op.new_text);
                }
            }
            PatchOpKind::Delete => {
                if !op.target_text.trim().is_empty() {
                    doc = doc.replace(&op.target_text, "");
                }
            }
            PatchOpKind::Add => {
                if !op.new_text.trim().is_empty() {
                    append_under_section(&mut doc, &op.section, &op.new_text);
                }
            }
        }
    }

    if estimate_tokens(&doc) <= SKILL_OPT_MAX_TOKENS {
        return doc;
    }

    // Preserve YAML frontmatter intact while converging body within `<= 1,000` tokens.
    if let Some((frontmatter, body)) = split_frontmatter_raw(&doc) {
        let fm_tokens = estimate_tokens(frontmatter) + 8;
        let body_budget = SKILL_OPT_MAX_TOKENS.saturating_sub(fm_tokens).max(64);
        let (compacted_body, _) = truncate_to_token_budget(body.trim(), body_budget);
        let combined = format!("{frontmatter}\n\n{compacted_body}\n");
        if estimate_tokens(&combined) <= SKILL_OPT_MAX_TOKENS {
            return combined;
        }
    }

    let (capped, _) = truncate_to_token_budget(&doc, SKILL_OPT_MAX_TOKENS);
    capped
}

fn append_under_section(doc: &mut String, section: &str, new_text: &str) {
    let heading = if section.trim().is_empty() {
        "## SkillOpt Refinements"
    } else {
        section.trim()
    };
    if doc.contains(heading) {
        if let Some(pos) = doc.find(heading) {
            let insert_at = pos + heading.len();
            let insertion = format!("\n{}", new_text.trim());
            doc.insert_str(insert_at, &insertion);
            return;
        }
    }
    if !doc.ends_with('\n') {
        doc.push('\n');
    }
    doc.push_str(&format!("\n{heading}\n{}\n", new_text.trim()));
}

fn split_frontmatter_raw(raw: &str) -> Option<(&str, &str)> {
    let after_first = raw.strip_prefix("---\n")?;
    let end_idx = after_first.find("\n---\n")?;
    let fm_end = 4 + end_idx + 4;
    Some((&raw[..fm_end], &raw[fm_end + 1..]))
}

fn render_unified_diff(original: &str, proposed: &str, path: &Path) -> String {
    let orig_lines: Vec<&str> = original.lines().collect();
    let prop_lines: Vec<&str> = proposed.lines().collect();
    let mut out = format!(
        "--- a/{}\n+++ b/{}\n",
        path.display(),
        path.display()
    );
    let max_len = orig_lines.len().max(prop_lines.len());
    for i in 0..max_len {
        match (orig_lines.get(i), prop_lines.get(i)) {
            (Some(a), Some(b)) if a == b => {}
            (Some(a), Some(b)) => {
                out.push_str(&format!("-{a}\n+{b}\n"));
            }
            (Some(a), None) => {
                out.push_str(&format!("-{a}\n"));
            }
            (None, Some(b)) => {
                out.push_str(&format!("+{b}\n"));
            }
            (None, None) => {}
        }
    }
    out
}
