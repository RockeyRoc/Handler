use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StashedAgentConfig {
    pub agent_id: String,
    pub config_path: String,
    pub existed: bool,
    pub original_content: Option<String>,
    pub stashed_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AgentStashFile {
    #[serde(default)]
    pub entries: BTreeMap<String, StashedAgentConfig>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentDriftReport {
    pub drift_status: String, // "wired" | "env_isolated" | "unwired" | "replaced_by_magpie" | "unreachable"
    pub has_stash: bool,
    pub magpie_detected: bool,
    pub config_path: Option<String>,
    pub install_command: Option<String>,
}

pub fn agent_stash_path(handler_home: &Path) -> PathBuf {
    handler_home.join("agent_stash.json")
}

pub fn load_agent_stash(handler_home: &Path) -> AgentStashFile {
    let path = agent_stash_path(handler_home);
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(parsed) = serde_json::from_str::<AgentStashFile>(&raw) {
            return parsed;
        }
    }
    AgentStashFile::default()
}

pub fn save_agent_stash(handler_home: &Path, stash: &AgentStashFile) -> anyhow::Result<()> {
    let path = agent_stash_path(handler_home);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, serde_json::to_string_pretty(stash)?)?;
    Ok(())
}

pub fn native_config_path_for_agent(agent_id: &str, user_home: &Path) -> Option<PathBuf> {
    match agent_id.trim().to_ascii_lowercase().as_str() {
        "claude" | "claude_code" | "claude_desktop" => {
            Some(user_home.join(".claude").join("settings.json"))
        }
        "codex" => Some(user_home.join(".codex").join("config.toml")),
        "opencode" => Some(
            user_home
                .join(".config")
                .join("opencode")
                .join("opencode.json"),
        ),
        "gemini" | "gemini_cli" => Some(user_home.join(".gemini").join("settings.json")),
        "antigravity_cli" | "antigravity" | "agy" => {
            Some(user_home.join(".gemini").join("antigravity").join("settings.json"))
        }
        "grok" | "gork" => Some(user_home.join(".grok").join("config.toml")),
        "openclaw" => Some(user_home.join(".openclaw").join("config.json")),
        "cyberstrike" => Some(user_home.join(".cyberstrike").join("config.toml")),
        "vscode" | "code" => Some(user_home.join(".vscode").join("handler_gateway.json")),
        "pi" => Some(user_home.join(".pi").join("agent").join("settings.json")),
        "hermes" => Some(user_home.join(".hermes").join("config.toml")),
        "deepseek_harness" | "deepseek" => {
            Some(user_home.join(".deepseek").join("config.toml"))
        }
        _ => None,
    }
}

pub fn install_command_for_agent(agent_id: &str) -> Option<&'static str> {
    match agent_id.trim().to_ascii_lowercase().as_str() {
        "claude" | "claude_code" => Some("npm install -g @anthropic-ai/claude-code"),
        "codex" => Some("npm install -g @openai/codex"),
        "opencode" => Some("npm install -g opencode-ai"),
        "gemini" | "gemini_cli" => Some("npm install -g @google/gemini-cli"),
        "antigravity_cli" | "agy" => Some("npm install -g @google/antigravity-cli"),
        "cyberstrike" => Some("npm install -g @cyberstrike-io/cyberstrike"),
        "openclaw" => Some("npm install -g openclaw"),
        "grok" | "gork" => Some("powershell -NoProfile -Command \"irm https://grok.com/install.ps1 | iex\""),
        "vscode" | "code" => Some("winget install Microsoft.VisualStudioCode"),
        "pi" => Some("npm install -g @mariozechner/pi-coding-agent"),
        "hermes" => Some("pip install hermes-agent"),
        "deepseek_harness" | "deepseek" => Some("npm install -g deepseek-harness"),
        _ => None,
    }
}

/// Applies `global_takeover` wiring: stashes original config bytes (never overwriting an existing stash),
/// then writes Handler's gateway endpoint into the agent's native config format.
pub fn apply_global_takeover(
    agent_id: &str,
    endpoint: &str,
    bound_model: Option<&str>,
    handler_home: &Path,
    user_home: &Path,
) -> anyhow::Result<Option<PathBuf>> {
    let Some(cfg_path) = native_config_path_for_agent(agent_id, user_home) else {
        return Ok(None);
    };

    let mut stash = load_agent_stash(handler_home);
    if !stash.entries.contains_key(agent_id) {
        let existed = cfg_path.is_file();
        let original_content = if existed {
            Some(fs::read_to_string(&cfg_path)?)
        } else {
            None
        };
        stash.entries.insert(
            agent_id.to_string(),
            StashedAgentConfig {
                agent_id: agent_id.to_string(),
                config_path: cfg_path.display().to_string(),
                existed,
                original_content,
                stashed_at: Utc::now().to_rfc3339(),
            },
        );
        save_agent_stash(handler_home, &stash)?;
    }

    if let Some(parent) = cfg_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let existing_raw = fs::read_to_string(&cfg_path).unwrap_or_default();
    let next_raw = render_native_agent_config(agent_id, &existing_raw, endpoint, bound_model)?;
    fs::write(&cfg_path, next_raw)?;
    Ok(Some(cfg_path))
}

/// Restores the exact pre-Handler config from `agent_stash.json` (or deletes if newly created),
/// even when the CLI binary is no longer installed.
pub fn disconnect_and_restore_agent(
    agent_id: &str,
    handler_home: &Path,
    user_home: &Path,
) -> anyhow::Result<bool> {
    let mut stash = load_agent_stash(handler_home);
    if let Some(entry) = stash.entries.remove(agent_id) {
        let cfg_path = PathBuf::from(&entry.config_path);
        if entry.existed {
            if let Some(parent) = cfg_path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&cfg_path, entry.original_content.unwrap_or_default())?;
        } else if cfg_path.is_file() {
            let _ = fs::remove_file(&cfg_path);
        }
        save_agent_stash(handler_home, &stash)?;
        return Ok(true);
    }

    // Fallback: if config file contains `# handler:` marker without stash, strip our lines cleanly.
    if let Some(cfg_path) = native_config_path_for_agent(agent_id, user_home) {
        if cfg_path.is_file() {
            let raw = fs::read_to_string(&cfg_path)?;
            if raw.contains("# handler:") {
                let cleaned: Vec<&str> = raw
                    .lines()
                    .filter(|l| !l.contains("# handler:") && !l.contains("127.0.0.1:6520"))
                    .collect();
                fs::write(&cfg_path, format!("{}\n", cleaned.join("\n").trim_end()))?;
                return Ok(true);
            }
        }
    }
    Ok(false)
}

pub fn probe_agent_drift(
    agent_id: &str,
    installed: bool,
    wiring_mode: &str,
    gateway_bound: bool,
    endpoint: &str,
    handler_home: &Path,
    user_home: &Path,
) -> AgentDriftReport {
    let stash = load_agent_stash(handler_home);
    probe_agent_drift_with_stash(
        agent_id,
        installed,
        wiring_mode,
        gateway_bound,
        endpoint,
        &stash,
        user_home,
    )
}

pub fn probe_agent_drift_with_stash(
    agent_id: &str,
    installed: bool,
    wiring_mode: &str,
    gateway_bound: bool,
    endpoint: &str,
    stash: &AgentStashFile,
    user_home: &Path,
) -> AgentDriftReport {
    let has_stash = stash.entries.contains_key(agent_id);
    let cfg_path = native_config_path_for_agent(agent_id, user_home);
    let raw = cfg_path
        .as_ref()
        .and_then(|p| fs::read_to_string(p).ok())
        .unwrap_or_default();

    let lower = raw.to_ascii_lowercase();
    let magpie_detected =
        lower.contains(":3425") || lower.contains("magpie") || lower.contains("127.0.0.1:3425");
    let points_to_handler = raw.contains(endpoint)
        || raw.contains("127.0.0.1:6520")
        || raw.contains("# handler:")
        || raw.contains("handler-local-gateway");

    let drift_status = if wiring_mode == "global_takeover" {
        if points_to_handler {
            "wired"
        } else if magpie_detected {
            "replaced_by_magpie"
        } else if !installed && cfg_path.as_ref().is_none_or(|p| !p.exists()) {
            "unreachable"
        } else {
            "unwired"
        }
    } else if gateway_bound {
        "env_isolated"
    } else if magpie_detected {
        "replaced_by_magpie"
    } else if !installed {
        "unreachable"
    } else {
        "unwired"
    };

    AgentDriftReport {
        drift_status: drift_status.to_string(),
        has_stash,
        magpie_detected,
        config_path: cfg_path.map(|p| p.display().to_string()),
        install_command: install_command_for_agent(agent_id).map(ToString::to_string),
    }
}

fn render_native_agent_config(
    agent_id: &str,
    existing_raw: &str,
    endpoint: &str,
    bound_model: Option<&str>,
) -> anyhow::Result<String> {
    let lower = agent_id.trim().to_ascii_lowercase();
    match lower.as_str() {
        "claude" | "claude_code" | "claude_desktop" => {
            let mut root: Value = serde_json::from_str(existing_raw).unwrap_or_else(|_| json!({}));
            if !root.is_object() {
                root = json!({});
            }
            let obj = root.as_object_mut().unwrap();
            let env_val = obj.entry("env").or_insert_with(|| json!({}));
            if !env_val.is_object() {
                *env_val = json!({});
            }
            let env_obj = env_val.as_object_mut().unwrap();
            env_obj.insert("ANTHROPIC_BASE_URL".to_string(), json!(endpoint));
            env_obj.insert(
                "ANTHROPIC_AUTH_TOKEN".to_string(),
                json!("handler-local-gateway"),
            );
            if let Some(m) = bound_model.filter(|s| !s.trim().is_empty()) {
                obj.insert("model".to_string(), json!(m));
            }
            Ok(serde_json::to_string_pretty(&root)?)
        }
        "opencode" => {
            let mut root: Value = serde_json::from_str(existing_raw).unwrap_or_else(|_| json!({}));
            if !root.is_object() {
                root = json!({});
            }
            let obj = root.as_object_mut().unwrap();
            let prov = obj.entry("provider").or_insert_with(|| json!({}));
            if !prov.is_object() {
                *prov = json!({});
            }
            prov.as_object_mut().unwrap().insert(
                "handler".to_string(),
                json!({
                    "options": {
                        "baseURL": endpoint,
                        "apiKey": "handler-local-gateway"
                    }
                }),
            );
            if let Some(m) = bound_model.filter(|s| !s.trim().is_empty()) {
                obj.insert("model".to_string(), json!(format!("handler/{m}")));
            }
            Ok(serde_json::to_string_pretty(&root)?)
        }
        "gemini" | "gemini_cli" | "openclaw" | "antigravity_cli" | "vscode" | "pi" => {
            let mut root: Value = serde_json::from_str(existing_raw).unwrap_or_else(|_| json!({}));
            if !root.is_object() {
                root = json!({});
            }
            let obj = root.as_object_mut().unwrap();
            obj.insert(
                "handler".to_string(),
                json!({
                    "base_url": endpoint,
                    "api_key": "handler-local-gateway",
                    "model": bound_model.unwrap_or("default")
                }),
            );
            Ok(serde_json::to_string_pretty(&root)?)
        }
        "codex" => {
            let cleaned = strip_handler_toml_block(existing_raw);
            let model_line = bound_model
                .filter(|s| !s.trim().is_empty())
                .map(|m| format!("model = \"{m}\" # handler:model\n"))
                .unwrap_or_default();
            let block = format!(
                "# handler:begin\nmodel_provider = \"handler\" # handler:provider\n{model_line}\n[model_providers.handler]\nname = \"Handler Local Gateway\"\nbase_url = \"{endpoint}\"\nenv_key = \"OPENAI_API_KEY\"\nwire_api = \"responses\"\n# handler:end\n"
            );
            Ok(merge_toml_text(&cleaned, &block))
        }
        "grok" | "gork" | "grok_cli" | "grok-cli" => {
            let cleaned = strip_handler_toml_block(existing_raw);
            let m = bound_model
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("active");
            let block = format!(
                "# handler:begin\nmodel = \"handler\" # handler:model\n\n[models.handler]\nmodel = \"{m}\"\napi_backend = \"responses\"\nbase_url = \"{endpoint}\"\napi_key_env = \"XAI_API_KEY\"\n# handler:end\n"
            );
            Ok(merge_toml_text(&cleaned, &block))
        }
        _ => {
            let cleaned = strip_handler_toml_block(existing_raw);
            let model_line = bound_model
                .filter(|s| !s.trim().is_empty())
                .map(|m| format!("model = \"{m}\" # handler:model\n"))
                .unwrap_or_default();
            let block = format!(
                "# handler:begin\nbase_url = \"{endpoint}\" # handler:endpoint\napi_key = \"handler-local-gateway\" # handler:key\n{model_line}# handler:end\n"
            );
            Ok(merge_toml_text(&cleaned, &block))
        }
    }
}

fn strip_handler_toml_block(raw: &str) -> String {
    let mut out = Vec::new();
    let mut skipping = false;
    for line in raw.lines() {
        let t = line.trim();
        if t == "# handler:begin" {
            skipping = true;
            continue;
        }
        if skipping && t == "# handler:end" {
            skipping = false;
            continue;
        }
        if !skipping && !t.contains("# handler:") {
            out.push(line);
        }
    }
    out.join("\n").trim().to_string()
}

fn merge_toml_text(cleaned: &str, block: &str) -> String {
    if cleaned.is_empty() {
        block.to_string()
    } else {
        format!("{cleaned}\n\n{block}")
    }
}

/// Returns the MCP configuration file path for supported external CLI agents.
pub fn mcp_config_path_for_agent(agent_id: &str, user_home: &Path) -> Option<PathBuf> {
    match agent_id.trim().to_ascii_lowercase().as_str() {
        "claude" | "claude_code" => Some(user_home.join(".claude.json")),
        "codex" => Some(user_home.join(".codex").join("config.toml")),
        "grok" | "gork" => Some(user_home.join(".grok").join("config.toml")),
        "opencode" => Some(user_home.join(".config").join("opencode").join("opencode.json")),
        "cyberstrike" => Some(user_home.join(".cyberstrike").join("config.toml")),
        _ => None,
    }
}

/// Writes the unified `"handler"` MCP Router entry into connected external Agents' global configs
/// after stashing original bytes into `agent_stash.json` under `mcp_router:<agent_id>`.
pub fn apply_mcp_router_to_external_agents(
    agent_ids: &[String],
    mcp_http_url: &str,
    handler_cli_bin: &str,
    handler_home: &Path,
    user_home: &Path,
) -> anyhow::Result<Vec<String>> {
    let mut stash = load_agent_stash(handler_home);
    let mut wired = Vec::new();

    for raw_id in agent_ids {
        let aid = raw_id.trim().to_ascii_lowercase();
        let Some(cfg_path) = mcp_config_path_for_agent(&aid, user_home) else {
            continue;
        };
        let stash_key = format!("mcp_router:{aid}");
        if !stash.entries.contains_key(&stash_key) {
            let existed = cfg_path.is_file();
            let original_content = if existed {
                fs::read_to_string(&cfg_path).ok()
            } else {
                None
            };
            stash.entries.insert(
                stash_key,
                StashedAgentConfig {
                    agent_id: aid.clone(),
                    config_path: cfg_path.display().to_string(),
                    existed,
                    original_content,
                    stashed_at: Utc::now().to_rfc3339(),
                },
            );
        }

        if let Some(parent) = cfg_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let existing = fs::read_to_string(&cfg_path).unwrap_or_default();
        let updated = match aid.as_str() {
            "claude" | "claude_code" => {
                let mut root: Value = serde_json::from_str(&existing).unwrap_or_else(|_| json!({}));
                if !root.is_object() {
                    root = json!({});
                }
                let obj = root.as_object_mut().unwrap();
                let servers = obj.entry("mcpServers").or_insert_with(|| json!({}));
                if !servers.is_object() {
                    *servers = json!({});
                }
                servers.as_object_mut().unwrap().insert(
                    "handler".to_string(),
                    json!({
                        "type": "http",
                        "url": mcp_http_url,
                        "headers": { "X-Handler-Agent": "claude" }
                    }),
                );
                serde_json::to_string_pretty(&root)?
            }
            "opencode" => {
                let mut root: Value = serde_json::from_str(&existing).unwrap_or_else(|_| json!({}));
                if !root.is_object() {
                    root = json!({});
                }
                let obj = root.as_object_mut().unwrap();
                let mcp = obj.entry("mcp").or_insert_with(|| json!({}));
                if !mcp.is_object() {
                    *mcp = json!({});
                }
                mcp.as_object_mut().unwrap().insert(
                    "handler".to_string(),
                    json!({
                        "type": "remote",
                        "url": mcp_http_url,
                        "enabled": true,
                        "headers": { "X-Handler-Agent": "opencode" }
                    }),
                );
                serde_json::to_string_pretty(&root)?
            }
            "codex" | "grok" | "gork" | "cyberstrike" => {
                let cleaned = strip_handler_mcp_toml_block(&existing);
                let escaped_bin = handler_cli_bin.replace('\\', "\\\\");
                let block = format!(
                    "# handler-mcp:begin\n[mcp_servers.handler]\nurl = \"{mcp_http_url}\"\ncommand = \"{escaped_bin}\"\nargs = [\"mcp-proxy\", \"--url\", \"{mcp_http_url}\", \"--agent\", \"{aid}\"]\n# handler-mcp:end\n"
                );
                merge_toml_text(&cleaned, &block)
            }
            _ => continue,
        };
        if fs::write(&cfg_path, updated).is_ok() {
            wired.push(aid);
        }
    }

    save_agent_stash(handler_home, &stash)?;
    Ok(wired)
}

/// Losslessly restores every external Agent config modified by Handler MCP Router from `agent_stash.json`.
pub fn restore_mcp_router_external_agents(
    handler_home: &Path,
) -> anyhow::Result<Vec<String>> {
    let mut stash = load_agent_stash(handler_home);
    let keys: Vec<String> = stash
        .entries
        .keys()
        .filter(|k| k.starts_with("mcp_router:"))
        .cloned()
        .collect();
    let mut restored = Vec::new();
    for key in keys {
        if let Some(entry) = stash.entries.remove(&key) {
            let cfg_path = PathBuf::from(&entry.config_path);
            if entry.existed {
                if let Some(parent) = cfg_path.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let _ = fs::write(&cfg_path, entry.original_content.unwrap_or_default());
            } else if cfg_path.is_file() {
                let _ = fs::remove_file(&cfg_path);
            }
            restored.push(entry.agent_id);
        }
    }
    save_agent_stash(handler_home, &stash)?;
    Ok(restored)
}

fn strip_handler_mcp_toml_block(raw: &str) -> String {
    let mut out = Vec::new();
    let mut skipping = false;
    for line in raw.lines() {
        let t = line.trim();
        if t == "# handler-mcp:begin" {
            skipping = true;
            continue;
        }
        if skipping && t == "# handler-mcp:end" {
            skipping = false;
            continue;
        }
        if !skipping {
            out.push(line);
        }
    }
    out.join("\n").trim().to_string()
}
