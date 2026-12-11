use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use handler_core::{JudgeSource, Verdict};
use handler_judge::{
    parse_system_one_or_direct_decision, CommandEvidence, CompositeJudgeRouter, DualCoreJudge,
    HttpDiffEvidence, HttpObservation, JevChoice, JudgeEngine, JudgeError, JudgeRequest,
    LocalJudge, OfflineLocalJudge, OnlineGeneralLlmJudge, TypeSafeJevJudge,
};
use handler_llm::{
    ChatChoice, ChatCompletionRequest, ChatCompletionResponse, ChoiceMessage, LlmClient, LlmError,
    LlmResult,
};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root should resolve")
}

#[derive(Clone)]
struct StubLlmClient {
    calls: Arc<AtomicUsize>,
    reply: String,
}

impl StubLlmClient {
    fn new(reply: impl Into<String>) -> Self {
        Self {
            calls: Arc::new(AtomicUsize::new(0)),
            reply: reply.into(),
        }
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl LlmClient for StubLlmClient {
    async fn chat(&self, _request: &ChatCompletionRequest) -> LlmResult<ChatCompletionResponse> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(ChatCompletionResponse {
            id: Some("stub-jev".to_string()),
            model: Some("groy-m".to_string()),
            choices: vec![ChatChoice {
                index: 0,
                message: ChoiceMessage {
                    role: Some("assistant".to_string()),
                    content: Some(self.reply.clone()),
                },
                finish_reason: Some("stop".to_string()),
            }],
            usage: None,
        })
    }

    fn model_name(&self) -> &str {
        "groy-m"
    }

    fn max_ctx(&self) -> usize {
        24_576
    }
}

#[tokio::test]
async fn adversarial_suite_1_hard_gate_confirmed_short_circuits_llm() {
    let root = repo_root();
    let stub = StubLlmClient::new(r#"{"noul":0.1,"score":1,"choice":"reject","reason":"unused"}"#);
    let arbiter = OfflineLocalJudge::new(stub.clone(), root.join("prompts"), 0.85, 0.40);
    let judge = DualCoreJudge::new(true, Box::new(arbiter));

    // HTTP diff with differential regex match -> Confirmed without calling LLM.
    let http_req = JudgeRequest {
        hypothesis: "SQL injection on /search?q=".to_string(),
        success_criteria: "SQL syntax error only on attack payload".to_string(),
        evidence_path: "artifacts/run_1/act_diff.json".to_string(),
        http_diff: Some(HttpDiffEvidence {
            baseline: HttpObservation {
                status_code: 200,
                body_len: 120,
                duration_ms: 12.0,
                body_sha256: "aaa".to_string(),
                body_snippet: "Search results: 0".to_string(),
                regex_matched: false,
            },
            attack: HttpObservation {
                status_code: 500,
                body_len: 340,
                duration_ms: 18.0,
                body_sha256: "bbb".to_string(),
                body_snippet: "You have an error in your SQL syntax".to_string(),
                regex_matched: true,
            },
            status_changed: true,
            length_delta: 220,
            latency_delta_ms: 6.0,
            similarity_ratio: 0.25,
            gate_hint: Some("strong_diff".to_string()),
        }),
        command_evidence: None,
    };

    let v1 = judge.evaluate(http_req).await.expect("evaluate http_req");
    assert!(matches!(
        v1,
        Verdict::Confirmed {
            source: JudgeSource::HardGate,
            ..
        }
    ));
    assert_eq!(stub.call_count(), 0);

    // Command evidence with exit_code == 0 and flag{...} -> Confirmed without calling LLM.
    let cmd_req = JudgeRequest {
        hypothesis: "Exploit prints flag".to_string(),
        success_criteria: "flag{...} in stdout".to_string(),
        evidence_path: "artifacts/run_1/act_exp.log".to_string(),
        http_diff: None,
        command_evidence: Some(CommandEvidence {
            command: "python3 scratch/exp.py".to_string(),
            exit_code: Some(0),
            timed_out: false,
            output_preview: "PWNED: flag{hard_gate_verified_01}".to_string(),
            expected_regex: None,
        }),
    };

    let v2 = judge.evaluate(cmd_req).await.expect("evaluate cmd_req");
    assert!(matches!(
        v2,
        Verdict::Confirmed {
            source: JudgeSource::HardGate,
            ..
        }
    ));
    assert_eq!(stub.call_count(), 0);
}

#[tokio::test]
async fn adversarial_suite_2_rejected_on_identical_baseline_and_low_jev_noul() {
    let root = repo_root();
    let stub = StubLlmClient::new(
        r#"{"noul":0.18,"score":1.5,"choice":"reject","next_probe_hint":"","reason":"Generic 500 WAF page without differential proof"}"#,
    );
    let arbiter = OfflineLocalJudge::new(stub.clone(), root.join("prompts"), 0.85, 0.40);
    let judge = DualCoreJudge::new(true, Box::new(arbiter));

    // Byte-identical baseline vs attack -> HardGate directly returns Rejected.
    let identical_req = JudgeRequest {
        hypothesis: "Reflected XSS on /echo".to_string(),
        success_criteria: "Payload reflected unescaped".to_string(),
        evidence_path: "artifacts/run_2/xss.json".to_string(),
        http_diff: Some(HttpDiffEvidence {
            baseline: HttpObservation {
                status_code: 200,
                body_len: 50,
                duration_ms: 8.0,
                body_sha256: "samehash".to_string(),
                body_snippet: "ok".to_string(),
                regex_matched: false,
            },
            attack: HttpObservation {
                status_code: 200,
                body_len: 50,
                duration_ms: 9.0,
                body_sha256: "samehash".to_string(),
                body_snippet: "ok".to_string(),
                regex_matched: false,
            },
            status_changed: false,
            length_delta: 0,
            latency_delta_ms: 1.0,
            similarity_ratio: 1.0,
            gate_hint: Some("no_diff".to_string()),
        }),
        command_evidence: None,
    };

    let v_identical = judge
        .evaluate(identical_req)
        .await
        .expect("evaluate identical");
    assert!(matches!(v_identical, Verdict::Rejected { .. }));
    assert_eq!(stub.call_count(), 0);

    // Ambiguous 500 error escalated to OfflineLocalJudge -> noul 0.18 < 0.40 -> Rejected.
    let noisy_500_req = JudgeRequest {
        hypothesis: "Possible SQLi on /profile".to_string(),
        success_criteria: "Differential SQL error".to_string(),
        evidence_path: "artifacts/run_2/500.json".to_string(),
        http_diff: Some(HttpDiffEvidence {
            baseline: HttpObservation {
                status_code: 200,
                body_len: 200,
                duration_ms: 10.0,
                body_sha256: "base".to_string(),
                body_snippet: "Profile page".to_string(),
                regex_matched: false,
            },
            attack: HttpObservation {
                status_code: 500,
                body_len: 150,
                duration_ms: 12.0,
                body_sha256: "err500".to_string(),
                body_snippet: "Internal Server Error".to_string(),
                regex_matched: false,
            },
            status_changed: true,
            length_delta: -50,
            latency_delta_ms: 2.0,
            similarity_ratio: 0.4,
            gate_hint: Some("ambiguous".to_string()),
        }),
        command_evidence: None,
    };

    let v_noisy = judge.evaluate(noisy_500_req).await.expect("evaluate noisy");
    assert!(matches!(v_noisy, Verdict::Rejected { .. }));
    assert_eq!(stub.call_count(), 1);
}

#[tokio::test]
async fn adversarial_suite_3_needs_verify_and_zero_schrodinger_downgrade() {
    let root = repo_root();

    // Case A: Mid-band noul (0.62) -> NeedsVerify.
    let mid_stub = StubLlmClient::new(
        r#"{"noul":0.62,"score":5.5,"choice":"probe_again","next_probe_hint":"Compare 1=1 vs 1=2 length delta","reason":"Length shifted without explicit error or time proof"}"#,
    );
    let judge_mid = DualCoreJudge::new(
        true,
        Box::new(OfflineLocalJudge::new(
            mid_stub.clone(),
            root.join("prompts"),
            0.85,
            0.40,
        )),
    );

    let ambig_req = JudgeRequest {
        hypothesis: "Blind boolean SQLi".to_string(),
        success_criteria: "True vs false length divergence".to_string(),
        evidence_path: "artifacts/run_3/ambig.json".to_string(),
        http_diff: Some(HttpDiffEvidence {
            baseline: HttpObservation {
                status_code: 200,
                body_len: 500,
                duration_ms: 15.0,
                body_sha256: "h1".to_string(),
                body_snippet: "Items: 5".to_string(),
                regex_matched: false,
            },
            attack: HttpObservation {
                status_code: 200,
                body_len: 420,
                duration_ms: 16.0,
                body_sha256: "h2".to_string(),
                body_snippet: "Items: 0".to_string(),
                regex_matched: false,
            },
            status_changed: false,
            length_delta: -80,
            latency_delta_ms: 1.0,
            similarity_ratio: 0.80,
            gate_hint: Some("ambiguous".to_string()),
        }),
        command_evidence: None,
    };

    let v_mid = judge_mid.evaluate(ambig_req).await.expect("evaluate mid");
    match v_mid {
        Verdict::NeedsVerify {
            confidence,
            next_probe_hint,
        } => {
            assert!((confidence - 0.62).abs() < 0.01);
            assert!(next_probe_hint.contains("1=1 vs 1=2"));
        }
        other => panic!("expected NeedsVerify, got {other:?}"),
    }
    assert_eq!(mid_stub.call_count(), 1);

    // Case B: High noul (0.95) WITHOUT evidence_path must downgrade to NeedsVerify (Zero-Schrödinger).
    let high_stub = StubLlmClient::new(
        r#"{"noul":0.95,"score":9.0,"choice":"confirm","next_probe_hint":"","reason":"Strong indicator"}"#,
    );
    let judge_no_ev = DualCoreJudge::new(
        true,
        Box::new(OfflineLocalJudge::new(
            high_stub,
            root.join("prompts"),
            0.85,
            0.40,
        )),
    );

    let no_ev_req = JudgeRequest {
        hypothesis: "Claimed RCE".to_string(),
        success_criteria: "id output".to_string(),
        evidence_path: "".to_string(),
        http_diff: None,
        command_evidence: Some(CommandEvidence {
            command: "curl http://127.0.0.1/rce".to_string(),
            exit_code: Some(0),
            timed_out: false,
            output_preview: "uid=33(www-data)".to_string(),
            expected_regex: Some("uid=".to_string()),
        }),
    };

    let v_downgraded = judge_no_ev
        .evaluate(no_ev_req)
        .await
        .expect("evaluate missing evidence");
    assert!(matches!(v_downgraded, Verdict::NeedsVerify { .. }));
}

#[tokio::test]
async fn typesafe_jev_skeleton_blocks_when_disabled_and_parses_when_enabled() {
    let disabled = TypeSafeJevJudge::new(
        "https://api.typesafe.ai/v1/systemone",
        "",
        false,
        0.85,
        0.40,
        10,
    )
    .expect("create disabled jev");

    let sample_req = JudgeRequest {
        hypothesis: "Auth bypass".to_string(),
        success_criteria: "Admin JSON returned".to_string(),
        evidence_path: "artifacts/run_4/auth.json".to_string(),
        http_diff: None,
        command_evidence: None,
    };

    let offline_res = disabled.evaluate(sample_req.clone()).await;
    assert!(matches!(offline_res, Err(JudgeError::OfflineBlocked)));

    // Enabled against local loopback mock TypeSafe Jev endpoint.
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock jev");
    let addr = listener.local_addr().expect("mock jev addr");
    tokio::spawn(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf).await;
            let body = json!({
                "noul": 0.91,
                "score": 8.5,
                "choice": "confirm",
                "next_probe_hint": "",
                "reason": "Mock TypeSafe Jev confirmed auth bypass"
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes()).await;
            let _ = stream.shutdown().await;
        }
    });

    let enabled = TypeSafeJevJudge::new(
        format!("http://{addr}/v1/systemone"),
        "test-jev-key",
        true,
        0.85,
        0.40,
        10,
    )
    .expect("create enabled jev");

    let online_verdict = enabled.evaluate(sample_req).await.expect("online jev verdict");
    assert!(matches!(
        online_verdict,
        Verdict::Confirmed {
            source: JudgeSource::TypeSafeJev,
            ..
        }
    ));
}

#[derive(Clone)]
struct ScriptedLlmClient {
    model: String,
    calls: Arc<AtomicUsize>,
    reply: Result<String, u16>,
}

impl ScriptedLlmClient {
    fn ok(model: impl Into<String>, reply: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            calls: Arc::new(AtomicUsize::new(0)),
            reply: Ok(reply.into()),
        }
    }

    fn err(model: impl Into<String>, status: u16) -> Self {
        Self {
            model: model.into(),
            calls: Arc::new(AtomicUsize::new(0)),
            reply: Err(status),
        }
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl LlmClient for ScriptedLlmClient {
    async fn chat(&self, _request: &ChatCompletionRequest) -> LlmResult<ChatCompletionResponse> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        match &self.reply {
            Ok(content) => Ok(ChatCompletionResponse {
                id: Some("scripted".to_string()),
                model: Some(self.model.clone()),
                choices: vec![ChatChoice {
                    index: 0,
                    message: ChoiceMessage {
                        role: Some("assistant".to_string()),
                        content: Some(content.clone()),
                    },
                    finish_reason: Some("stop".to_string()),
                }],
                usage: None,
            }),
            Err(status) => Err(LlmError::ApiError {
                status: *status,
                body: format!("mock upstream error {status}"),
            }),
        }
    }

    fn model_name(&self) -> &str {
        &self.model
    }

    fn max_ctx(&self) -> usize {
        262_144
    }

    fn max_output_tokens(&self) -> usize {
        32_768
    }
}

async fn spawn_systemone_mock(status: u16, body: String) -> String {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock systemone");
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let b = body.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf).await;
                let status_text = if status == 200 { "OK" } else { "Error" };
                let resp = format!(
                    "HTTP/1.1 {status} {status_text}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}",
                    b.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    format!("http://{addr}/v1/systemone")
}

#[test]
fn typesafe_systemone_native_answers_parse() {
    let native_json = json!({
        "model": "jev-latest",
        "answers": {
            "is_valid": { "type": "noul", "noul": 0.93 },
            "severity_score": { "type": "score", "score": 3.6, "confidence": 0.91 },
            "next_action": { "type": "choice", "choice": "confirm", "confidence": 0.94 }
        }
    })
    .to_string();

    let dec = parse_system_one_or_direct_decision(&native_json).expect("parse SystemOne response");
    assert!((dec.noul - 0.93).abs() < 0.001);
    assert!((dec.score - 9.0).abs() < 0.01);
    assert_eq!(dec.choice, JevChoice::Confirm);
}

#[tokio::test]
async fn composite_router_falls_back_from_jev_to_general_llm_with_think_and_regex_escapes() {
    let root = repo_root();
    let jev_503_url = spawn_systemone_mock(503, r#"{"error":"upstream timeout"}"#.to_string()).await;
    let jev = TypeSafeJevJudge::with_model(
        "typesafe_jev_online",
        jev_503_url,
        "jev-latest",
        "test-key",
        true,
        0.85,
        0.40,
        5,
    )
    .expect("create jev");

    // Simulate a reasoning model with long <think> block and raw pentest regex backslashes (\w, \|, \{, \').
    let long_think = "Analyzing HTTP diff and SQL syntax errors. ".repeat(60);
    let llm_reply = format!(
        "<think>\n{long_think}\n</think>\n```json\n{{\"noul\":0.91,\"score\":6.0,\"choice\":\"confirm\",\"next_probe_hint\":\"\",\"reason\":\"Matched regex \\w+\\|sql\\{{err\\}} on user\\'s input\"}}\n```"
    );
    let llm_client = Arc::new(ScriptedLlmClient::ok("deepseek-r1", llm_reply));
    let general = OnlineGeneralLlmJudge::new(
        "general_llm_arbiter",
        "openrouter",
        vec![llm_client.clone()],
        root.join("prompts"),
        false,
        16_384,
        false,
        0.85,
        0.40,
    )
    .expect("create general judge");

    let strata = Arc::new(ScriptedLlmClient::ok(
        "qwen3.8-flash-next-gyro-m",
        r#"{"noul":0.50,"score":3.0,"choice":"probe_again","next_probe_hint":"unused","reason":"unused"}"#,
    ));
    let local = LocalJudge::open_ai_compat(
        "local_strata_fallback",
        "strata",
        strata.clone(),
        root.join("prompts"),
        32_768,
        0.85,
        0.40,
    );

    let router = CompositeJudgeRouter::new(true, 0.85, 0.40)
        .add_backend(Box::new(jev))
        .add_backend(Box::new(general))
        .add_backend(Box::new(local));

    let req = JudgeRequest {
        hypothesis: "Blind SQLi differential".to_string(),
        success_criteria: "Differential SQL error".to_string(),
        evidence_path: "artifacts/run_5/sqli.json".to_string(),
        http_diff: None,
        command_evidence: None,
    };

    let outcome = router.evaluate_detailed(req).await.expect("evaluate router");
    assert_eq!(outcome.primary_backend, "general_llm_arbiter");
    assert_eq!(outcome.fallbacks.len(), 1);
    assert_eq!(outcome.fallbacks[0].backend, "typesafe_jev_online");
    assert_eq!(llm_client.call_count(), 1);
    assert_eq!(strata.call_count(), 0);

    match outcome.verdict {
        Verdict::Confirmed {
            source: JudgeSource::OnlineGeneralLlm { provider, model },
            summary,
            ..
        } => {
            assert_eq!(provider, "openrouter");
            assert_eq!(model, "deepseek-r1");
            assert!(summary.contains(r"\w+\|sql\{err\}"));
        }
        other => panic!("expected Confirmed from OnlineGeneralLlm, got {other:?}"),
    }
}

#[tokio::test]
async fn composite_router_falls_back_to_local_and_skips_online_when_offline() {
    let root = repo_root();
    let jev_err = spawn_systemone_mock(502, "bad gateway".to_string()).await;
    let jev = TypeSafeJevJudge::with_model(
        "typesafe_jev_online",
        jev_err,
        "jev-latest",
        "test-key",
        true,
        0.85,
        0.40,
        5,
    )
    .expect("create jev");

    let cloud_429 = Arc::new(ScriptedLlmClient::err("gpt-5", 429));
    let general = OnlineGeneralLlmJudge::new(
        "general_llm_arbiter",
        "openai",
        vec![cloud_429.clone()],
        root.join("prompts"),
        false,
        16_384,
        false,
        0.85,
        0.40,
    )
    .expect("create general judge");

    let strata = Arc::new(ScriptedLlmClient::ok(
        "qwen3.8-flash-next-gyro-m",
        r#"{"noul":0.89,"score":6.0,"choice":"confirm","next_probe_hint":"","reason":"Local Strata verified differential artifact"}"#,
    ));
    let local = LocalJudge::open_ai_compat(
        "local_strata_fallback",
        "strata",
        strata.clone(),
        root.join("prompts"),
        32_768,
        0.85,
        0.40,
    );

    // 1. Online mode where both online judges fail -> falls back to local Strata.
    let router_online = CompositeJudgeRouter::new(true, 0.85, 0.40)
        .add_backend(Box::new(jev))
        .add_backend(Box::new(general))
        .add_backend(Box::new(local));

    let req = JudgeRequest {
        hypothesis: "Path traversal".to_string(),
        success_criteria: "/etc/passwd leak".to_string(),
        evidence_path: "artifacts/run_5/lfi.log".to_string(),
        http_diff: None,
        command_evidence: None,
    };

    let out1 = router_online
        .evaluate_detailed(req.clone())
        .await
        .expect("fallback to local");
    assert_eq!(out1.primary_backend, "local_strata_fallback");
    assert_eq!(out1.fallbacks.len(), 2);
    assert_eq!(cloud_429.call_count(), 1);
    assert_eq!(strata.call_count(), 1);
    assert!(matches!(
        out1.verdict,
        Verdict::Confirmed {
            source: JudgeSource::LocalModel { .. },
            ..
        }
    ));

    // 2. Offline mode: online judges are skipped outright (zero cloud calls).
    let cloud_unused = Arc::new(ScriptedLlmClient::ok(
        "claude-sonnet",
        r#"{"noul":0.99,"score":9,"choice":"confirm","reason":"unused"}"#,
    ));
    let general_offline_skip = OnlineGeneralLlmJudge::new(
        "general_llm_arbiter",
        "anthropic",
        vec![cloud_unused.clone()],
        root.join("prompts"),
        false,
        16_384,
        false,
        0.85,
        0.40,
    )
    .expect("create general judge");
    let strata2 = Arc::new(ScriptedLlmClient::ok(
        "qwen3.8-flash-next-gyro-m",
        r#"{"noul":0.88,"score":5.0,"choice":"confirm","next_probe_hint":"","reason":"Offline local confirmed"}"#,
    ));
    let local2 = LocalJudge::open_ai_compat(
        "local_strata_fallback",
        "strata",
        strata2.clone(),
        root.join("prompts"),
        32_768,
        0.85,
        0.40,
    );

    let router_offline = CompositeJudgeRouter::new(true, 0.85, 0.40)
        .with_offline_mode(true)
        .add_backend(Box::new(general_offline_skip))
        .add_backend(Box::new(local2));
    let out2 = router_offline
        .evaluate_detailed(req)
        .await
        .expect("offline evaluate");
    assert_eq!(out2.primary_backend, "local_strata_fallback");
    assert!(out2.fallbacks.is_empty());
    assert_eq!(cloud_unused.call_count(), 0);
    assert_eq!(strata2.call_count(), 1);
}

#[tokio::test]
async fn online_general_llm_cross_vote_2_of_3_and_split() {
    let root = repo_root();
    let req = JudgeRequest {
        hypothesis: "SSRF on /fetch".to_string(),
        success_criteria: "Internal metadata leaked".to_string(),
        evidence_path: "artifacts/run_5/ssrf.log".to_string(),
        http_diff: None,
        command_evidence: None,
    };

    // 2 confirm + 1 reject -> Confirmed via 2-of-3 majority.
    let v1 = Arc::new(ScriptedLlmClient::ok(
        "claude-sonnet",
        r#"{"noul":0.92,"score":8.0,"choice":"confirm","next_probe_hint":"","reason":"OOB DNS hit matched"}"#,
    ));
    let v2 = Arc::new(ScriptedLlmClient::ok(
        "gpt-5",
        r#"{"noul":0.88,"score":8.0,"choice":"confirm","next_probe_hint":"","reason":"Metadata body verified"}"#,
    ));
    let v3 = Arc::new(ScriptedLlmClient::ok(
        "gemini-pro",
        r#"{"noul":0.30,"score":2.0,"choice":"reject","next_probe_hint":"","reason":"Insufficient diff"}"#,
    ));

    let judge_majority = OnlineGeneralLlmJudge::new(
        "cross_vote_judge",
        "multi",
        vec![v1, v2, v3],
        root.join("prompts"),
        false,
        16_384,
        true,
        0.85,
        0.40,
    )
    .expect("create cross-vote judge");
    let majority_verdict = judge_majority
        .evaluate(req.clone())
        .await
        .expect("evaluate majority");
    assert!(majority_verdict.is_confirmed());

    // 1 confirm + 1 reject + 1 probe_again -> split -> downgraded to NeedsVerify.
    let s1 = Arc::new(ScriptedLlmClient::ok(
        "m1",
        r#"{"noul":0.92,"score":8.0,"choice":"confirm","next_probe_hint":"","reason":"Looks valid"}"#,
    ));
    let s2 = Arc::new(ScriptedLlmClient::ok(
        "m2",
        r#"{"noul":0.25,"score":1.0,"choice":"reject","next_probe_hint":"","reason":"Looks like noise"}"#,
    ));
    let s3 = Arc::new(ScriptedLlmClient::ok(
        "m3",
        r#"{"noul":0.60,"score":5.0,"choice":"probe_again","next_probe_hint":"Test unique OOB nonce","reason":"Ambiguous"}"#,
    ));
    let judge_split = OnlineGeneralLlmJudge::new(
        "cross_vote_split",
        "multi",
        vec![s1, s2, s3],
        root.join("prompts"),
        false,
        16_384,
        true,
        0.85,
        0.40,
    )
    .expect("create split cross-vote judge");
    let split_verdict = judge_split.evaluate(req).await.expect("evaluate split");
    assert!(matches!(split_verdict, Verdict::NeedsVerify { .. }));
}

#[tokio::test]
async fn high_severity_double_sign_requires_two_confirmations() {
    let root = repo_root();
    let jev_ok_url = spawn_systemone_mock(
        200,
        json!({
            "model": "jev-latest",
            "answers": {
                "is_valid": { "type": "noul", "noul": 0.95 },
                "severity_score": { "type": "score", "score": 3.8 },
                "next_action": { "type": "choice", "choice": "confirm" }
            }
        })
        .to_string(),
    )
    .await;

    let req = JudgeRequest {
        hypothesis: "Unauthenticated RCE".to_string(),
        success_criteria: "uid=0 output".to_string(),
        evidence_path: "artifacts/run_5/rce.log".to_string(),
        http_diff: None,
        command_evidence: None,
    };

    // Case 1: Both TypeSafe Jev (score 9.5 >= 7.0) and OnlineGeneralLlm confirm -> double-signed Confirmed.
    let jev1 = TypeSafeJevJudge::with_model(
        "typesafe_jev_online",
        jev_ok_url.clone(),
        "jev-latest",
        "key",
        true,
        0.85,
        0.40,
        5,
    )
    .unwrap();
    let cosigner_ok = OnlineGeneralLlmJudge::new(
        "general_llm_arbiter",
        "openai",
        vec![Arc::new(ScriptedLlmClient::ok(
            "gpt-5",
            r#"{"noul":0.91,"score":9.0,"choice":"confirm","next_probe_hint":"","reason":"Independent RCE proof verified"}"#,
        ))],
        root.join("prompts"),
        false,
        16_384,
        false,
        0.85,
        0.40,
    )
    .unwrap();

    let router_agree = CompositeJudgeRouter::new(true, 0.85, 0.40)
        .with_double_sign(true, 7.0)
        .add_backend(Box::new(jev1))
        .add_backend(Box::new(cosigner_ok));
    let out_agree = router_agree
        .evaluate_detailed(req.clone())
        .await
        .expect("double-sign agree");
    assert!(out_agree.double_signed);
    assert_eq!(out_agree.cosigner_backend.as_deref(), Some("general_llm_arbiter"));
    assert!(out_agree.verdict.is_confirmed());

    // Case 2: TypeSafe Jev confirms high-severity, but cosigner rejects -> downgraded to NeedsVerify!
    let jev2 = TypeSafeJevJudge::with_model(
        "typesafe_jev_online",
        jev_ok_url,
        "jev-latest",
        "key",
        true,
        0.85,
        0.40,
        5,
    )
    .unwrap();
    let cosigner_reject = OnlineGeneralLlmJudge::new(
        "general_llm_arbiter",
        "openai",
        vec![Arc::new(ScriptedLlmClient::ok(
            "gpt-5",
            r#"{"noul":0.20,"score":1.0,"choice":"reject","next_probe_hint":"","reason":"Output matches honeypot banner"}"#,
        ))],
        root.join("prompts"),
        false,
        16_384,
        false,
        0.85,
        0.40,
    )
    .unwrap();

    let router_disagree = CompositeJudgeRouter::new(true, 0.85, 0.40)
        .with_double_sign(true, 7.0)
        .add_backend(Box::new(jev2))
        .add_backend(Box::new(cosigner_reject));
    let out_disagree = router_disagree
        .evaluate_detailed(req)
        .await
        .expect("double-sign disagree");
    assert!(!out_disagree.double_signed);
    assert!(matches!(out_disagree.verdict, Verdict::NeedsVerify { .. }));
}
