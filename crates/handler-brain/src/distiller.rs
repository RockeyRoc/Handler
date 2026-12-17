use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use chrono::Utc;
use handler_core::{
    EdgeRelation, GraphEdge, GraphNode, NodeType, ResearchGraph, VerdictStatus,
};
use handler_llm::{
    parse_json_lenient, ChatCompletionRequest, LlmClient, MicroTask, PromptAssembler, PromptRole,
};
use handler_store::GraphStore;
use regex::Regex;
use serde::Deserialize;
use uuid::Uuid;

use crate::error::BrainResult;
use crate::model::{ConfirmedCausalChain, DistillSummary, ExperienceCard};
use crate::store::{tokenize_search_query, BrainStore};

fn private_ip_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\b(?:10\.\d{1,3}\.\d{1,3}\.\d{1,3}|192\.168\.\d{1,3}\.\d{1,3}|172\.(?:1[6-9]|2\d|3[01])\.\d{1,3}\.\d{1,3})\b").unwrap()
    })
}

fn url_port_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"https?://[^/\s:]+(?::\d+)?").unwrap())
}

#[derive(Debug, Deserialize)]
struct DistilledLlmPayload {
    title: String,
    #[serde(default = "default_category")]
    category: String,
    target_fingerprint: String,
    trigger_condition: String,
    payload_template: String,
    #[serde(default)]
    pitfalls: Vec<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    severity: Option<String>,
}

fn default_category() -> String {
    "general".to_string()
}

/// Extracts all `Confirmed` causal chains backed by an on-disk/non-empty `evidence_path`.
/// Returns `(chains, skipped_without_evidence)`.
pub fn extract_confirmed_chains(graph: &ResearchGraph) -> (Vec<ConfirmedCausalChain>, usize) {
    let mut node_map: HashMap<&str, &GraphNode> = HashMap::with_capacity(graph.nodes.len());
    for node in &graph.nodes {
        node_map.insert(node.id.as_str(), node);
    }

    let mut incoming: HashMap<&str, Vec<&str>> = HashMap::new();
    for edge in &graph.edges {
        incoming
            .entry(edge.to_node.as_str())
            .or_default()
            .push(edge.from_node.as_str());
    }

    let pitfall_nodes: Vec<GraphNode> = graph
        .nodes
        .iter()
        .filter(|n| {
            matches!(
                n.verdict_status,
                Some(VerdictStatus::Rejected | VerdictStatus::NeedsVerify)
            )
        })
        .cloned()
        .collect();

    let mut chains = Vec::new();
    let mut skipped_without_evidence = 0usize;

    for confirmed in graph.confirmed_nodes() {
        let ev_path = confirmed
            .evidence_path
            .as_deref()
            .map(str::trim)
            .unwrap_or("");
        if ev_path.is_empty() {
            skipped_without_evidence += 1;
            continue;
        }

        // BFS backwards up to 8 hops to collect upstream Evidence -> Action -> MicroTask -> Hypothesis.
        let mut queue = vec![confirmed.id.as_str()];
        let mut visited: HashSet<&str> = HashSet::new();
        visited.insert(confirmed.id.as_str());

        let mut evidence_node: Option<GraphNode> = None;
        let mut action_node: Option<GraphNode> = None;
        let mut micro_task_node: Option<GraphNode> = None;
        let mut hypothesis_node: Option<GraphNode> = None;

        while let Some(curr) = queue.pop() {
            if let Some(parents) = incoming.get(curr) {
                for &parent_id in parents {
                    if !visited.insert(parent_id) {
                        continue;
                    }
                    if let Some(&parent) = node_map.get(parent_id) {
                        match parent.node_type {
                            NodeType::Evidence if evidence_node.is_none() => {
                                evidence_node = Some(parent.clone());
                            }
                            NodeType::Action if action_node.is_none() => {
                                action_node = Some(parent.clone());
                            }
                            NodeType::MicroTask if micro_task_node.is_none() => {
                                micro_task_node = Some(parent.clone());
                            }
                            NodeType::Hypothesis if hypothesis_node.is_none() => {
                                hypothesis_node = Some(parent.clone());
                            }
                            _ => {}
                        }
                        if visited.len() < 32 {
                            queue.push(parent_id);
                        }
                    }
                }
            }
        }

        let evidence_excerpt = read_evidence_excerpt(ev_path, 2048).unwrap_or_else(|| {
            evidence_node
                .as_ref()
                .map(|n| n.summary.clone())
                .unwrap_or_else(|| confirmed.summary.clone())
        });

        chains.push(ConfirmedCausalChain {
            run_id: graph.run.id.clone(),
            target: graph.run.target.clone(),
            goal: graph.run.goal.clone(),
            verdict_node: confirmed.clone(),
            evidence_node,
            action_node,
            micro_task_node,
            hypothesis_node,
            evidence_excerpt,
            pitfall_nodes: pitfall_nodes.clone(),
        });
    }

    (chains, skipped_without_evidence)
}

/// Post-mortem distiller turning `Confirmed` causal chains into searchable `brain.db` cards
/// and optionally writing `NodeType::Lesson` nodes back into the workspace graph.
pub struct PostMortemDistiller;

impl PostMortemDistiller {
    /// Deterministically distills every valid `Confirmed` chain in `graph` into `brain` (no LLM required).
    pub fn distill_graph_deterministic(
        brain: &BrainStore,
        graph: &ResearchGraph,
        workspace_label: &str,
    ) -> BrainResult<DistillSummary> {
        let (chains, skipped_without_evidence) = extract_confirmed_chains(graph);
        let mut cards_distilled = Vec::with_capacity(chains.len());

        for chain in &chains {
            let candidate = build_deterministic_card(chain, workspace_label);
            let stored = brain.upsert_card(&candidate)?;
            cards_distilled.push(stored);
        }

        Ok(DistillSummary {
            run_id: graph.run.id.clone(),
            confirmed_chains_found: chains.len(),
            cards_distilled,
            skipped_without_evidence,
            used_llm: false,
            lesson_node_ids: Vec::new(),
        })
    }

    /// Uses `prompts/distiller.md` + `LlmClient` to enrich each `Confirmed` chain, automatically falling back
    /// to deterministic extraction on any LLM or JSON parse failure.
    pub async fn distill_graph_with_llm<C: LlmClient>(
        brain: &BrainStore,
        graph: &ResearchGraph,
        workspace_label: &str,
        client: &C,
        prompts_dir: &Path,
    ) -> BrainResult<DistillSummary> {
        let (chains, skipped_without_evidence) = extract_confirmed_chains(graph);
        if chains.is_empty() {
            return Ok(DistillSummary {
                run_id: graph.run.id.clone(),
                confirmed_chains_found: 0,
                cards_distilled: Vec::new(),
                skipped_without_evidence,
                used_llm: false,
                lesson_node_ids: Vec::new(),
            });
        }

        let sys_prompt = PromptAssembler::new(prompts_dir)
            .load_system_prompt(PromptRole::Distiller)
            .unwrap_or_else(|_| {
                "Distill Confirmed security findings into JSON with fields: title, category, target_fingerprint, trigger_condition, payload_template, pitfalls, tags, severity.".to_string()
            });

        let mut cards_distilled = Vec::with_capacity(chains.len());
        let mut used_llm_any = false;

        for chain in &chains {
            let mut card = build_deterministic_card(chain, workspace_label);
            let user_msg = format_chain_for_distiller(chain);
            let req = ChatCompletionRequest {
                model: client.model_name().to_string(),
                messages: vec![
                    handler_llm::ChatMessage::system(sys_prompt.clone()),
                    handler_llm::ChatMessage::user(user_msg),
                ],
                temperature: Some(0.1),
                max_tokens: Some((client.max_output_tokens() as u32).min(4096)),
                response_format: None,
            };

            if let Ok(resp) = client.chat(&req).await {
                if let Some(raw) = resp.first_content() {
                    if let Ok(parsed) = parse_json_lenient::<DistilledLlmPayload>(raw) {
                        used_llm_any = true;
                        if !parsed.title.trim().is_empty() {
                            card.title = crate::shared_memory::generate_human_readable_memory_title(
                                &chain.target,
                                parsed.title.trim(),
                                Some(parsed.title.trim()),
                            );
                        }
                        if !parsed.category.trim().is_empty() {
                            card.category = parsed.category.trim().to_lowercase();
                        }
                        if !parsed.target_fingerprint.trim().is_empty() {
                            card.target_fingerprint =
                                sanitize_fingerprint(&parsed.target_fingerprint);
                        }
                        if !parsed.trigger_condition.trim().is_empty() {
                            card.trigger_condition = parsed.trigger_condition.trim().to_string();
                        }
                        if !parsed.payload_template.trim().is_empty() {
                            card.payload_template = parsed.payload_template.trim().to_string();
                        }
                        if !parsed.pitfalls.is_empty() {
                            card.pitfalls = parsed.pitfalls;
                        }
                        if !parsed.tags.is_empty() {
                            card.tags = normalize_tags(parsed.tags);
                        }
                        if parsed.severity.is_some() {
                            card.severity = parsed.severity;
                        }
                    } else {
                        tracing::warn!(
                            node_id = %chain.verdict_node.id,
                            "distiller LLM output failed JSON parse; keeping deterministic card"
                        );
                    }
                }
            } else {
                tracing::warn!(
                    node_id = %chain.verdict_node.id,
                    "distiller LLM call failed; keeping deterministic card"
                );
            }

            let stored = brain.upsert_card(&card)?;
            cards_distilled.push(stored);
        }

        Ok(DistillSummary {
            run_id: graph.run.id.clone(),
            confirmed_chains_found: chains.len(),
            cards_distilled,
            skipped_without_evidence,
            used_llm: used_llm_any,
            lesson_node_ids: Vec::new(),
        })
    }

    /// Writes `NodeType::Lesson` nodes into the workspace `GraphStore` linked from each distilled verdict node.
    pub fn record_lesson_nodes(
        store: &GraphStore,
        run_id: &str,
        cards: &[ExperienceCard],
    ) -> BrainResult<Vec<String>> {
        let mut created_ids = Vec::with_capacity(cards.len());
        let existing_nodes = store.list_nodes(run_id)?;

        for card in cards {
            let expected_meta = format!("\"brain_card_id\":\"{}\"", card.id);
            if let Some(existing) = existing_nodes.iter().find(|n| {
                n.node_type == NodeType::Lesson
                    && n.metadata_json
                        .as_deref()
                        .is_some_and(|m| m.contains(&expected_meta))
            }) {
                created_ids.push(existing.id.clone());
                continue;
            }

            let meta_json = serde_json::json!({
                "brain_card_id": card.id,
                "category": card.category,
                "target_fingerprint": card.target_fingerprint,
                "exported_skill_name": card.exported_skill_name,
            })
            .to_string();

            let lesson = GraphNode::new(
                run_id,
                NodeType::Lesson,
                format!("Lesson: {}", card.title),
                format!(
                    "[{}] 指纹={} | Payload={} | tags={}",
                    card.category,
                    card.target_fingerprint,
                    truncate_inline(&card.payload_template, 120),
                    card.tags.join(", ")
                ),
            )
            .with_evidence_path(&card.evidence_path)
            .with_metadata_json(meta_json);

            store.insert_node(&lesson)?;
            if existing_nodes.iter().any(|n| n.id == card.source_node_id) {
                store.insert_edge(&GraphEdge::new(
                    run_id,
                    &card.source_node_id,
                    &lesson.id,
                    EdgeRelation::Derives,
                ))?;
            }
            created_ids.push(lesson.id);
        }

        Ok(created_ids)
    }
}

fn build_deterministic_card(chain: &ConfirmedCausalChain, workspace_label: &str) -> ExperienceCard {
    let parsed_task: Option<MicroTask> = chain
        .micro_task_node
        .as_ref()
        .and_then(|n| n.metadata_json.as_deref())
        .and_then(|raw| serde_json::from_str::<MicroTask>(raw).ok());

    let raw_title = parsed_task
        .as_ref()
        .map(|t| t.title.clone())
        .unwrap_or_else(|| {
            chain
                .verdict_node
                .title
                .trim_start_matches("Verdict (confirmed):")
                .trim_start_matches("Verdict:")
                .trim()
                .to_string()
        });
    let title = crate::shared_memory::generate_human_readable_memory_title(
        &chain.target,
        &chain.goal,
        if raw_title.is_empty() {
            Some(&chain.verdict_node.title)
        } else {
            Some(&raw_title)
        },
    );

    let trigger_condition = parsed_task
        .as_ref()
        .map(|t| format!("{} | 判据: {}", t.hypothesis, t.success_criteria))
        .or_else(|| {
            chain
                .hypothesis_node
                .as_ref()
                .map(|h| h.summary.clone())
        })
        .unwrap_or_else(|| chain.goal.clone());

    let payload_template = parsed_task
        .as_ref()
        .map(|t| generalize_payload(&t.command_or_tool))
        .or_else(|| {
            chain
                .action_node
                .as_ref()
                .map(|a| generalize_payload(&a.summary))
        })
        .unwrap_or_else(|| truncate_inline(&chain.evidence_excerpt, 240));

    let combined_text = format!(
        "{title} {} {} {} {}",
        chain.target, chain.goal, trigger_condition, payload_template
    );
    let category = parsed_task
        .as_ref()
        .and_then(|t| t.skill_name.as_deref())
        .map(infer_category_from_text)
        .filter(|c| *c != "general")
        .unwrap_or_else(|| infer_category_from_text(&combined_text))
        .to_string();

    let target_fingerprint = sanitize_fingerprint(&format!("{} | {}", chain.target, chain.goal));

    let mut pitfalls: Vec<String> = chain
        .pitfall_nodes
        .iter()
        .take(4)
        .map(|n| format!("[{}] {}", n.title, truncate_inline(&n.summary, 140)))
        .collect();
    if pitfalls.is_empty() {
        pitfalls.push(
            "确认返回前务必对比基准响应（Zero-Schrodinger），避免仅凭单一状态码误报。".to_string(),
        );
    }

    let mut raw_tags = tokenize_search_query(&format!("{title} {category} {}", chain.goal));
    if let Some(skill) = parsed_task.as_ref().and_then(|t| t.skill_name.as_ref()) {
        raw_tags.push(skill.clone());
    }
    let tags = normalize_tags(raw_tags);

    let confidence = chain.verdict_node.confidence.unwrap_or(0.90);
    let severity = infer_severity(&combined_text, confidence);

    let chain_parts = [
        chain.hypothesis_node.as_ref().map(|n| format!("Hypothesis: {}", n.summary)),
        chain.micro_task_node.as_ref().map(|n| format!("Task: {}", n.title)),
        chain.action_node.as_ref().map(|n| format!("Action: {}", n.summary)),
        Some(format!("Verdict: {}", chain.verdict_node.summary)),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" => ");

    let evidence_path = chain
        .verdict_node
        .evidence_path
        .clone()
        .unwrap_or_default();
    let now = Utc::now().to_rfc3339();

    let description = crate::shared_memory::generate_memory_description(&title, &trigger_condition);
    ExperienceCard {
        id: format!("exp_{}", Uuid::new_v4().simple()),
        title,
        description,
        category,
        target_fingerprint,
        trigger_condition,
        payload_template,
        pitfalls,
        tags,
        confidence,
        severity: Some(severity),
        pinned: false,
        source_workspace: workspace_label.to_string(),
        source_run_id: chain.run_id.clone(),
        source_node_id: chain.verdict_node.id.clone(),
        evidence_path,
        causal_chain_summary: chain_parts,
        exported_skill_name: None,
        recall_count: 0,
        retracted: false,
        retracted_reason: None,
        created_at: now.clone(),
        updated_at: now,
    }
}

fn format_chain_for_distiller(chain: &ConfirmedCausalChain) -> String {
    let pitfalls = if chain.pitfall_nodes.is_empty() {
        "(none)".to_string()
    } else {
        chain
            .pitfall_nodes
            .iter()
            .take(5)
            .map(|n| format!("- {}: {}", n.title, truncate_inline(&n.summary, 160)))
            .collect::<Vec<_>>()
            .join("\n")
    };

    format!(
        "Target: {}\nGoal: {}\nHypothesis: {}\nMicroTask: {}\nAction: {}\nVerdict ({:.2}): {}\nEvidence Excerpt:\n{}\n\nRejected / NeedsVerify Sibling Pitfalls:\n{}",
        sanitize_fingerprint(&chain.target),
        chain.goal,
        chain
            .hypothesis_node
            .as_ref()
            .map(|n| n.summary.as_str())
            .unwrap_or("(none)"),
        chain
            .micro_task_node
            .as_ref()
            .map(|n| format!("{} | {}", n.title, n.summary))
            .unwrap_or_else(|| "(none)".to_string()),
        chain
            .action_node
            .as_ref()
            .map(|n| n.summary.as_str())
            .unwrap_or("(none)"),
        chain.verdict_node.confidence.unwrap_or(0.9),
        chain.verdict_node.summary,
        truncate_inline(&chain.evidence_excerpt, 800),
        pitfalls
    )
}

fn read_evidence_excerpt(path_str: &str, max_bytes: usize) -> Option<String> {
    let content = fs::read_to_string(path_str).ok()?;
    Some(truncate_inline(&content, max_bytes))
}

fn sanitize_fingerprint(raw: &str) -> String {
    private_ip_regex()
        .replace_all(raw.trim(), "<INTERNAL_IP>")
        .to_string()
}

fn generalize_payload(raw: &str) -> String {
    let ip_clean =
        private_ip_regex().replace_all(raw.trim(), regex::NoExpand("${TARGET_HOST}"));
    url_port_regex()
        .replace_all(&ip_clean, regex::NoExpand("${TARGET_BASE_URL}"))
        .to_string()
}

fn infer_category_from_text(text: &str) -> &'static str {
    let lower = text.to_lowercase();
    if lower.contains("sqli")
        || lower.contains("sql")
        || lower.contains("xss")
        || lower.contains("ssrf")
        || lower.contains("rce")
        || lower.contains("http")
        || lower.contains("jwt")
        || lower.contains("/search")
    {
        "web"
    } else if lower.contains("elf")
        || lower.contains("binary")
        || lower.contains("pwn")
        || lower.contains("rop")
        || lower.contains("heap")
        || lower.contains("triage")
    {
        "pwn-re"
    } else if lower.contains("nmap") || lower.contains("recon") || lower.contains("port") {
        "recon"
    } else if lower.contains("rsa") || lower.contains("aes") || lower.contains("crypto") {
        "crypto"
    } else {
        "general"
    }
}

fn infer_severity(text: &str, confidence: f32) -> String {
    let lower = text.to_lowercase();
    if lower.contains("rce") || lower.contains("sqli") || lower.contains("command injection") {
        "high".to_string()
    } else if confidence >= 0.90 || lower.contains("jwt") || lower.contains("auth") {
        "high".to_string()
    } else if confidence >= 0.70 {
        "medium".to_string()
    } else {
        "low".to_string()
    }
}

fn normalize_tags(raw: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in raw {
        let t = item.trim().to_lowercase();
        if t.is_empty() || t.len() > 36 {
            continue;
        }
        if seen.insert(t.clone()) {
            out.push(t);
        }
        if out.len() >= 10 {
            break;
        }
    }
    out
}

fn truncate_inline(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in raw.chars().enumerate() {
        if idx >= max_chars {
            out.push_str("...");
            break;
        }
        out.push(if ch == '\n' || ch == '\r' { ' ' } else { ch });
    }
    out
}
