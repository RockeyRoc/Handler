use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use handler_core::{RunMode, RunRecord, Workspace};
use handler_judge::{DualCoreJudge, OfflineLocalJudge};
use handler_llm::OpenAiCompatClient;
use handler_store::{GraphEvent, GraphStore};
use handler_swarm::{
    now_epoch_ms, run_host_pty, run_wsl_tmux, AgentAdapter, CliAgentKind, CyberStrikeAdapter,
    ExecEnv, NativeStrataAdapter, PtyCliAdapter, PtyCommandSpec, SwarmScheduler,
    SwarmSchedulerConfig, SwarmTask, WatchdogConfig, WorkerHeartbeat, WorkerLifecycleState,
    WorkerOutputChunk, WslTmuxCommandSpec,
};
use serde_json::json;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch, Mutex};
use tokio_util::sync::CancellationToken;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root should resolve")
}

async fn spawn_mock_strata(status: u16, reply_body: String) -> String {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock strata");
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let reply = reply_body.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf).await;
                let (http_status, status_text, body) = if status == 200 {
                    (
                        200,
                        "OK",
                        json!({
                            "id": "chatcmpl-swarm",
                            "model": "qwen3.8-flash-next-gyro-m",
                            "choices": [{
                                "index": 0,
                                "message": { "role": "assistant", "content": reply },
                                "finish_reason": "stop"
                            }]
                        })
                        .to_string(),
                    )
                } else {
                    (status, "Error", reply)
                };
                let resp = format!(
                    "HTTP/1.1 {http_status} {status_text}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });

    format!("http://{addr}/v1")
}

fn initial_heartbeat(worker_id: &str, adapter: &str, exec_env: ExecEnv) -> WorkerHeartbeat {
    let now = now_epoch_ms();
    WorkerHeartbeat {
        worker_id: worker_id.to_string(),
        adapter: adapter.to_string(),
        exec_env,
        state: WorkerLifecycleState::Starting,
        pid: None,
        tmux_session: None,
        estimated_tokens: 0,
        max_ctx: 16_384,
        restart_count: 0,
        handoff_count: 0,
        last_output_at_ms: now,
        last_beat_at_ms: now,
    }
}

fn kill_os_process(pid: u32) {
    #[cfg(windows)]
    {
        let status = std::process::Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .status()
            .expect("invoke taskkill");
        assert!(status.success(), "taskkill failed for pid {pid}");
    }
    #[cfg(not(windows))]
    {
        let status = std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .status()
            .expect("invoke kill -9");
        assert!(status.success(), "kill -9 failed for pid {pid}");
    }
}

fn write_crash_recovery_script(scratch: &Path) -> (String, Vec<String>) {
    #[cfg(windows)]
    {
        let script = scratch.join("host_worker.bat");
        let content = "@echo off\r\n\
            if exist \"%~dp0attempt1.marker\" (\r\n\
                echo HOST_CLI_RECOVERED flag{host_cli_recovered_ok}\r\n\
                exit /b 0\r\n\
            )\r\n\
            echo started > \"%~dp0attempt1.marker\"\r\n\
            echo HOST_CLI_STARTED\r\n\
            ping -n 30 127.0.0.1 >nul\r\n\
            exit /b 0\r\n";
        fs::write(&script, content).expect("write host_worker.bat");
        (script.display().to_string(), vec!["{prompt_file}".to_string()])
    }
    #[cfg(not(windows))]
    {
        let script = scratch.join("host_worker.sh");
        let content = "#!/usr/bin/env bash\n\
            DIR=$(dirname \"$0\")\n\
            if [ -f \"$DIR/attempt1.marker\" ]; then\n\
                echo 'HOST_CLI_RECOVERED flag{host_cli_recovered_ok}'\n\
                exit 0\n\
            fi\n\
            echo started > \"$DIR/attempt1.marker\"\n\
            echo HOST_CLI_STARTED\n\
            sleep 30\n";
        fs::write(&script, content).expect("write host_worker.sh");
        ("bash".to_string(), vec![script.display().to_string(), "{prompt_file}".to_string()])
    }
}

fn write_handoff_script(scratch: &Path) -> (String, Vec<String>) {
    #[cfg(windows)]
    {
        let script = scratch.join("handoff_worker.bat");
        let content = "@echo off\r\n\
            findstr /C:\"WATCHDOG HANDOFF CONTEXT\" \"%~1\" >nul 2>&1\r\n\
            if %errorlevel%==0 (\r\n\
                echo HANDOFF_SUCCESS flag{watchdog_handoff_ok}\r\n\
                exit /b 0\r\n\
            )\r\n\
            for /L %%i in (1,1,30) do echo CONTEXT_PRESSURE_PAYLOAD_LINE_%%i_OVERFLOWING_BUDGET\r\n\
            ping -n 20 127.0.0.1 >nul\r\n\
            exit /b 0\r\n";
        fs::write(&script, content).expect("write handoff_worker.bat");
        (script.display().to_string(), vec!["{prompt_file}".to_string()])
    }
    #[cfg(not(windows))]
    {
        let script = scratch.join("handoff_worker.sh");
        let content = "#!/usr/bin/env bash\n\
            if grep -q \"WATCHDOG HANDOFF CONTEXT\" \"$1\"; then\n\
                echo 'HANDOFF_SUCCESS flag{watchdog_handoff_ok}'\n\
                exit 0\n\
            fi\n\
            for i in $(seq 1 30); do echo \"CONTEXT_PRESSURE_PAYLOAD_LINE_${i}_OVERFLOWING_BUDGET\"; done\n\
            sleep 20\n";
        fs::write(&script, content).expect("write handoff_worker.sh");
        ("bash".to_string(), vec![script.display().to_string(), "{prompt_file}".to_string()])
    }
}

fn write_sleep_script(scratch: &Path) -> (String, Vec<String>) {
    #[cfg(windows)]
    {
        let script = scratch.join("sleep_worker.bat");
        fs::write(&script, "@echo off\r\necho SLEEPING\r\nping -n 30 127.0.0.1 >nul\r\n")
            .expect("write sleep_worker.bat");
        (script.display().to_string(), Vec::new())
    }
    #[cfg(not(windows))]
    {
        let script = scratch.join("sleep_worker.sh");
        fs::write(&script, "#!/usr/bin/env bash\necho SLEEPING\nsleep 30\n")
            .expect("write sleep_worker.sh");
        ("bash".to_string(), vec![script.display().to_string()])
    }
}

#[tokio::test]
async fn dual_channel_host_conpty_and_wsl_tmux_execute_real_processes() {
    let temp = TempDir::new().expect("temp dir");
    let ws = Workspace::init(temp.path(), "swarm-channels").expect("init ws");

    // 1. Channel A: Host PTY (Windows ConPTY / Linux PTY)
    let (hb_tx, _hb_rx) = watch::channel(initial_heartbeat("w_pty", "test_pty", ExecEnv::Host));
    let (out_tx, mut out_rx) = mpsc::channel::<WorkerOutputChunk>(64);
    let cancel = CancellationToken::new();

    #[cfg(windows)]
    let pty_spec = PtyCommandSpec {
        program: "cmd.exe".to_string(),
        args: vec!["/c".to_string(), "echo CONPTY_STREAM_OK".to_string()],
        cwd: ws.scratch_dir(),
        timeout_secs: 15,
        ..PtyCommandSpec::default()
    };
    #[cfg(not(windows))]
    let pty_spec = PtyCommandSpec {
        program: "sh".to_string(),
        args: vec!["-c".to_string(), "echo CONPTY_STREAM_OK".to_string()],
        cwd: ws.scratch_dir(),
        timeout_secs: 15,
        ..PtyCommandSpec::default()
    };

    let pty_res = run_host_pty(
        pty_spec,
        "w_pty".to_string(),
        "t_pty".to_string(),
        cancel.clone(),
        out_tx,
        hb_tx,
    )
    .await
    .expect("run host pty");
    assert_eq!(pty_res.exit_code, Some(0));
    assert!(!pty_res.timed_out);
    assert!(pty_res.pid.is_some());
    assert!(pty_res.output.contains("CONPTY_STREAM_OK"));
    assert!(out_rx.try_recv().is_ok());

    // 2. Channel B: WSL2 Kali tmux (or Linux tmux)
    let (hb_tx2, hb_rx2) =
        watch::channel(initial_heartbeat("w_tmux", "test_tmux", ExecEnv::WslKali));
    let (out_tx2, mut out_rx2) = mpsc::channel::<WorkerOutputChunk>(64);

    let tmux_res = run_wsl_tmux(
        WslTmuxCommandSpec {
            distro: "kali-linux".to_string(),
            command: "echo TMUX_KALI_STREAM_OK && uname -s".to_string(),
            scratch_dir: ws.scratch_dir(),
            env: HashMap::new(),
            proxy_inherit: false,
            timeout_secs: 20,
        },
        "w_tmux".to_string(),
        "t_tmux".to_string(),
        cancel,
        out_tx2,
        hb_tx2,
    )
    .await
    .expect("run wsl tmux");

    assert_eq!(tmux_res.exit_code, Some(0));
    assert!(!tmux_res.timed_out);
    assert!(!tmux_res.crashed_without_exit_marker);
    assert!(tmux_res.pane_pid.is_some());
    assert!(tmux_res.output.contains("TMUX_KALI_STREAM_OK"));
    assert!(tmux_res.output.contains("Linux"));
    assert!(hb_rx2.borrow().tmux_session.is_some());
    assert!(out_rx2.try_recv().is_ok());
}

#[tokio::test]
async fn phase6_acceptance_three_concurrent_experts_kill_one_watchdog_recovers_within_5s() {
    let root = repo_root();
    let temp = TempDir::new().expect("temp dir");
    let ws = Workspace::init(temp.path(), "swarm-acceptance").expect("init ws");

    let mut raw_store = GraphStore::open(&ws.graph_db_path()).expect("open sqlite store");
    let mut graph_rx = raw_store.enable_event_stream(256);
    let store = Arc::new(Mutex::new(raw_store));

    // Expert 1: WSL2 Kali tmux CyberStrike
    let cyberstrike = Arc::new(
        CyberStrikeAdapter::new(
            "cyberstrike_kali",
            ExecEnv::WslKali,
            "kali-linux",
            false,
            200_000,
            vec!["web".to_string()],
        )
        .unwrap()
        .with_wsl_command("echo CYBERSTRIKE_CONFIRMED flag{cyberstrike_kali_ok}"),
    );

    // Expert 2: Local Strata NativeStrataAdapter
    let strata_url = spawn_mock_strata(200, "STRATA_CONFIRMED flag{strata_local_ok}".to_string()).await;
    let strata_client = Arc::new(
        OpenAiCompatClient::new(&strata_url, "local-no-key", "qwen3.8-flash-next-gyro-m", 262_144, 15)
            .unwrap(),
    );
    let strata_adapter = Arc::new(NativeStrataAdapter::new(
        "strata_local",
        strata_client.clone(),
        262_144,
        vec!["recon".to_string()],
    ));

    // Expert 3: Host ConPTY external CLI (sleeps on attempt 1, recovers with flag on attempt 2)
    let (host_prog, host_args) = write_crash_recovery_script(&ws.scratch_dir());
    let host_cli = Arc::new(
        PtyCliAdapter::custom(
            "host_external_cli",
            CliAgentKind::ClaudeCode,
            ExecEnv::Host,
            host_prog,
            host_args,
            None,
            "kali-linux",
            false,
            200_000,
            vec!["code_audit".to_string()],
        )
        .unwrap(),
    );

    let mut groups: HashMap<String, Vec<Arc<dyn AgentAdapter>>> = HashMap::new();
    groups.insert("kali_group".to_string(), vec![cyberstrike]);
    groups.insert("strata_group".to_string(), vec![strata_adapter]);
    groups.insert("host_group".to_string(), vec![host_cli]);

    let judge = Arc::new(DualCoreJudge::new(
        true,
        Box::new(OfflineLocalJudge::new(
            (*strata_client).clone(),
            root.join("prompts"),
            0.85,
            0.40,
        )),
    ));

    let scheduler = Arc::new(SwarmScheduler::new(
        groups,
        judge,
        SwarmSchedulerConfig {
            max_concurrency: 3,
            max_inline_bytes: 4096,
            watchdog: WatchdogConfig {
                max_restarts: 2,
                restart_backoff_ms: 100,
                heartbeat_poll_ms: 60,
                ..WatchdogConfig::default()
            },
            early_wrap_up_on_confirmed: false,
        },
    ));

    let run = RunRecord::new(
        "http://127.0.0.1:8080",
        "Concurrent 3-expert swarm + crash recovery",
        RunMode::ClusterSrc,
        "swarm:phase6",
    );
    let run_id = run.id.clone();

    let tasks = vec![
        SwarmTask::new(
            &run_id,
            "kali_group",
            "WSL2 Kali CyberStrike probe",
            "CyberStrike finds flag in Kali",
            "Run web probe",
            "flag{cyberstrike_kali_ok}",
        )
        .with_id("t_kali")
        .with_timeout_secs(25),
        SwarmTask::new(
            &run_id,
            "strata_group",
            "Local Strata triage",
            "Strata finds local flag",
            "Analyze recon surface",
            "flag{strata_local_ok}",
        )
        .with_id("t_strata")
        .with_timeout_secs(20),
        SwarmTask::new(
            &run_id,
            "host_group",
            "Host ConPTY CLI audit",
            "Host CLI extracts flag",
            "Audit codebase",
            "flag{host_cli_recovered_ok}",
        )
        .with_id("t_host")
        .with_timeout_secs(30),
    ];

    let sched_bg = Arc::clone(&scheduler);
    let store_bg = Arc::clone(&store);
    let run_handle = tokio::spawn(async move {
        sched_bg.run_tasks(&ws, store_bg, run, tasks).await
    });

    // Wait until host_external_cli has a live OS PID and attempt1.marker exists, then KILL IT!
    let heartbeats = scheduler.live_heartbeats();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut killed_pid: Option<u32> = None;

    while Instant::now() < deadline {
        if let Some(entry) = heartbeats
            .iter()
            .find(|e| e.value().adapter == "host_external_cli" && e.value().pid.is_some())
        {
            let pid = entry.value().pid.unwrap();
            let marker_exists = temp
                .path()
                .join("swarm-acceptance/scratch/attempt1.marker")
                .is_file();
            if marker_exists {
                kill_os_process(pid);
                killed_pid = Some(pid);
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        killed_pid.is_some(),
        "host_external_cli did not publish live PID and marker in time"
    );

    let report = run_handle
        .await
        .expect("scheduler join")
        .expect("swarm run should succeed");

    assert_eq!(report.tasks_total, 3);
    assert_eq!(report.tasks_succeeded, 3);
    assert_eq!(report.confirmed_count, 3);
    assert!(report.total_restarts >= 1);

    let host_report = report
        .task_results
        .iter()
        .find(|r| r.task_id == "t_host")
        .expect("host task report");
    assert_eq!(host_report.restarts, 1);
    assert!(
        !host_report.recovery_latencies_ms.is_empty()
            && host_report.recovery_latencies_ms[0] < 5000,
        "Watchdog recovery exceeded 5000ms: {:?}",
        host_report.recovery_latencies_ms
    );

    // Verify all 3 experts persisted Confirmed verdicts into the same SQLite GraphStore with real files.
    let graph = store.lock().await.load_graph(&run_id).expect("load graph");
    assert_eq!(graph.confirmed_nodes().len(), 3);
    for node in graph.confirmed_nodes() {
        let ev = node.evidence_path.as_deref().unwrap();
        assert!(PathBuf::from(ev).is_file(), "missing evidence: {ev}");
    }

    // Verify live GraphEvent stream observed RunCreated + NodeInserted + RunStatusUpdated.
    let mut saw_run_created = false;
    let mut node_events = 0usize;
    let mut saw_completed = false;
    while let Ok(ev) = graph_rx.try_recv() {
        match ev {
            GraphEvent::RunCreated { .. } => saw_run_created = true,
            GraphEvent::NodeInserted { .. } => node_events += 1,
            GraphEvent::RunStatusUpdated { .. } => saw_completed = true,
            _ => {}
        }
    }
    assert!(saw_run_created);
    assert!(node_events >= 12); // 3 tasks * (Hypothesis + MicroTask + Action + Evidence + Verdict) = 15
    assert!(saw_completed);
}

#[tokio::test]
async fn watchdog_context_saturation_triggers_handoff_and_restarts_clean_worker() {
    let root = repo_root();
    let temp = TempDir::new().expect("temp dir");
    let ws = Workspace::init(temp.path(), "swarm-handoff").expect("init ws");
    let store = Arc::new(Mutex::new(
        GraphStore::open(&ws.graph_db_path()).expect("open db"),
    ));

    let (prog, args) = write_handoff_script(&ws.scratch_dir());
    // Low max_ctx (120) so 30 output lines immediately exceed 85% saturation threshold.
    let adapter = Arc::new(
        PtyCliAdapter::custom(
            "ctx_cli",
            CliAgentKind::Codex,
            ExecEnv::Host,
            prog,
            args,
            None,
            "kali-linux",
            false,
            120,
            vec!["pwn".to_string()],
        )
        .unwrap(),
    );

    let mut groups: HashMap<String, Vec<Arc<dyn AgentAdapter>>> = HashMap::new();
    groups.insert("ctx_group".to_string(), vec![adapter]);

    let dummy_url = spawn_mock_strata(200, "unused".to_string()).await;
    let dummy_client = OpenAiCompatClient::new(&dummy_url, "local-no-key", "coder-q1", 16_384, 10).unwrap();
    let judge = Arc::new(DualCoreJudge::new(
        true,
        Box::new(OfflineLocalJudge::new(
            dummy_client,
            root.join("prompts"),
            0.85,
            0.40,
        )),
    ));

    let scheduler = SwarmScheduler::new(
        groups,
        judge,
        SwarmSchedulerConfig {
            max_concurrency: 1,
            max_inline_bytes: 4096,
            watchdog: WatchdogConfig {
                heartbeat_poll_ms: 50,
                context_saturation_ratio: 0.85,
                max_handoffs: 2,
                ..WatchdogConfig::default()
            },
            early_wrap_up_on_confirmed: false,
        },
    );

    let run = RunRecord::new("target", "Context handoff check", RunMode::ClusterSrc, "swarm");
    let task = SwarmTask::new(
        &run.id,
        "ctx_group",
        "Long context task",
        "Saturated worker hands off cleanly",
        "Analyze large target",
        "flag{watchdog_handoff_ok}",
    )
    .with_id("t_handoff")
    .with_timeout_secs(20);

    let report = scheduler
        .run_tasks(&ws, store, run, vec![task])
        .await
        .expect("run handoff task");

    assert_eq!(report.confirmed_count, 1);
    assert!(report.total_handoffs >= 1);
    let tr = &report.task_results[0];
    assert!(!tr.handoff_files.is_empty());
    assert!(tr.handoff_files[0].is_file());
    let handoff_md = fs::read_to_string(&tr.handoff_files[0]).expect("read handoff file");
    assert!(handoff_md.contains("Context saturation reached"));
}

#[tokio::test]
async fn watchdog_rate_limit_429_rotates_member_and_cancellation_token_stops_cleanly() {
    let root = repo_root();
    let temp = TempDir::new().expect("temp dir");
    let ws = Workspace::init(temp.path(), "swarm-429-cancel").expect("init ws");
    let store = Arc::new(Mutex::new(
        GraphStore::open(&ws.graph_db_path()).expect("open db"),
    ));

    // Part A: 429 rotation across two NativeStrataAdapter members.
    let url_429 = spawn_mock_strata(429, r#"{"error":"rate_limit_exceeded"}"#.to_string()).await;
    let url_ok = spawn_mock_strata(200, "MEMBER_2_OK flag{rate_limit_rotated_ok}".to_string()).await;

    let c1 = Arc::new(OpenAiCompatClient::new(&url_429, "k1", "m1", 32_768, 10).unwrap());
    let c2 = Arc::new(OpenAiCompatClient::new(&url_ok, "k2", "m2", 32_768, 10).unwrap());

    let m1: Arc<dyn AgentAdapter> = Arc::new(NativeStrataAdapter::new("member_1_429", c1, 32_768, vec![]));
    let m2: Arc<dyn AgentAdapter> = Arc::new(NativeStrataAdapter::new(
        "member_2_ok",
        c2.clone(),
        32_768,
        vec![],
    ));

    let mut groups: HashMap<String, Vec<Arc<dyn AgentAdapter>>> = HashMap::new();
    groups.insert("rot_group".to_string(), vec![m1, m2]);

    let judge = Arc::new(DualCoreJudge::new(
        true,
        Box::new(OfflineLocalJudge::new(
            (*c2).clone(),
            root.join("prompts"),
            0.85,
            0.40,
        )),
    ));

    let scheduler = SwarmScheduler::new(groups, judge.clone(), SwarmSchedulerConfig::default());
    let run_a = RunRecord::new("target", "429 rotation", RunMode::ClusterSrc, "swarm");
    let task_a = SwarmTask::new(
        &run_a.id,
        "rot_group",
        "429 rotation task",
        "Failover to member 2",
        "Run triage",
        "flag{rate_limit_rotated_ok}",
    );
    let rep_a = scheduler
        .run_tasks(&ws, Arc::clone(&store), run_a, vec![task_a])
        .await
        .expect("run 429 rotation");
    assert_eq!(rep_a.confirmed_count, 1);
    assert_eq!(rep_a.total_rate_limit_switches, 1);
    assert_eq!(rep_a.task_results[0].final_adapter, "member_2_ok");

    // Part B: CancellationToken shuts down an active host ConPTY worker cleanly and fast.
    let (sleep_prog, sleep_args) = write_sleep_script(&ws.scratch_dir());
    let sleep_cli: Arc<dyn AgentAdapter> = Arc::new(
        PtyCliAdapter::custom(
            "sleep_cli",
            CliAgentKind::GeminiCli,
            ExecEnv::Host,
            sleep_prog,
            sleep_args,
            None,
            "kali-linux",
            false,
            128_000,
            vec![],
        )
        .unwrap(),
    );
    let mut cancel_groups: HashMap<String, Vec<Arc<dyn AgentAdapter>>> = HashMap::new();
    cancel_groups.insert("sleep_group".to_string(), vec![sleep_cli]);

    let cancel_sched = Arc::new(SwarmScheduler::new(
        cancel_groups,
        judge,
        SwarmSchedulerConfig::default(),
    ));
    let run_b = RunRecord::new("target", "Cancel test", RunMode::ClusterSrc, "swarm");
    let run_b_id = run_b.id.clone();
    let task_b = SwarmTask::new(
        &run_b_id,
        "sleep_group",
        "Long sleeping worker",
        "Cancel cleanly",
        "Sleep",
        "Cancelled",
    );

    let cancel_sched_bg = Arc::clone(&cancel_sched);
    let store_bg = Arc::clone(&store);
    let cancel_handle = tokio::spawn(async move {
        cancel_sched_bg
            .run_tasks(&ws, store_bg, run_b, vec![task_b])
            .await
    });

    let hbs = cancel_sched.live_heartbeats();
    let start_wait = Instant::now();
    while start_wait.elapsed() < Duration::from_secs(5) {
        if hbs.iter().any(|e| e.value().pid.is_some()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let cancel_t = Instant::now();
    cancel_sched.shutdown();
    let cancel_res = cancel_handle.await.expect("join cancel handle").expect("cancelled run returns aborted report");
    assert!(
        cancel_t.elapsed() < Duration::from_secs(3),
        "cancellation took too long: {:?}",
        cancel_t.elapsed()
    );
    assert_eq!(cancel_res.tasks_succeeded, 0);
    let loaded = store.lock().await.get_run(&run_b_id).expect("get cancelled run");
    assert_eq!(loaded.status, handler_core::RunStatus::Aborted);
}

#[tokio::test]
async fn v053_tmux_atomic_pane_pid_reliable_for_short_commands() {
    let temp = TempDir::new().expect("temp dir");
    let ws = Workspace::init(temp.path(), "tmux-atomic-pid").expect("init ws");

    for i in 0..5 {
        let (hb_tx, _hb_rx) = watch::channel(initial_heartbeat(
            &format!("w_fast_{i}"),
            "atomic_pid",
            ExecEnv::WslKali,
        ));
        let (out_tx, _out_rx) = mpsc::channel::<WorkerOutputChunk>(16);
        let res = run_wsl_tmux(
            WslTmuxCommandSpec {
                distro: "kali-linux".to_string(),
                command: format!("echo ATOMIC_PID_OK_{i}"),
                scratch_dir: ws.scratch_dir(),
                env: HashMap::new(),
                proxy_inherit: false,
                timeout_secs: 15,
            },
            format!("w_fast_{i}"),
            "atomic_pid".to_string(),
            CancellationToken::new(),
            out_tx,
            hb_tx,
        )
        .await
        .expect("run fast tmux command");

        assert_eq!(res.exit_code, Some(0), "iteration {i} rc failed");
        assert!(
            res.pane_pid.is_some(),
            "iteration {i} pane_pid missing on fast command!"
        );
        assert!(res.output.contains(&format!("ATOMIC_PID_OK_{i}")));
    }
}
