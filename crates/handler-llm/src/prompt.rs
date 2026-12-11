use std::fs;
use std::path::PathBuf;

use handler_core::{GraphNode, LoadedSkill, SkillRegistry};

use crate::error::{LlmError, LlmResult};
use crate::types::{ChatMessage, ContextTier, MicroTask, PlannerMemoryHint};

const TRUNCATION_SUFFIX: &str = "\n...[truncated]";

/// Role-based system prompt files stored under `prompts/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptRole {
    MasterSystem,
    Planner,
    SoloOperator,
    OfflineJev,
    OnlineLlmJudge,
    Distiller,
    SkillOpt,
}

impl PromptRole {
    pub fn filename(&self) -> &'static str {
        match self {
            Self::MasterSystem => "master_system.md",
            Self::Planner => "planner.md",
            Self::SoloOperator => "solo_operator.md",
            Self::OfflineJev => "offline_jev.md",
            Self::OnlineLlmJudge => "online_llm_judge.md",
            Self::Distiller => "distiller.md",
            Self::SkillOpt => "skill_opt.md",
        }
    }

    pub fn uses_master_system(&self) -> bool {
        matches!(
            self,
            Self::Planner | Self::SoloOperator | Self::Distiller | Self::SkillOpt
        )
    }
}

/// Conservative offline token estimator (~4 ASCII chars/token, ~1.5 tokens per CJK/non-ASCII char).
pub fn estimate_tokens(text: &str) -> usize {
    let mut ascii_chars = 0usize;
    let mut non_ascii_chars = 0usize;
    for ch in text.chars() {
        if ch.is_ascii() {
            ascii_chars += 1;
        } else {
            non_ascii_chars += 1;
        }
    }
    ((ascii_chars as f64 / 4.0) + (non_ascii_chars as f64 * 1.5)).ceil() as usize
}

/// Estimates total prompt tokens across chat messages including per-message framing overhead.
pub fn estimate_messages_tokens(messages: &[ChatMessage]) -> usize {
    messages
        .iter()
        .map(|m| estimate_tokens(&m.content) + 4)
        .sum()
}

/// UTF-8 char-boundary-safe truncation enforcing `estimate_tokens(output) <= max_tokens`.
pub fn truncate_to_token_budget(text: &str, max_tokens: usize) -> (String, bool) {
    if estimate_tokens(text) <= max_tokens {
        return (text.to_string(), false);
    }
    if max_tokens == 0 {
        return (String::new(), true);
    }

    let boundaries: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let suffix_tokens = estimate_tokens(TRUNCATION_SUFFIX);

    if max_tokens <= suffix_tokens {
        let mut lo = 0usize;
        let mut hi = boundaries.len();
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let slice = if mid == boundaries.len() {
                text
            } else {
                &text[..boundaries[mid]]
            };
            if estimate_tokens(slice) <= max_tokens {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        let end = if lo == boundaries.len() {
            text.len()
        } else {
            boundaries[lo]
        };
        return (text[..end].to_string(), true);
    }

    let prefix_budget = max_tokens - suffix_tokens;
    let mut lo = 0usize;
    let mut hi = boundaries.len();
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let slice = if mid == boundaries.len() {
            text
        } else {
            &text[..boundaries[mid]]
        };
        if estimate_tokens(slice) <= prefix_budget {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }

    let end = if lo == boundaries.len() {
        text.len()
    } else {
        boundaries[lo]
    };
    let mut out = String::with_capacity(end + TRUNCATION_SUFFIX.len());
    out.push_str(&text[..end]);
    out.push_str(TRUNCATION_SUFFIX);
    (out, true)
}

/// Result of prompt assembly with budget accounting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssembledPrompt {
    pub messages: Vec<ChatMessage>,
    pub tier: ContextTier,
    pub token_budget: usize,
    pub estimated_tokens: usize,
    pub confirmed_facts_included: usize,
    pub confirmed_facts_omitted: usize,
    pub truncated: bool,
}

/// Loads modular prompts and enforces Tier-1/2/3 VRAM context budgets.
#[derive(Debug, Clone)]
pub struct PromptAssembler {
    prompts_dir: PathBuf,
}

impl PromptAssembler {
    pub fn new(prompts_dir: impl Into<PathBuf>) -> Self {
        Self {
            prompts_dir: prompts_dir.into(),
        }
    }

    pub fn prompts_dir(&self) -> &PathBuf {
        &self.prompts_dir
    }

    pub fn load_system_prompt(&self, role: PromptRole) -> LlmResult<String> {
        let path = self.prompts_dir.join(role.filename());
        let raw = fs::read_to_string(&path).map_err(|source| LlmError::Io { path, source })?;
        let role_body = raw.trim();
        if role.uses_master_system() {
            let master_path = self.prompts_dir.join(PromptRole::MasterSystem.filename());
            if let Ok(master_raw) = fs::read_to_string(&master_path) {
                let master_trimmed = master_raw.trim();
                if !master_trimmed.is_empty() {
                    return Ok(format!("{master_trimmed}\n\n---\n\n{role_body}"));
                }
            }
        }
        Ok(role_body.to_string())
    }

    /// Assembles the Planner prompt with strict `Confirmed`-only fact filtering and token budget cap.
    #[allow(clippy::too_many_arguments)]
    pub fn assemble_planner_prompt(
        &self,
        target: &str,
        goal: &str,
        skills: &SkillRegistry,
        offline_only: bool,
        graph_nodes: &[GraphNode],
        tier: ContextTier,
        model_max_ctx: usize,
        reserve_output_tokens: usize,
    ) -> LlmResult<AssembledPrompt> {
        self.assemble_planner_prompt_with_memories(
            target,
            goal,
            skills,
            offline_only,
            graph_nodes,
            &[],
            tier,
            model_max_ctx,
            reserve_output_tokens,
        )
    }

    /// Assembles the Planner prompt with strict `Confirmed`-only facts plus bounded second-brain memories.
    #[allow(clippy::too_many_arguments)]
    pub fn assemble_planner_prompt_with_memories(
        &self,
        target: &str,
        goal: &str,
        skills: &SkillRegistry,
        offline_only: bool,
        graph_nodes: &[GraphNode],
        recalled_memories: &[PlannerMemoryHint],
        tier: ContextTier,
        model_max_ctx: usize,
        reserve_output_tokens: usize,
    ) -> LlmResult<AssembledPrompt> {
        let input_budget = tier.input_budget(model_max_ctx, reserve_output_tokens);
        // Reserve 8 tokens for 2 chat message wrappers (4 tokens each).
        let msg_framing_tokens = 8usize;
        let content_budget = input_budget.saturating_sub(msg_framing_tokens);

        let raw_sys = self.load_system_prompt(PromptRole::Planner)?;
        // Cap system prompt to at most 65% of content_budget when input_budget is tight.
        let sys_max = if estimate_tokens(&raw_sys) + 128 > content_budget {
            content_budget / 2
        } else {
            content_budget
        };
        let (sys_content, sys_truncated) = truncate_to_token_budget(&raw_sys, sys_max);
        let mut truncated = sys_truncated;

        let sys_tokens = estimate_tokens(&sys_content);
        let user_budget = content_budget.saturating_sub(sys_tokens);

        let header = format!(
            "## 目标上下文\n- Target: {target}\n- Goal: {goal}\n- Tier: {} (input_budget={input_budget} tokens)\n",
            tier.as_str()
        );
        let (header_text, header_truncated) = truncate_to_token_budget(&header, user_budget);
        truncated |= header_truncated;

        let mut remaining_user = user_budget.saturating_sub(estimate_tokens(&header_text));

        // Only Confirmed nodes enter the prompt (Zero-Schrodinger isolation).
        let confirmed_nodes: Vec<&GraphNode> =
            graph_nodes.iter().filter(|n| n.is_confirmed()).collect();

        // Reserve up to 40% of remaining budget for L0 skill catalog if skills exist,
        // plus bounded budget for brain recall if present, leaving the rest for confirmed facts.
        let raw_catalog = skills.render_l0_catalog(offline_only);
        let catalog_header = "\n## 可用 Skill L0 目录\n";
        let min_catalog_reserve = remaining_user.min(180);
        let memory_reserve = if recalled_memories.is_empty() {
            0
        } else {
            (remaining_user / 4).min(420)
        };
        let facts_budget = remaining_user.saturating_sub(min_catalog_reserve + memory_reserve);

        let facts_heading = "\n## 已确认事实图谱（仅 Confirmed 节点 L1/L2）\n";
        let mut facts_section = String::from(facts_heading);
        let mut included = 0usize;
        let mut omitted = 0usize;

        if confirmed_nodes.is_empty() {
            let empty_line = "(暂无已确认节点，请从信息收集与假设验证开始)\n";
            if estimate_tokens(&facts_section) + estimate_tokens(empty_line) <= facts_budget {
                facts_section.push_str(empty_line);
            }
        } else {
            for node in &confirmed_nodes {
                let line = format_confirmed_fact_line(node);
                let candidate_tokens = estimate_tokens(&facts_section) + estimate_tokens(&line);
                if candidate_tokens <= facts_budget {
                    facts_section.push_str(&line);
                    included += 1;
                } else {
                    omitted += 1;
                }
            }
            if omitted > 0 {
                truncated = true;
                let note = format!("...({omitted} 个较旧 Confirmed 节点因预算限制已省略)\n");
                if estimate_tokens(&facts_section) + estimate_tokens(&note) <= facts_budget {
                    facts_section.push_str(&note);
                }
            }
        }

        let (facts_text, facts_truncated) = truncate_to_token_budget(&facts_section, facts_budget);
        truncated |= facts_truncated;
        remaining_user = remaining_user.saturating_sub(estimate_tokens(&facts_text));

        let memories_text = if recalled_memories.is_empty() {
            String::new()
        } else {
            let mem_budget = remaining_user.saturating_sub(min_catalog_reserve).max(memory_reserve.min(remaining_user));
            let mut mem_buf = String::from("\n## 第二大脑历史召回经验（Brain FTS5 Recall）\n");
            for hint in recalled_memories {
                let pitfall_note = if hint.pitfalls.is_empty() {
                    "-".to_string()
                } else {
                    hint.pitfalls.join("; ")
                };
                let line = format!(
                    "- [{} | {} | conf={:.2}] 指纹: {} | 触发: {} | Payload模板: {} | 避雷: {}\n",
                    hint.category,
                    hint.title,
                    hint.confidence,
                    hint.target_fingerprint,
                    hint.trigger_condition,
                    hint.payload_template,
                    pitfall_note
                );
                if estimate_tokens(&mem_buf) + estimate_tokens(&line) <= mem_budget {
                    mem_buf.push_str(&line);
                } else {
                    truncated = true;
                    break;
                }
            }
            let (bounded_mem, mem_truncated) = truncate_to_token_budget(&mem_buf, mem_budget);
            truncated |= mem_truncated;
            remaining_user = remaining_user.saturating_sub(estimate_tokens(&bounded_mem));
            bounded_mem
        };

        let full_catalog = format!("{catalog_header}{raw_catalog}");
        let (catalog_text, catalog_truncated) =
            truncate_to_token_budget(&full_catalog, remaining_user);
        truncated |= catalog_truncated;

        let combined_user = format!("{header_text}{facts_text}{memories_text}{catalog_text}");
        let (final_user, final_truncated) = truncate_to_token_budget(&combined_user, user_budget);
        truncated |= final_truncated;

        let messages = vec![
            ChatMessage::system(sys_content),
            ChatMessage::user(final_user),
        ];
        let estimated_tokens = estimate_messages_tokens(&messages);

        Ok(AssembledPrompt {
            messages,
            tier,
            token_budget: input_budget,
            estimated_tokens,
            confirmed_facts_included: included,
            confirmed_facts_omitted: omitted,
            truncated,
        })
    }

    /// Assembles the Solo Operator prompt with on-demand L1 Skills capped by `max_active_skills`.
    #[allow(clippy::too_many_arguments)]
    pub fn assemble_operator_prompt(
        &self,
        task: &MicroTask,
        active_skills: &[LoadedSkill],
        max_active_skills: usize,
        graph_nodes: &[GraphNode],
        tier: ContextTier,
        model_max_ctx: usize,
        reserve_output_tokens: usize,
    ) -> LlmResult<AssembledPrompt> {
        let input_budget = tier.input_budget(model_max_ctx, reserve_output_tokens);
        let content_budget = input_budget.saturating_sub(8);

        let raw_sys = self.load_system_prompt(PromptRole::SoloOperator)?;
        let (sys_content, sys_truncated) = truncate_to_token_budget(&raw_sys, content_budget);
        let mut truncated = sys_truncated;

        let user_budget = content_budget.saturating_sub(estimate_tokens(&sys_content));
        let mut user_buf = format!(
            "## 当前微任务\n- Title: {}\n- Hypothesis: {}\n- ProbeKind: {}\n- CommandOrTool: {}\n- SuccessCriteria: {}\n",
            task.title,
            task.hypothesis,
            task.probe_kind.as_str(),
            task.command_or_tool,
            task.success_criteria,
        );

        let confirmed_nodes: Vec<&GraphNode> =
            graph_nodes.iter().filter(|n| n.is_confirmed()).collect();
        let mut included = 0usize;
        let mut omitted = 0usize;

        user_buf.push_str("\n## 上游已确认事实\n");
        for node in &confirmed_nodes {
            let line = format_confirmed_fact_line(node);
            if estimate_tokens(&user_buf) + estimate_tokens(&line) <= user_budget {
                user_buf.push_str(&line);
                included += 1;
            } else {
                omitted += 1;
                truncated = true;
            }
        }

        if !active_skills.is_empty() && max_active_skills > 0 {
            user_buf.push_str("\n## 已挂载 L1 Skill 武器\n");
            for skill in active_skills.iter().take(max_active_skills) {
                let scripts_list = if skill.entry.scripts.is_empty() {
                    "(none)".to_string()
                } else {
                    skill
                        .entry
                        .scripts
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                user_buf.push_str(&format!(
                    "\n### Skill: {} [scripts: {}]\n{}\n",
                    skill.entry.meta.name, scripts_list, skill.body
                ));
            }
        }

        let (final_user, user_truncated) = truncate_to_token_budget(&user_buf, user_budget);
        truncated |= user_truncated;

        let messages = vec![
            ChatMessage::system(sys_content),
            ChatMessage::user(final_user),
        ];
        let estimated_tokens = estimate_messages_tokens(&messages);

        Ok(AssembledPrompt {
            messages,
            tier,
            token_budget: input_budget,
            estimated_tokens,
            confirmed_facts_included: included,
            confirmed_facts_omitted: omitted,
            truncated,
        })
    }
}

fn format_confirmed_fact_line(node: &GraphNode) -> String {
    let ev = node
        .evidence_path
        .as_deref()
        .map(|p| format!(" | evidence: {p}"))
        .unwrap_or_default();
    format!(
        "- [{} | L1: {}] L2: {}{}\n",
        node.node_type.as_str(),
        node.title,
        node.summary,
        ev
    )
}
