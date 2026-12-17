use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use handler_brain::{
    export_card_to_skill, BrainError, BrainStore, ExperienceCard, PostMortemDistiller,
    SkillEnableMode, SkillExportOptions, SkillLibraryManager, SkillOptEngine, SkillsIndexStore,
};
use handler_core::{
    EdgeRelation, GraphEdge, GraphNode, JudgeSource, NodeType, RunMode, RunRecord,
    SkillRegistry, Verdict,
};
use handler_llm::{
    estimate_tokens, ChatChoice, ChatCompletionRequest, ChatCompletionResponse, ChoiceMessage,
    ContextTier, LlmClient, LlmError, LlmResult, MicroTask, Planner, ProbeKind, PromptAssembler,
    PromptRole,
};
use handler_store::GraphStore;
use tempfile::TempDir;

#[derive(Clone)]
struct MockLlm {
    responses: Arc<Mutex<Vec<LlmResult<String>>>>,
    seen_prompts: Arc<Mutex<Vec<String>>>,
}

impl MockLlm {
    fn new(responses: Vec<LlmResult<String>>) -> Self {
        Self {
            responses: Arc::new(Mutex::new(responses)),
            seen_prompts: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

#[async_trait]
impl LlmClient for MockLlm {
    async fn chat(&self, request: &ChatCompletionRequest) -> LlmResult<ChatCompletionResponse> {
        let joined = request
            .messages
            .iter()
            .map(|m| m.content.as_str())
            .collect::<Vec<_>>()
            .join("\n---MSG---\n");
        self.seen_prompts.lock().unwrap().push(joined);

        let next = self
            .responses
            .lock()
            .unwrap()
            .remove(0)?;
        Ok(ChatCompletionResponse {
            id: Some("mock-id".to_string()),
            model: Some("mock-strata".to_string()),
            choices: vec![ChatChoice {
                index: 0,
                message: ChoiceMessage {
                    role: Some("assistant".to_string()),
                    content: Some(next),
                },
                finish_reason: Some("stop".to_string()),
            }],
            usage: None,
        })
    }

    fn model_name(&self) -> &str {
        "qwen3.8-flash-next-gyro-m"
    }

    fn max_ctx(&self) -> usize {
        32_768
    }

    fn max_output_tokens(&self) -> usize {
        2048
    }
}

fn repo_prompts_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../prompts")
        .canonicalize()
        .expect("prompts dir")
}

fn make_sample_card(run_id: &str, node_id: &str, evidence_path: &str) -> ExperienceCard {
    ExperienceCard {
        id: String::new(),
        title: "Boolean SQL Injection via /search?q= parameter".to_string(),
        description: "SQLi on /search?q= confirmed via boolean diff".to_string(),
        category: "web".to_string(),
        target_fingerprint: "http://<INTERNAL_IP>:8080/search | Flask Werkzeug SQLite".to_string(),
        trigger_condition: "q parameter concatenated directly into LIKE query".to_string(),
        payload_template: "curl -s \"${TARGET_BASE_URL}/search?q=' OR '1'='1\"".to_string(),
        pitfalls: vec![
            "Do not confirm on single HTTP 500 quote error without boolean contrast".to_string(),
        ],
        tags: vec![
            "sqli".to_string(),
            "boolean".to_string(),
            "search".to_string(),
            "sqlite".to_string(),
        ],
        confidence: 0.94,
        severity: Some("high".to_string()),
        pinned: false,
        source_workspace: "/tmp/ws-alpha".to_string(),
        source_run_id: run_id.to_string(),
        source_node_id: node_id.to_string(),
        evidence_path: evidence_path.to_string(),
        causal_chain_summary: "Hypothesis -> Action -> Evidence -> Confirmed".to_string(),
        exported_skill_name: None,
        recall_count: 0,
        retracted: false,
        retracted_reason: None,
        created_at: String::new(),
        updated_at: String::new(),
    }
}

#[test]
fn fts5_upsert_search_sanitization_and_cjk_fallback() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("nested").join("brain.db");
    let store = BrainStore::open(&db_path).expect("open brain.db with FTS5");

    // Zero-Schrodinger: missing evidence_path must be rejected.
    let invalid = make_sample_card("run_bad", "node_bad", "");
    assert!(matches!(
        store.upsert_card(&invalid),
        Err(BrainError::Validation(_))
    ));

    let ev_file = dir.path().join("ev_sqli.json");
    fs::write(&ev_file, "{\"flag\":\"flag{demo}\"}").unwrap();
    let mut card1 = make_sample_card("run_01", "node_v1", &ev_file.display().to_string());
    card1.pitfalls.push("参数注入差分响应对比必须一致".to_string());
    card1.causal_chain_summary = "验证 /search?q= 参数注入差分响应并提取flag".to_string();

    let saved = store.upsert_card(&card1).expect("insert card1");
    assert!(saved.id.starts_with("exp_"));

    // Idempotent upsert on same (source_run_id, source_node_id) preserves card ID.
    let mut card1_v2 = card1.clone();
    card1_v2.title = "Boolean SQL Injection on /search?q= endpoint".to_string();
    let updated = store.upsert_card(&card1_v2).expect("upsert update");
    assert_eq!(updated.id, saved.id);
    assert_eq!(store.list_cards(None, 20).unwrap().len(), 1);

    // Dirty query containing URL punctuation, SQL quotes, hyphens, and FTS5 reserved keywords.
    let hits = store
        .search(
            "http://127.0.0.1:9999/search?q=' OR NOT AND \"union\" CVE-2026-1337 sqli",
            5,
            true,
        )
        .expect("sanitized search should never error");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].card.id, saved.id);
    assert_eq!(hits[0].card.recall_count, 1);

    // CJK substring recall works cleanly even on partial Chinese phrases.
    let cjk_hits = store
        .search("参数注入差分响应", 5, false)
        .expect("CJK search");
    assert_eq!(cjk_hits.len(), 1);
    assert_eq!(cjk_hits[0].card.id, saved.id);
}

#[test]
fn post_mortem_distiller_extracts_confirmed_chains_and_skips_unconfirmed() {
    let dir = TempDir::new().unwrap();
    let store_path = dir.path().join("graph.db");
    let graph_store = GraphStore::open(&store_path).unwrap();
    let brain = BrainStore::open_in_memory().unwrap();

    let run = RunRecord::new(
        "http://10.12.34.56:8080/search",
        "Audit SQL injection on search parameter",
        RunMode::OfflineSolo,
        "qwen3.8",
    )
    .with_id("run_distill_1");
    graph_store.create_run(&run).unwrap();

    let ev_path = dir.path().join("sqli_diff.json");
    fs::write(
        &ev_path,
        r#"{"baseline":{"status":200,"len":120},"attack":{"status":200,"len":512}}"#,
    )
    .unwrap();

    let hyp = GraphNode::new(
        &run.id,
        NodeType::Hypothesis,
        "Hypothesis: q param SQLi",
        "q is concatenated into SQL query without binding",
    );
    let task_meta = serde_json::to_string(&MicroTask {
        title: "Verify boolean SQLi on /search?q=".to_string(),
        hypothesis: "q is vulnerable to boolean SQLi".to_string(),
        probe_kind: ProbeKind::Bash,
        skill_name: Some("sqli-three-gate".to_string()),
        command_or_tool: "curl -s http://10.12.34.56:8080/search?q=1%27%20OR%201%3D1--".to_string(),
        success_criteria: "Contrast between true and false predicates".to_string(),
        tier: ContextTier::Tier1,
    })
    .unwrap();
    let mt = GraphNode::new(&run.id, NodeType::MicroTask, "Verify boolean SQLi on /search?q=", "probe")
        .with_metadata_json(task_meta);
    let act = GraphNode::new(
        &run.id,
        NodeType::Action,
        "Action: curl /search",
        "Executed boolean SQLi contrast",
    )
    .with_evidence_path(ev_path.display().to_string());
    let ev = GraphNode::new(
        &run.id,
        NodeType::Evidence,
        "Evidence: r01_t01",
        "status=200 diff=392 bytes",
    )
    .with_evidence_path(ev_path.display().to_string());
    let verdict_confirmed = GraphNode::new(
        &run.id,
        NodeType::Verdict,
        "Verdict (confirmed): Verify boolean SQLi on /search?q=",
        "Confirmed boolean SQLi",
    )
    .with_verdict(&Verdict::Confirmed {
        confidence: 0.96,
        source: JudgeSource::HardGate,
        summary: "Deterministic boolean diff confirmed".to_string(),
        evidence_path: ev_path.display().to_string(),
    });

    // Unconfirmed siblings that must NOT become cards, but Rejected SHOULD enter pitfalls.
    let verdict_rejected = GraphNode::new(
        &run.id,
        NodeType::Verdict,
        "Verdict (rejected): Single quote 500 error",
        "Rejected single quote HTTP 500 false positive from WAF",
    )
    .with_verdict(&Verdict::Rejected {
        reason: "WAF returns 500 on stray single quotes without SQL execution".to_string(),
    });
    let verdict_needs = GraphNode::new(
        &run.id,
        NodeType::Verdict,
        "Verdict (needs_verify): Blind sleep",
        "Timing jitter inconclusive",
    )
    .with_verdict(&Verdict::NeedsVerify {
        confidence: 0.45,
        next_probe_hint: "Repeat sleep(3) 3 times".to_string(),
    });

    for n in [
        &hyp,
        &mt,
        &act,
        &ev,
        &verdict_confirmed,
        &verdict_rejected,
        &verdict_needs,
    ] {
        graph_store.insert_node(n).unwrap();
    }
    graph_store
        .insert_edge(&GraphEdge::new(&run.id, &hyp.id, &mt.id, EdgeRelation::Derives))
        .unwrap();
    graph_store
        .insert_edge(&GraphEdge::new(&run.id, &mt.id, &act.id, EdgeRelation::Tests))
        .unwrap();
    graph_store
        .insert_edge(&GraphEdge::new(&run.id, &act.id, &ev.id, EdgeRelation::Produces))
        .unwrap();
    graph_store
        .insert_edge(&GraphEdge::new(
            &run.id,
            &ev.id,
            &verdict_confirmed.id,
            EdgeRelation::JudgedBy,
        ))
        .unwrap();

    let graph = graph_store.load_graph(&run.id).unwrap();
    let summary = PostMortemDistiller::distill_graph_deterministic(&brain, &graph, "ws-test")
        .expect("distill graph");

    assert_eq!(summary.confirmed_chains_found, 1);
    assert_eq!(summary.cards_distilled.len(), 1);
    assert_eq!(summary.skipped_without_evidence, 0);
    assert!(!summary.used_llm);

    let card = &summary.cards_distilled[0];
    assert_eq!(card.category, "web");
    // Private IP 10.12.34.56 should be generalized/masked.
    assert!(!card.target_fingerprint.contains("10.12.34.56"));
    assert!(card.target_fingerprint.contains("<INTERNAL_IP>"));
    assert!(card.payload_template.contains("${TARGET_BASE_URL}"));
    assert!(card
        .pitfalls
        .iter()
        .any(|p| p.contains("WAF") || p.contains("500")));

    // Write Lesson node back to workspace graph.
    let lessons =
        PostMortemDistiller::record_lesson_nodes(&graph_store, &run.id, &summary.cards_distilled)
            .expect("record lessons");
    assert_eq!(lessons.len(), 1);
    // Calling record_lesson_nodes twice is idempotent.
    let lessons_again =
        PostMortemDistiller::record_lesson_nodes(&graph_store, &run.id, &summary.cards_distilled)
            .unwrap();
    assert_eq!(lessons, lessons_again);

    let reloaded = graph_store.load_graph(&run.id).unwrap();
    assert!(reloaded
        .nodes
        .iter()
        .any(|n| n.node_type == NodeType::Lesson && n.id == lessons[0]));
}

#[tokio::test]
async fn llm_assisted_distiller_handles_think_blocks_regex_escapes_and_fallback() {
    let dir = TempDir::new().unwrap();
    let graph_store = GraphStore::open(&dir.path().join("g.db")).unwrap();
    let brain = BrainStore::open_in_memory().unwrap();

    let run = RunRecord::new("http://127.0.0.1:8080", "Capture JWT flag", RunMode::OfflineSolo, "m")
        .with_id("run_llm_distill");
    graph_store.create_run(&run).unwrap();
    let ev_path = dir.path().join("jwt.log");
    fs::write(&ev_path, "flag{jwt_none_ok}").unwrap();

    let confirmed = GraphNode::new(&run.id, NodeType::Verdict, "Verdict: JWT alg=none", "bypass")
        .with_verdict(&Verdict::Confirmed {
            confidence: 0.95,
            source: JudgeSource::HardGate,
            summary: "JWT alg=none accepted".to_string(),
            evidence_path: ev_path.display().to_string(),
        });
    graph_store.insert_node(&confirmed).unwrap();
    let graph = graph_store.load_graph(&run.id).unwrap();

    // Case 1: LLM outputs <think> + invalid regex escapes like \d inside JSON payload_template.
    let messy_json = r#"<think>distilling confirmed JWT bypass</think>
```json
{
  "title": "JWT alg=none Signature Bypass",
  "category": "web",
  "target_fingerprint": "Bearer JWT endpoint accepting alg=none regex ^eyJ\d+",
  "trigger_condition": "Server fails to pin expected HMAC/RSA algorithm",
  "payload_template": "header={\"alg\":\"none\",\"typ\":\"JWT\"} regex=\w+",
  "pitfalls": ["Verify signature check fails on tampered HS256 before claiming alg=none"],
  "tags": ["jwt", "alg-none", "auth"],
  "severity": "high"
}
```"#;
    let client = MockLlm::new(vec![Ok(messy_json.to_string())]);
    let res = PostMortemDistiller::distill_graph_with_llm(
        &brain,
        &graph,
        "ws-jwt",
        &client,
        &repo_prompts_dir(),
    )
    .await
    .expect("LLM distill succeeds");

    assert!(res.used_llm);
    assert_eq!(res.cards_distilled.len(), 1);
    assert_eq!(res.cards_distilled[0].title, "JWT alg=none Signature Bypass");
    assert_eq!(res.cards_distilled[0].source_node_id, confirmed.id);

    // Case 2: LLM failure falls back cleanly to deterministic distillation.
    let failing_client = MockLlm::new(vec![Err(LlmError::EmptyResponse)]);
    let fallback_res = PostMortemDistiller::distill_graph_with_llm(
        &brain,
        &graph,
        "ws-jwt",
        &failing_client,
        &repo_prompts_dir(),
    )
    .await
    .expect("fallback deterministic distill succeeds");
    assert!(!fallback_res.used_llm);
    assert_eq!(fallback_res.cards_distilled.len(), 1);
}

#[test]
fn one_click_skill_export_generates_valid_skill_md_loadable_by_registry() {
    let dir = TempDir::new().unwrap();
    let brain = BrainStore::open(&dir.path().join("brain.db")).unwrap();
    let ev_path = dir.path().join("ev.log");
    fs::write(&ev_path, "evidence").unwrap();

    // Include colons & quotes to verify serde_yaml escaping integrity.
    let mut card = make_sample_card("run_exp", "node_exp", &ev_path.display().to_string());
    card.title = "SQLi: Boolean Contrast \"Quote\" Bypass".to_string();
    let saved = brain.upsert_card(&card).unwrap();

    let skills_root = dir.path().join("user_skills");
    let exported = export_card_to_skill(
        &brain,
        &saved.id,
        &SkillExportOptions {
            skill_name: None,
            category: Some("web".to_string()),
            offline_ready: true,
            overwrite: false,
            output_root: skills_root.clone(),
        },
    )
    .expect("export skill");

    assert!(exported.skill_md_path.is_file());
    let reg = SkillRegistry::scan_dirs(std::slice::from_ref(&skills_root)).unwrap();
    let loaded = reg
        .load_body(&exported.skill_name)
        .expect("SkillRegistry must load exported SKILL.md");
    assert_eq!(loaded.entry.meta.category, "web");
    assert!(loaded.entry.meta.offline_ready);
    assert!(loaded.body.contains("Payload Template"));

    let reloaded_card = brain.get_card(&saved.id).unwrap();
    assert_eq!(
        reloaded_card.exported_skill_name.as_deref(),
        Some(exported.skill_name.as_str())
    );

    // Overwrite guard when overwrite=false.
    let dup = export_card_to_skill(
        &brain,
        &saved.id,
        &SkillExportOptions {
            skill_name: Some(exported.skill_name.clone()),
            category: None,
            offline_ready: true,
            overwrite: false,
            output_root: skills_root,
        },
    );
    assert!(matches!(dup, Err(BrainError::SkillAlreadyExists(_))));
}

#[tokio::test]
async fn planner_recalls_prior_brain_experience_on_similar_target() {
    let dir = TempDir::new().unwrap();
    let brain = BrainStore::open(&dir.path().join("brain.db")).unwrap();
    let graph_store = GraphStore::open(&dir.path().join("ws_b.db")).unwrap();
    let ev_path = dir.path().join("target_a.log");
    fs::write(&ev_path, "target A confirmed diff").unwrap();

    let mut card = make_sample_card("run_a", "node_a", &ev_path.display().to_string());
    card.payload_template = "curl -s \"${TARGET_BASE_URL}/search?q=%27%20OR%201%3D1--\"".to_string();
    let saved = brain.upsert_card(&card).unwrap();

    // Simulate Target B querying BrainStore before Planner runs.
    let recalled = brain
        .recall_planner_hints(
            "http://127.0.0.1:19088/search",
            "Find SQL injection in /search?q=",
            &[],
            3,
        )
        .expect("recall hints");
    assert_eq!(recalled.len(), 1);
    assert_eq!(recalled[0].card.id, saved.id);
    assert_eq!(recalled[0].card.recall_count, 1);

    let hints: Vec<_> = recalled
        .iter()
        .map(|r| r.card.to_planner_memory_hint())
        .collect();

    let plan_json = r#"{
      "tasks": [{
        "title": "Fast boolean SQLi on /search?q=",
        "hypothesis": "Reuse Target A boolean SQLi pattern on Target B",
        "probe_kind": "bash",
        "skill_name": null,
        "command_or_tool": "curl -s http://127.0.0.1:19088/search?q=%27%20OR%201%3D1--",
        "success_criteria": "Response leaks flag or differs cleanly from baseline",
        "tier": "tier1"
      }]
    }"#;
    let client = MockLlm::new(vec![Ok(plan_json.to_string())]);
    let assembler = PromptAssembler::new(repo_prompts_dir());
    let planner = Planner::new(client.clone(), assembler, true).with_recalled_memories(hints);
    let skills = SkillRegistry::default();

    let planned = planner
        .plan_into_graph(
            &graph_store,
            &skills,
            None,
            "http://127.0.0.1:19088/search",
            "Find SQL injection in /search?q=",
            RunMode::OfflineSolo,
            ContextTier::Tier1,
        )
        .await
        .expect("planner succeeds");

    assert_eq!(planned.plan.tasks.len(), 1);
    let prompts = client.seen_prompts.lock().unwrap();
    assert!(prompts[0].contains("第二大脑历史召回经验"));
    assert!(prompts[0].contains("%27%20OR%201%3D1--"));
}

#[test]
fn retract_demote_and_restore_brain_experience_excludes_retracted_from_recall() {
    let store = BrainStore::open_in_memory().expect("open brain in memory");
    let card = make_sample_card("run_r1", "node_r1", "artifacts/r1.log");
    let saved = store.upsert_card(&card).expect("upsert");

    let hits_before = store
        .recall_planner_hints("http://10.0.0.5/search", "sqli boolean", &[], 3)
        .expect("recall before retract");
    assert_eq!(hits_before.len(), 1);

    let demoted = store.demote_card(&saved.id, 0.25).expect("demote");
    assert!(demoted.confidence < saved.confidence);

    let retracted = store
        .retract_card(&saved.id, "Target WAF patched SQLi pattern")
        .expect("retract");
    assert!(retracted.retracted);
    assert_eq!(
        retracted.retracted_reason.as_deref(),
        Some("Target WAF patched SQLi pattern")
    );

    // Retracted cards must not appear in recall_planner_hints, search, or default list_cards.
    assert!(store
        .recall_planner_hints("http://10.0.0.5/search", "sqli boolean", &[], 3)
        .unwrap()
        .is_empty());
    assert!(store.list_cards(None, 20).unwrap().is_empty());
    assert_eq!(store.list_all_cards(true, 20).unwrap().len(), 1);

    // Restoring re-indexes into FTS5.
    let restored = store.restore_card(&saved.id).expect("restore");
    assert!(!restored.retracted);
    let hits_after = store
        .recall_planner_hints("http://10.0.0.5/search", "sqli boolean", &[], 3)
        .unwrap();
    assert_eq!(hits_after.len(), 1);
}

#[test]
fn v04_cyberstrike_fts5_sub20ms_router_and_symlink_sync() {
    let temp = TempDir::new().expect("tempdir");
    let idx = SkillsIndexStore::open(&temp.path().join("skills_index.db")).expect("open skills_index");

    let real_cs = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../参考/CyberStrike/.cyberstrike/skill");
    let source_dir = if real_cs.is_dir() {
        real_cs
    } else {
        let synth = temp.path().join("synth_pack");
        for i in 0..1000 {
            let d = synth.join(format!("skill-{i:04}"));
            fs::create_dir_all(&d).unwrap();
            let topic = match i % 3 {
                0 => "active directory kerberos golden ticket",
                1 => "sql injection boolean diff baseline",
                _ => "jwt alg none rsa hmac key confusion",
            };
            fs::write(
                d.join("SKILL.md"),
                format!("---\nname: synth-skill-{i:04}\ncategory: web\ntriggers:\n  - test\nsummary: CyberStrike simulated SOP for {topic}\n---\n# SOP {i}\nSteps.\n"),
            )
            .unwrap();
        }
        synth
    };

    let sync_res = idx
        .sync_cyberstrike_pack(&source_dir, None)
        .expect("sync CyberStrike skill pack");
    if PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../参考/CyberStrike/.cyberstrike/skill")
        .is_dir()
    {
        assert!(
            sync_res.indexed_count >= 7000,
            "expected >= 7000 real CyberStrike skills, got {}",
            sync_res.indexed_count
        );
    } else {
        assert_eq!(sync_res.indexed_count, 1000);
    }

    for q in ["kerberos", "sql injection", "jwt"] {
        let res = idx.search(q, None, false, 10).expect("FTS5 search");
        assert!(!res.hits.is_empty(), "expected hits for '{q}'");
        assert!(
            res.elapsed_ms < 20,
            "expected FTS5 search for '{q}' < 20ms, took {}ms",
            res.elapsed_ms
        );
    }

    // SkillLibraryManager: custom skill creation + <250-token handler-skills router + agent link
    let lib_root = temp.path().join("handler_home/skills");
    let mgr = SkillLibraryManager::new(lib_root.clone());
    mgr.create_custom_skill(
        "ssrf-cloud-meta",
        "web",
        "SSRF IMDSv2 metadata bypass verification",
        vec!["ssrf".to_string(), "aws".to_string()],
        "## Steps\n\n1. Compare baseline vs metadata token probe.",
        false,
        &idx,
    )
    .expect("create custom skill");

    let claude_dir = temp.path().join("agents/.claude/skills");
    let codex_dir = temp.path().join("agents/.codex/skills");
    let mut agent_dirs = BTreeMap::new();
    agent_dirs.insert("claude".to_string(), claude_dir.clone());
    agent_dirs.insert("codex".to_string(), codex_dir.clone());

    let report_router = mgr
        .sync_to_agent_dirs(&agent_dirs, &idx)
        .expect("sync with router enabled");
    assert!(report_router.state.router_enabled);
    let router_md = fs::read_to_string(claude_dir.join("handler-skills/SKILL.md"))
        .expect("handler-skills linked to claude");
    assert!(router_md.contains("handler skills search"));
    assert!(estimate_tokens(&router_md) < 250);

    // Disable router -> distributes library skills individually
    let mut st = mgr.load_state();
    st.router_enabled = false;
    st.enable_mode = SkillEnableMode::Copy;
    mgr.save_state(&st).unwrap();
    let report_direct = mgr
        .sync_to_agent_dirs(&agent_dirs, &idx)
        .expect("sync individual library skills");
    assert!(!report_direct.state.router_enabled);
    assert!(codex_dir.join("ssrf-cloud-meta/SKILL.md").is_file());
}

#[test]
fn v04_skill_opt_sleep_budget_rejected_buffer_and_atomic_symlink_update() {
    let temp = TempDir::new().expect("tempdir");
    let brain = BrainStore::open(&temp.path().join("brain.db")).unwrap();
    let idx = SkillsIndexStore::open(&temp.path().join("skills_index.db")).unwrap();
    let lib_root = temp.path().join("skills_lib");
    let mgr = SkillLibraryManager::new(lib_root.clone());

    // Create oversized ~1500-token SOP to verify <=1000 token convergence
    let long_padding = "Baseline contrast validation guideline step detail word. ".repeat(180);
    let created = mgr
        .create_custom_skill(
            "sqli-guard",
            "web",
            "SQLi Guard SOP",
            vec!["sqli".to_string()],
            &format!("## Steps\n\n{long_padding}"),
            true,
            &idx,
        )
        .unwrap();
    let skill_md = PathBuf::from(&created.skill_md_path);

    // Link library skill to mock external agent dir (Copy/Link fallback)
    let linked_agent_dir = temp.path().join("claude_skills/sqli-guard");
    handler_brain::link_or_copy_dir(&PathBuf::from(&created.skill_dir), &linked_agent_dir, true)
        .expect("link_or_copy_dir");

    // Build trajectory graph with Confirmed + Rejected nodes
    let gstore = GraphStore::open(&temp.path().join("graph.db")).unwrap();
    let run = RunRecord::new("http://127.0.0.1:8080", "SQLi", RunMode::OfflineSolo, "m")
        .with_id("run_opt_1");
    gstore.create_run(&run).unwrap();
    let ev_path = temp.path().join("diff.json");
    fs::write(&ev_path, "confirmed").unwrap();

    let n_conf = GraphNode::new(&run.id, NodeType::Verdict, "Confirmed SQLi", "Verified boolean diff")
        .with_verdict(&Verdict::Confirmed {
            confidence: 0.92,
            source: JudgeSource::HardGate,
            summary: "Response diff confirmed".to_string(),
            evidence_path: ev_path.display().to_string(),
        });
    let n_rej = GraphNode::new(
        &run.id,
        NodeType::Verdict,
        "Rejected 500 WAF trap",
        "WAF blocked single quote with static 500 page",
    )
    .with_verdict(&Verdict::Rejected {
        reason: "Static WAF 500 trap".to_string(),
    });
    gstore.insert_node(&n_conf).unwrap();
    gstore.insert_node(&n_rej).unwrap();
    let graph = gstore.load_graph(&run.id).unwrap();

    // 1. Propose staged diff: disk SKILL.md must remain untouched, token budget <= 1000, ops 1..=3
    let original_disk = fs::read_to_string(&skill_md).unwrap();
    let proposal = SkillOptEngine::propose_deterministic(&brain, "sqli-guard", &skill_md, &graph)
        .expect("propose deterministic SkillOpt");
    assert_eq!(proposal.status, "staged");
    assert!((1..=3).contains(&proposal.ops.len()));
    assert!(proposal.token_estimate <= 1_000, "token_estimate={}", proposal.token_estimate);
    assert_eq!(fs::read_to_string(&skill_md).unwrap(), original_disk);

    // 2. Reject -> Rejected-Edit Buffer stores fingerprints and prevents duplicate re-proposal
    let rejected = SkillOptEngine::reject_proposal(&brain, &proposal.id, "Too verbose").unwrap();
    assert_eq!(rejected.status, "rejected");
    let buf = SkillOptEngine::list_rejected_edits(&brain, "sqli-guard").unwrap();
    assert_eq!(buf.len(), proposal.ops.len());
    let dup_attempt = SkillOptEngine::propose_deterministic(&brain, "sqli-guard", &skill_md, &graph);
    assert!(dup_attempt.is_err(), "expected rejected edits to be skipped");

    // 3. Propose & approve on fresh skill and verify atomic update
    let created2 = mgr
        .create_custom_skill(
            "sqli-guard-v2",
            "web",
            "SQLi Guard V2",
            vec!["sqli".to_string()],
            "## Steps\n\nCompare baseline vs attack.",
            true,
            &idx,
        )
        .unwrap();
    let skill_md2 = PathBuf::from(&created2.skill_md_path);
    let prop2 = SkillOptEngine::propose_deterministic(&brain, "sqli-guard-v2", &skill_md2, &graph)
        .expect("propose on v2");
    let approved = SkillOptEngine::approve_proposal(&brain, &prop2.id).expect("approve SkillOpt");
    assert_eq!(approved.status, "approved");
    let updated_md = fs::read_to_string(&skill_md2).unwrap();
    assert!(updated_md.contains("Pitfalls") || updated_md.contains("Verified Pattern"));
    assert!(estimate_tokens(&updated_md) <= 1_000);
}

#[test]
fn v04_master_system_dual_layer_prompt_assembly() {
    let assembled = PromptAssembler::new(repo_prompts_dir())
        .load_system_prompt(PromptRole::Planner)
        .expect("assemble dual-layer planner prompt");
    assert!(assembled.contains("Zero-Schrödinger Verification & JEV Role"));
    assert!(assembled.contains("Three-Gate Differential Standard"));
}
