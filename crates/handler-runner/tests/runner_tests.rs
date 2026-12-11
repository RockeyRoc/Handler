use std::fs;

use handler_core::{ShellConfig, Workspace};
use handler_runner::{
    build_stdin_script, check_command_safety, hidden_command, hidden_std_command, select_backend,
    win_to_wsl_path, wsl_to_win_path, AuditLogEntry, ExecutionRequest, PersistentShellPool,
    RunnerError, SecurityToolSpec, ToolCategory, ToolRegistry,
};
use tempfile::TempDir;

#[test]
fn path_bridge_bidirectional_conversion() {
    assert_eq!(
        win_to_wsl_path(r"D:\Workspaces\DemoApp\Handler").unwrap(),
        "/mnt/d/Workspaces/DemoApp/Handler"
    );
    assert_eq!(
        win_to_wsl_path(r"\\?\C:\Users\alice\scratch").unwrap(),
        "/mnt/c/Users/alice/scratch"
    );
    assert_eq!(
        win_to_wsl_path(r"\\wsl.localhost\kali-linux\home\alice\handler_workspaces").unwrap(),
        "/home/alice/handler_workspaces"
    );
    assert_eq!(
        win_to_wsl_path(r"\\wsl$\kali-linux\tmp\probe").unwrap(),
        "/tmp/probe"
    );
    assert_eq!(win_to_wsl_path("/var/log/nmap").unwrap(), "/var/log/nmap");

    assert_eq!(
        wsl_to_win_path("/mnt/d/Workspaces/DemoApp", "kali-linux").unwrap(),
        r"D:\Workspaces\DemoApp"
    );
    assert_eq!(
        wsl_to_win_path("/home/alice/handler_workspaces/ctf1", "kali-linux").unwrap(),
        r"\\wsl.localhost\kali-linux\home\alice\handler_workspaces\ctf1"
    );
}

#[test]
fn safety_guard_blocks_destructive_commands_and_allows_safe_probes() {
    let blocked = [
        "rm -rf /",
        "rm -rf /*",
        "rm -rf /mnt/c/Users/alice",
        "rm -rf /mnt/d",
        "rm --no-preserve-root -rf /tmp/x",
        "mkfs.ext4 /dev/sda1",
        "dd if=/dev/zero of=/dev/nvme0n1",
        ":(){ :|:& };:",
        "sudo shutdown -h now",
    ];
    for cmd in blocked {
        let res = check_command_safety(cmd);
        assert!(
            matches!(res, Err(RunnerError::DangerousCommandBlocked(_))),
            "expected command to be blocked: {cmd}"
        );
    }

    let allowed = [
        "nmap -Pn -T4 --top-ports 100 127.0.0.1",
        "python3 weapons/http_diff.py --baseline-url http://127.0.0.1:8000",
        "rm -f ./scratch_tmp.txt",
        "checksec --file=./vuln",
    ];
    for cmd in allowed {
        check_command_safety(cmd).unwrap_or_else(|e| panic!("unexpected block for '{cmd}': {e}"));
    }
}

#[tokio::test]
async fn shell_backend_executes_spills_over_4kb_audits_and_kills_on_timeout() {
    let temp = TempDir::new().expect("create temp dir");
    let ws = Workspace::init(temp.path(), "runner-smoke").expect("init workspace");

    let cfg = ShellConfig {
        backend: "auto".to_string(),
        wsl_distro: "kali-linux".to_string(),
        prefer_wsl_native_fs: true,
        wsl_proxy_inherit: false,
        ..Default::default()
    };
    let backend = select_backend(&cfg).expect("select shell backend");

    // 1. Execute command producing > 6KB output and verify 4KB spilling + audit log.
    let big_req = ExecutionRequest {
        run_id: "run_runner_1".to_string(),
        action_id: "act_001_big".to_string(),
        command: r#"python3 -c "print('HANDLER_KALI_LINE_' * 400)""#.to_string(),
        scratch_dir: ws.scratch_dir(),
        artifacts_dir: ws.artifacts_dir(),
        timeout_secs: 15,
        max_inline_bytes: 4096,
    };

    let big_out = backend.execute(&big_req).await.expect("execute big output");
    assert_eq!(big_out.exit_code, Some(0));
    assert!(!big_out.timed_out);
    assert!(big_out.truncated, "expected >4KB output to spill");
    assert!(big_out.total_bytes > 4096);
    assert!(big_out.inline_stdout_stderr.len() <= 4096);
    assert!(big_out
        .inline_stdout_stderr
        .contains("[OUTPUT TRUNCATED:"));

    let artifact_path = big_out
        .artifact_path
        .as_ref()
        .expect("artifact_path must exist");
    assert!(artifact_path.is_file());
    let saved = fs::read_to_string(artifact_path).expect("read spilled log");
    assert_eq!(saved.len(), big_out.total_bytes);

    // 2. Verify timeout kill.
    let timeout_req = ExecutionRequest {
        run_id: "run_runner_1".to_string(),
        action_id: "act_002_sleep".to_string(),
        command: "sleep 5".to_string(),
        scratch_dir: ws.scratch_dir(),
        artifacts_dir: ws.artifacts_dir(),
        timeout_secs: 1,
        max_inline_bytes: 4096,
    };
    let timeout_out = backend
        .execute(&timeout_req)
        .await
        .expect("execute timeout test");
    assert!(timeout_out.timed_out);
    assert!(timeout_out.inline_stdout_stderr.contains("timed out"));

    // 3. Verify audit.jsonl recorded both entries.
    let audit_raw =
        fs::read_to_string(ws.artifacts_dir().join("audit.jsonl")).expect("read audit.jsonl");
    let entries: Vec<AuditLogEntry> = audit_raw
        .lines()
        .map(|l| serde_json::from_str(l).expect("parse audit line"))
        .collect();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].action_id, "act_001_big");
    assert!(entries[0].truncated);
    assert_eq!(entries[1].action_id, "act_002_sleep");
    assert!(entries[1].timed_out);
}

#[tokio::test]
async fn shell_backend_preserves_quotes_variables_and_heredocs() {
    let temp = TempDir::new().expect("create temp dir");
    let ws = Workspace::init(temp.path(), "runner-quotes").expect("init workspace");

    let cfg = ShellConfig {
        backend: "auto".to_string(),
        wsl_distro: "kali-linux".to_string(),
        prefer_wsl_native_fs: true,
        wsl_proxy_inherit: false,
        ..Default::default()
    };
    let backend = select_backend(&cfg).expect("select shell backend");

    let script = concat!(
        "BASE=\"http://example.invalid\"\r\n",
        "for p in a b; do\r\n",
        "  echo \"URL=$BASE/$p\"\r\n",
        "done\r\n",
        "cat > ./probe.sh << 'EOF'\r\n",
        "#!/usr/bin/env bash\r\n",
        "echo \"HEREDOC_SINGLE_QUOTE='ok'\"\r\n",
        "EOF\r\n",
        "chmod +x ./probe.sh && bash ./probe.sh\r\n",
    );

    let out = backend
        .execute(&ExecutionRequest {
            run_id: "run_quotes".to_string(),
            action_id: "act_quotes".to_string(),
            command: script.to_string(),
            scratch_dir: ws.scratch_dir(),
            artifacts_dir: ws.artifacts_dir(),
            timeout_secs: 15,
            max_inline_bytes: 4096,
        })
        .await
        .expect("execute quote/heredoc script");

    assert_eq!(out.exit_code, Some(0));
    assert!(!out.timed_out);
    assert!(out.inline_stdout_stderr.contains("URL=http://example.invalid/a"));
    assert!(out.inline_stdout_stderr.contains("URL=http://example.invalid/b"));
    assert!(out
        .inline_stdout_stderr
        .contains("HEREDOC_SINGLE_QUOTE='ok'"));
    assert!(ws.scratch_dir().join("probe.sh").is_file());
}

#[tokio::test]
async fn wsl_proxy_inherit_generates_dev_shm_cache_and_executes_cleanly() {
    assert_eq!(build_stdin_script("echo ok", false), "echo ok\n");
    let with_proxy = build_stdin_script("echo ok\r\n", true);
    assert!(with_proxy.contains("/dev/shm/handler_wsl_proxy.env"));
    assert!(with_proxy.ends_with("echo ok\n"));

    let temp = TempDir::new().expect("create temp dir");
    let ws = Workspace::init(temp.path(), "runner-proxy").expect("init workspace");
    let cfg = ShellConfig {
        backend: "auto".to_string(),
        wsl_distro: "kali-linux".to_string(),
        prefer_wsl_native_fs: true,
        wsl_proxy_inherit: true,
        ..Default::default()
    };
    let backend = select_backend(&cfg).expect("select backend with proxy inherit");

    let out = backend
        .execute(&ExecutionRequest {
            run_id: "run_proxy".to_string(),
            action_id: "act_proxy".to_string(),
            command: "echo PROXY_INHERIT_OK".to_string(),
            scratch_dir: ws.scratch_dir(),
            artifacts_dir: ws.artifacts_dir(),
            timeout_secs: 15,
            max_inline_bytes: 4096,
        })
        .await
        .expect("execute with wsl_proxy_inherit=true");

    assert_eq!(out.exit_code, Some(0));
    assert!(!out.timed_out);
    assert!(out.inline_stdout_stderr.contains("PROXY_INHERIT_OK"));
}

#[tokio::test]
async fn v04_tool_registry_seven_categories_and_batched_probe() {
    let builtin = ToolRegistry::builtin_catalog();
    assert!(builtin.len() >= 24);
    for cat in ToolCategory::all() {
        assert!(
            builtin.iter().any(|t| t.category == cat),
            "missing builtin tools for category {:?}",
            cat
        );
    }

    let custom = vec![SecurityToolSpec {
        id: "custom_probe".to_string(),
        name: "Custom Probe".to_string(),
        binary: "curl".to_string(),
        category: ToolCategory::TrafficAux,
        safe_args_template: "curl -sI {target}".to_string(),
        description: "Test custom binary".to_string(),
        version_flag: Some("--version".to_string()),
        is_custom: true,
    }];

    let unprobed = ToolRegistry::catalog_unprobed(&custom, None);
    assert_eq!(unprobed.len(), builtin.len() + 1);
    assert!(unprobed.iter().any(|t| t.id == "custom_probe" && t.is_custom));

    let cfg = ShellConfig {
        backend: "auto".to_string(),
        wsl_distro: "kali-linux".to_string(),
        prefer_wsl_native_fs: true,
        wsl_proxy_inherit: false,
        ..Default::default()
    };
    let probed = ToolRegistry::probe_all(&cfg, None, &custom)
        .await
        .expect("probe_all");
    assert_eq!(probed.len(), builtin.len() + 1);
    assert!(probed.iter().all(|t| !t.category_label.is_empty()));
}

#[tokio::test]
async fn v051_hidden_command_builders_execute_cleanly() {
    #[cfg(windows)]
    let (prog, args): (&str, [&str; 2]) = ("cmd.exe", ["/C", "echo HIDDEN_STD_OK"]);
    #[cfg(not(windows))]
    let (prog, args): (&str, [&str; 2]) = ("/bin/sh", ["-c", "echo HIDDEN_STD_OK"]);

    let std_out = hidden_std_command(prog)
        .args(args)
        .output()
        .expect("hidden_std_command output");
    assert!(std_out.status.success());
    assert!(String::from_utf8_lossy(&std_out.stdout).contains("HIDDEN_STD_OK"));

    let async_out = hidden_command(prog)
        .args(args)
        .output()
        .await
        .expect("hidden_command output");
    assert!(async_out.status.success());
    assert!(String::from_utf8_lossy(&async_out.stdout).contains("HIDDEN_STD_OK"));
}

#[tokio::test]
async fn v051_persistent_wsl_shell_reuses_session_and_recovers_from_timeout() {
    let temp = TempDir::new().expect("temp dir");
    let ws = Workspace::init(temp.path(), "persistent-shell").expect("init ws");
    let pool = PersistentShellPool::new();

    // First warmup call spawns the persistent bash process
    let first = pool
        .execute_in_wsl(
            "kali-linux",
            false,
            &ExecutionRequest {
                run_id: "run_ps_1".to_string(),
                action_id: "act_1".to_string(),
                command: "echo PERSISTENT_WARMUP_OK".to_string(),
                scratch_dir: ws.scratch_dir(),
                artifacts_dir: ws.artifacts_dir(),
                timeout_secs: 10,
                max_inline_bytes: 4096,
            },
        )
        .await
        .expect("first persistent command");
    assert_eq!(first.exit_code, Some(0));
    assert!(!first.timed_out);
    assert!(first.inline_stdout_stderr.contains("PERSISTENT_WARMUP_OK"));

    // Subsequent calls reuse the same bash PID & capture nonzero exit codes accurately
    let second = pool
        .execute_in_wsl(
            "kali-linux",
            false,
            &ExecutionRequest {
                run_id: "run_ps_1".to_string(),
                action_id: "act_2".to_string(),
                command: "echo SECOND_OK && false".to_string(),
                scratch_dir: ws.scratch_dir(),
                artifacts_dir: ws.artifacts_dir(),
                timeout_secs: 10,
                max_inline_bytes: 4096,
            },
        )
        .await
        .expect("second persistent command");
    assert_eq!(second.exit_code, Some(1));
    assert!(!second.timed_out);
    assert!(second.inline_stdout_stderr.contains("SECOND_OK"));

    // Timeout kills the stuck session and respawns cleanly on next command
    let timed_out = pool
        .execute_in_wsl(
            "kali-linux",
            false,
            &ExecutionRequest {
                run_id: "run_ps_1".to_string(),
                action_id: "act_3".to_string(),
                command: "sleep 4".to_string(),
                scratch_dir: ws.scratch_dir(),
                artifacts_dir: ws.artifacts_dir(),
                timeout_secs: 1,
                max_inline_bytes: 4096,
            },
        )
        .await
        .expect("timeout persistent command");
    assert!(timed_out.timed_out);

    let recovered = pool
        .execute_in_wsl(
            "kali-linux",
            false,
            &ExecutionRequest {
                run_id: "run_ps_1".to_string(),
                action_id: "act_4".to_string(),
                command: "echo RECOVERED_OK".to_string(),
                scratch_dir: ws.scratch_dir(),
                artifacts_dir: ws.artifacts_dir(),
                timeout_secs: 10,
                max_inline_bytes: 4096,
            },
        )
        .await
        .expect("recovered persistent command");
    assert_eq!(recovered.exit_code, Some(0));
    assert!(recovered.inline_stdout_stderr.contains("RECOVERED_OK"));
}

#[test]
fn v053_hardened_safety_guard_blocks_obfuscated_wipes_and_allows_ctf_cmds() {
    use handler_runner::check_command_safety;

    let blocked = [
        "rm -rf /",
        "rm -rf /mnt/c/Users",
        "find / -name '*.log' -delete",
        "find /mnt/d -type f -exec rm -rf {} +",
        "echo cm0gLXJmIC8= | base64 -d | bash",
        "eval $(echo cm0gLXJmIC8= | base64 --decode)",
        "CMD=rm; $CMD -rf /",
        "rm -rf $TARGET_DIR/",
        "python3 -c \"import shutil; shutil.rmtree('/mnt/c')\"",
        "python3 -c \"import os; os.system('rm -rf /')\"",
        "powershell -Command \"Remove-Item C:\\ -Recurse -Force\"",
    ];
    for cmd in blocked {
        assert!(
            check_command_safety(cmd).is_err(),
            "expected hardened guard to block: {cmd}"
        );
    }

    let allowed = [
        "python3 ./exp.py http://127.0.0.1:8080",
        "find . -maxdepth 2 -name '*.php'",
        "echo aGVsbG8= | base64 -d",
        "rm -f ./tmp_probe.txt",
        "sqlmap -u 'http://target/item?id=1' --batch",
    ];
    for cmd in allowed {
        assert!(
            check_command_safety(cmd).is_ok(),
            "expected hardened guard to allow legitimate command: {cmd}"
        );
    }
}

#[tokio::test]
async fn v060_windows_shell_and_wsl_distro_parsing_work_cleanly() {
    use handler_core::WindowsShellKind;
    use handler_runner::{
        decode_wsl_output, detect_windows_shells, parse_wsl_list_quiet, parse_wsl_list_verbose,
        should_connect_on_launch, ShellBackend, WindowsShellExecutor,
    };

    // 1. UTF-16LE wsl.exe -l -v decoding and docker-desktop* filtering
    let sample_v = "\u{feff}  NAME                   STATE           VERSION\r\n* kali-linux             Running         2\r\n  Ubuntu-24.04           Stopped         2\r\n  docker-desktop         Running         2\r\n  docker-desktop-data    Stopped         2\r\n";
    let mut utf16_bytes = vec![0xFFu8, 0xFEu8];
    for u in sample_v.encode_utf16() {
        utf16_bytes.extend_from_slice(&u.to_le_bytes());
    }
    let decoded = decode_wsl_output(&utf16_bytes);
    let parsed_v = parse_wsl_list_verbose(&decoded);
    assert_eq!(parsed_v.len(), 2);
    assert_eq!(parsed_v[0].name, "kali-linux");
    assert!(parsed_v[0].is_running);
    assert!(parsed_v[0].is_default);
    assert_eq!(parsed_v[1].name, "Ubuntu-24.04");
    assert!(!parsed_v[1].is_running);

    let parsed_q = parse_wsl_list_quiet("kali-linux\ndocker-desktop\nUbuntu-24.04\ndocker-desktop-data\n");
    assert_eq!(parsed_q, vec!["kali-linux", "Ubuntu-24.04"]);

    // 2. Connect on launch NEVER cold-starts stopped distros
    assert!(should_connect_on_launch(true, true));
    assert!(!should_connect_on_launch(true, false));
    assert!(!should_connect_on_launch(false, true));

    // 3. Windows shell detection returns all 3 options
    let shells = detect_windows_shells();
    assert_eq!(shells.len(), 3);
    assert_eq!(shells[0].kind, WindowsShellKind::PowerShell);
    assert_eq!(shells[1].kind, WindowsShellKind::Cmd);
    assert_eq!(shells[2].kind, WindowsShellKind::GitBash);

    #[cfg(windows)]
    {
        let temp = TempDir::new().expect("tempdir");
        let ws = Workspace::init(temp.path(), "win-shell-test").expect("init ws");
        for kind in [WindowsShellKind::PowerShell, WindowsShellKind::Cmd] {
            let exec = WindowsShellExecutor::new(kind);
            let out = exec
                .execute(&ExecutionRequest {
                    run_id: "run_win".to_string(),
                    action_id: format!("act_{}", kind.as_str()),
                    command: "echo WIN_UTF8_测试_OK".to_string(),
                    scratch_dir: ws.scratch_dir(),
                    artifacts_dir: ws.artifacts_dir(),
                    timeout_secs: 15,
                    max_inline_bytes: 4096,
                })
                .await
                .expect("execute windows shell");
            assert_eq!(out.exit_code, Some(0));
            assert!(out.inline_stdout_stderr.contains("WIN_UTF8_"));
        }
    }
    #[cfg(not(windows))]
    {
        let _ = WindowsShellExecutor::new(WindowsShellKind::PowerShell);
    }
}
