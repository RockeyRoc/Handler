use std::collections::BTreeMap;
use std::path::Path;

use handler_core::hidden_std_command;
use tokio::process::{Child, Command};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Environment keys stripped before launching isolated worker CLIs (`sapper-v2` hygiene).
pub const STRIPPED_ENV_PREFIXES: &[&str] = &["ANTHROPIC_", "CLAUDE_", "OPENAI_"];

/// Parameters injected into every external worker CLI subprocess routed through the Handler gateway.
#[derive(Debug, Clone)]
pub struct IsolatedWorkerEnvSpec {
    pub gateway_base_url: String,
    pub gateway_token: String,
    pub run_id: String,
    pub task_id: String,
    pub dispatch_id: String,
    pub cli_command: String,
}

/// Computes the sanitized environment map (`env_isolated`) without parent Claude/OpenAI leaks.
pub fn build_isolated_env_map(
    inherited: &BTreeMap<String, String>,
    spec: &IsolatedWorkerEnvSpec,
) -> BTreeMap<String, String> {
    let mut clean = BTreeMap::new();
    for (k, v) in inherited {
        let upper = k.to_ascii_uppercase();
        if STRIPPED_ENV_PREFIXES.iter().any(|p| upper.starts_with(p)) {
            continue;
        }
        clean.insert(k.clone(), v.clone());
    }

    let gw_root = spec.gateway_base_url.trim_end_matches('/');
    clean.insert("ANTHROPIC_BASE_URL".to_string(), gw_root.to_string());
    clean.insert("ANTHROPIC_API_KEY".to_string(), spec.gateway_token.clone());
    clean.insert("OPENAI_BASE_URL".to_string(), format!("{gw_root}/v1"));
    clean.insert("OPENAI_API_KEY".to_string(), spec.gateway_token.clone());
    clean.insert("HANDLER_RUN_ID".to_string(), spec.run_id.clone());
    clean.insert("HANDLER_TASK_ID".to_string(), spec.task_id.clone());
    clean.insert("HANDLER_DISPATCH_ID".to_string(), spec.dispatch_id.clone());
    clean.insert("HANDLER_CLI_COMMAND".to_string(), spec.cli_command.clone());
    clean
}

/// Builds an isolated hidden `tokio::process::Command` with scrubbed environment variables.
pub fn build_isolated_worker_command(
    program: &str,
    args: &[&str],
    work_dir: &Path,
    spec: &IsolatedWorkerEnvSpec,
) -> Command {
    let inherited: BTreeMap<String, String> = std::env::vars().collect();
    let env_map = build_isolated_env_map(&inherited, spec);

    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(work_dir)
        .env_clear()
        .envs(env_map)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());

    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    cmd
}

/// Terminates a spawned worker process and its descendant process tree cleanly.
pub async fn kill_process_tree(child: &mut Child) {
    let Some(pid) = child.id() else {
        let _ = child.kill().await;
        return;
    };

    #[cfg(windows)]
    {
        let mut tk = hidden_std_command("taskkill");
        tk.args(["/PID", &pid.to_string(), "/T", "/F"]);
        let _ = tk.output();
    }

    #[cfg(unix)]
    {
        let mut term = hidden_std_command("kill");
        term.args(["-TERM", &pid.to_string()]);
        let _ = term.output();
        match tokio::time::timeout(std::time::Duration::from_secs(3), child.wait()).await {
            Ok(_) => return,
            Err(_) => {
                let mut kill9 = hidden_std_command("kill");
                kill9.args(["-KILL", &pid.to_string()]);
                let _ = kill9.output();
            }
        }
    }

    let _ = child.kill().await;
    let _ = child.wait().await;
}
