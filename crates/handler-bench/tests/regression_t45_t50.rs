use handler_brain::{
    generate_human_readable_memory_title, should_skip_empty_session_report, MemoryKind,
    MemoryScope, SessionReportInput, SharedMemoryEngine, SharedMemoryWriteRequest,
};
use handler_core::{ChatAttachmentItem, CtfLedger, GlobalConfig, ProjectMode, Workspace};
use handler_execd::{ExecdClient, ExecdDaemon, ExecdRequest};
use handler_runner::{EphemeralAskpass, SshAuthMethod, SshConnectionSpec};
use handler_runtime::{normalize_runtime_tool_name, HandlerRuntime};
use serde_json::json;
use std::fs;
use std::path::Path;
use std::time::Instant;
use tempfile::tempdir;

#[test]
fn t45_ctf_strict_one_challenge_one_folder_and_board_isolation() {
    let tmp = tempdir().unwrap();
    let ws = Workspace::init_with_mode(tmp.path(), "ctf-match", None, None, ProjectMode::Ctf)
        .unwrap();

    ws.register_local_topic("run_web01", "web login challenge")
        .unwrap();
    ws.register_local_topic("run_pwn01", "pwn stack challenge")
        .unwrap();

    let web_work = ws.ensure_task_work_dir("run_web01").unwrap();
    let pwn_work = ws.ensure_task_work_dir("run_pwn01").unwrap();
    let web_art = ws.run_artifacts_dir("run_web01");
    let pwn_art = ws.run_artifacts_dir("run_pwn01");

    assert!(web_work.ends_with("challenges/web/run_web01/work") || web_work.ends_with(r"challenges\web\run_web01\work"));
    assert!(pwn_work.ends_with("challenges/pwn/run_pwn01/work") || pwn_work.ends_with(r"challenges\pwn\run_pwn01\work"));
    assert!(web_art.ends_with("challenges/web/run_web01/artifacts") || web_art.ends_with(r"challenges\web\run_web01\artifacts"));
    assert_ne!(web_art, pwn_art);

    // Cross-challenge read MUST be rejected
    fs::write(web_work.join("secret.txt"), "web_only").unwrap();
    assert!(ws.topic_file("run_pwn01", &web_work.join("secret.txt")).is_err());

    // Attachment binding copies into challenge-local attachments/
    fs::create_dir_all(ws.uploads_dir()).unwrap();
    fs::write(ws.uploads_dir().join("bin.elf"), b"ELF").unwrap();
    let mut atts = [ChatAttachmentItem {
        path: "attachments/bin.elf".into(),
        name: "bin.elf".into(),
        sha256: String::new(),
        file_type: "binary".into(),
        size_bytes: 3,
        pages: None,
        char_count: None,
        preview: None,
        status: "ready".into(),
    }];
    ws.bind_local_attachments("run_pwn01", &mut atts).unwrap();
    assert!(atts[0].path.contains("challenges/pwn/run_pwn01/attachments/bin.elf"));

    // Real-data CTF board shows both challenges distinctly
    let snap = CtfLedger::read_board_snapshot(ws.root()).unwrap();
    assert_eq!(snap.recorded_count, 2);
    assert_eq!(snap.solved_count, 0);
    assert!(snap.challenges.iter().any(|c| c.category == "web" && c.run_id.as_deref() == Some("run_web01")));
    assert!(snap.challenges.iter().any(|c| c.category == "pwn" && c.run_id.as_deref() == Some("run_pwn01")));
}

#[test]
fn t46_memory_preserves_flag_hex_isolates_projects_and_gates_empty_interrupts() {
    // 1. Flag hex body MUST NOT be stripped into empty `flag{}`
    let title = generate_human_readable_memory_title(
        "challenge-alpha",
        "已核验战果: flag{a3f9c2e81234abcd}",
        Some("已核验战果: flag{a3f9c2e81234abcd}"),
    );
    assert!(
        title.contains("flag{a3f9c2e81234abcd}"),
        "flag body should be preserved intact, got: {title}"
    );
    assert!(!title.contains("flag{}"));

    // 2. Two projects writing identical titles MUST NOT overwrite each other
    let tmp = tempdir().unwrap();
    let engine = SharedMemoryEngine::open(
        tmp.path().join("notes"),
        tmp.path().join("shared_memory.db"),
    )
    .unwrap();
    let r1 = engine
        .write(SharedMemoryWriteRequest {
            scope: MemoryScope::Project,
            project_id: Some("proj-alpha".into()),
            agent_id: None,
            kind: MemoryKind::Reference,
            slug: None,
            title: "Nginx 配置核查".into(),
            body: "**核心结论:** Alpha 结论\n\n**关键发现与证据:**\n- A\n\n**How to apply:** A".into(),
            tags: vec!["nginx".into()],
            verdict: None,
            evidence_path: None,
            human_confirmed: true,
            pinned: false,
            strict_gate: false,
        })
        .unwrap();
    let r2 = engine
        .write(SharedMemoryWriteRequest {
            scope: MemoryScope::Project,
            project_id: Some("proj-beta".into()),
            agent_id: None,
            kind: MemoryKind::Reference,
            slug: None,
            title: "Nginx 配置核查".into(),
            body: "**核心结论:** Beta 结论\n\n**关键发现与证据:**\n- B\n\n**How to apply:** B".into(),
            tags: vec!["nginx".into()],
            verdict: None,
            evidence_path: None,
            human_confirmed: true,
            pinned: false,
            strict_gate: false,
        })
        .unwrap();
    assert_ne!(r1.slug, r2.slug);
    assert_eq!(
        engine.list_recent(Some(MemoryScope::Project), Some("proj-alpha"), 10).unwrap().len(),
        1
    );
    assert_eq!(
        engine.list_recent(Some(MemoryScope::Project), Some("proj-beta"), 10).unwrap().len(),
        1
    );

    // 3. Interrupted run with only the raw target URL in touched_assets MUST be skipped
    let empty_interrupt = SessionReportInput {
        scope: Some(MemoryScope::Project),
        project_id: "proj-alpha".into(),
        workspace_root: tmp.path().to_path_buf(),
        run_id: "run_001".into(),
        business_name: "Demo".into(),
        target: "https://demo.ctf.example".into(),
        raw_title: "https://demo.ctf.example".into(),
        touched_assets: vec!["https://demo.ctf.example".into()],
        jev_findings_count: 0,
        jev_summary: String::new(),
        actionable_lessons: Vec::new(),
        open_leads: String::new(),
        how_to_apply: String::new(),
        user_interrupted: true,
    };
    assert!(should_skip_empty_session_report(&empty_interrupt));
}

#[test]
fn t47_ssh_password_redaction_and_ephemeral_askpass_cleanup() {
    let spec = SshConnectionSpec {
        id: "ssh_lab".into(),
        alias: "lab".into(),
        username: "kali".into(),
        host: "10.0.0.2".into(),
        port: 22,
        auth_method: SshAuthMethod::Password,
        key_file: None,
        password: Some("SuperSecretP@ssw0rd!".into()),
    };
    let dbg = format!("{spec:?}");
    assert!(!dbg.contains("SuperSecretP@ssw0rd!"));
    assert!(dbg.contains("[REDACTED]"));
    assert_eq!(SshAuthMethod::parse("password"), SshAuthMethod::Password);
    assert_eq!(SshAuthMethod::parse("private_key"), SshAuthMethod::PrivateKey);
    assert_eq!(SshAuthMethod::parse("agent"), SshAuthMethod::Agent);

    let script_path = {
        let guard = EphemeralAskpass::create().unwrap();
        assert!(guard.script_path.is_file());
        let body = fs::read_to_string(&guard.script_path).unwrap();
        assert!(body.contains("HANDLER_SSH_ASKPASS_SECRET"));
        guard.script_path.clone()
    };
    assert!(
        !script_path.exists(),
        "ephemeral askpass helper must be deleted immediately on Drop"
    );
}

#[tokio::test]
async fn t48_t49_cli_desktop_tool_parity_zero_ms_cache_and_warm_execd() {
    assert_eq!(normalize_runtime_tool_name("Bash"), "run_shell");
    assert_eq!(normalize_runtime_tool_name("bash"), "run_shell");
    assert_eq!(normalize_runtime_tool_name("powershell"), "run_shell");
    assert_eq!(normalize_runtime_tool_name("lookup_kb"), "kb_search");

    let tmp = tempdir().unwrap();
    let ws = Workspace::init_with_mode(tmp.path(), "parity", None, None, ProjectMode::Pentest)
        .unwrap();
    let rt = HandlerRuntime::open(
        GlobalConfig::load_or_default(&tmp.path().join("handler.toml")),
        ws,
        Some(tmp.path().join("skills")),
        Some(tmp.path().join("kb")),
    )
    .unwrap();
    let thread = rt.start_thread("127.0.0.1", "parity check").unwrap();
    let sample = rt.workspace.root().join("hello.txt");
    fs::write(&sample, "handler-parity-ok").unwrap();

    // First Read misses cache; second Read hits in 0ms
    let (out1, hit1) = rt
        .execute_tool_unified(&thread.thread_id, "Read", json!({"path": "hello.txt"}), "scope-a")
        .await
        .unwrap();
    assert!(!hit1);
    assert_eq!(out1, "handler-parity-ok");

    let t0 = Instant::now();
    let (out2, hit2) = rt
        .execute_tool_unified(&thread.thread_id, "Read", json!({"path": "hello.txt"}), "scope-a")
        .await
        .unwrap();
    assert!(hit2);
    assert_eq!(out2, "handler-parity-ok");
    assert!(t0.elapsed().as_millis() < 5, "cache hit must be sub-5ms");

    // Write invalidates epoch so updated content is read fresh
    let _ = rt
        .execute_tool_unified(
            &thread.thread_id,
            "Write",
            json!({"path": "hello.txt", "content": "updated"}),
            "scope-a",
        )
        .await
        .unwrap();
    let (out3, hit3) = rt
        .execute_tool_unified(&thread.thread_id, "Read", json!({"path": "hello.txt"}), "scope-a")
        .await
        .unwrap();
    assert!(!hit3);
    assert_eq!(out3, "updated");

    // Warm ExecdClient executes rapidly on local shell
    let daemon = ExecdDaemon::new();
    let client = ExecdClient::in_process(daemon);
    let _ = client
        .execute(ExecdRequest::shell("echo warmup", Some(Path::new(tmp.path()))))
        .await
        .unwrap();
    let warm_start = Instant::now();
    let resp = client
        .execute(ExecdRequest::shell("echo warm_ok", Some(Path::new(tmp.path()))))
        .await
        .unwrap();
    let warm_ms = warm_start.elapsed().as_millis();
    assert!(resp.output.contains("warm_ok"));
    assert!(
        warm_ms < 2000,
        "warm execd worker should respond quickly, got {warm_ms}ms"
    );
}
