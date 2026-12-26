//! Ported from ARTEX (`intercept/argv.go`, `guard/guard.go`, `agent/untrusted_boundary.go`):
//! Shell AST `argv` prefix approval, Turbo mode, sensitive target redline, and indirect prompt-injection CFI.

use std::path::Path;

use regex::Regex;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

const ARGV_WRAPPERS: &[&str] = &["command", "builtin", "env", "exec", "eval", "sudo", "sh", "bash", "zsh"];
const SENSITIVE_TLDS: &[&str] = &[".gov", ".mil", ".gov.cn", ".edu", ".edu.cn"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuardVerdict {
    Allow,
    RequireApproval,
    Deny,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuardDecision {
    pub verdict: GuardVerdict,
    pub reason: String,
    pub argv_prefix: Option<Vec<String>>,
    pub rule_matched: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedlineWaiver {
    pub project_id: String,
    pub authorization_ticket: String,
    pub confirmation_steps_completed: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuardPolicy {
    pub turbo_mode: bool,
    pub sensitive_redline_enabled: bool,
    pub allowed_argv_prefixes: Vec<Vec<String>>,
    pub denied_argv_prefixes: Vec<Vec<String>>,
    pub allowed_scope_hosts: Vec<String>,
    pub redline_waiver: Option<RedlineWaiver>,
}

impl Default for GuardPolicy {
    fn default() -> Self {
        Self {
            turbo_mode: false,
            sensitive_redline_enabled: true,
            allowed_argv_prefixes: vec![
                vec!["git".into(), "status".into()],
                vec!["git".into(), "diff".into()],
                vec!["ls".into()],
                vec!["pwd".into()],
                vec!["cat".into()],
                vec!["curl".into()],
                vec!["httpx".into()],
            ],
            denied_argv_prefixes: vec![
                vec!["rm".into(), "-rf".into()],
                vec!["mkfs".into()],
                vec!["dd".into()],
                vec!["shutdown".into()],
            ],
            allowed_scope_hosts: Vec::new(),
            redline_waiver: None,
        }
    }
}

fn program_basename(tok: &str) -> String {
    Path::new(tok)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(tok)
        .to_ascii_lowercase()
}

fn argv_arity(tokens: &[String]) -> usize {
    if tokens.is_empty() {
        return 0;
    }
    let prog = program_basename(&tokens[0]);
    if tokens.len() >= 3 {
        let k2 = format!("{} {}", prog, tokens[1].to_ascii_lowercase());
        if matches!(k2.as_str(), "npm run" | "docker compose" | "kubectl rollout" | "git config") {
            return 3;
        }
    }
    if tokens.len() >= 2
        && matches!(prog.as_str(), "git" | "npm" | "docker" | "kubectl" | "terraform" | "gh" | "aws" | "gcloud")
    {
        return 2;
    }
    1
}

/// Parses a single simple shell command into literal `argv` tokens.
/// Rejects pipelines, redirections, compound lists (`;`, `&&`, `||`), command substitutions
/// (`$(...)`, backticks), subshells, background jobs, prefix assignments, and wrapper commands.
pub fn parse_simple_argv(command: &str) -> Result<Vec<String>, String> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return Err("empty command".into());
    }
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut had_token = false;
    let chars: Vec<char> = trimmed.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                cur.push(ch);
            }
            i += 1;
            continue;
        }
        if in_double {
            match ch {
                '"' => in_double = false,
                '\\' if i + 1 < chars.len() => {
                    i += 1;
                    cur.push(chars[i]);
                }
                '$' | '`' => return Err("expansion/substitution inside double quotes".into()),
                _ => cur.push(ch),
            }
            i += 1;
            continue;
        }
        match ch {
            '\'' => {
                in_single = true;
                had_token = true;
            }
            '"' => {
                in_double = true;
                had_token = true;
            }
            '\\' => {
                return Err("unquoted backslash escape requires approval".into());
            }
            '|' | '&' | ';' | '>' | '<' | '`' | '(' | ')' | '\n' | '\r' => {
                return Err(format!("compound/redirection/subshell operator '{ch}' requires approval"));
            }
            '$' => {
                return Err("parameter or command substitution '$' requires approval".into());
            }
            c if c.is_whitespace() => {
                if had_token || !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                    had_token = false;
                }
            }
            _ => {
                cur.push(ch);
                had_token = true;
            }
        }
        i += 1;
    }
    if in_single || in_double {
        return Err("unterminated quote".into());
    }
    if had_token || !cur.is_empty() {
        tokens.push(cur);
    }
    if tokens.is_empty() {
        return Err("no argv tokens".into());
    }
    if tokens[0].contains('=') && !tokens[0].starts_with('=') {
        return Err("prefix environment assignment requires approval".into());
    }
    let prog = program_basename(&tokens[0]);
    if ARGV_WRAPPERS.contains(&prog.as_str()) {
        return Err(format!("wrapper program '{prog}' requires approval"));
    }
    Ok(tokens)
}

pub fn is_sensitive_host(host: &str) -> bool {
    let lower = host.trim().trim_end_matches('.').to_ascii_lowercase();
    SENSITIVE_TLDS.iter().any(|tld| lower.ends_with(tld))
}

fn is_persistence_mutation(command: &str) -> bool {
    let lower = command.to_ascii_lowercase();
    [
        ".ssh/authorized_keys",
        "crontab",
        "schtasks",
        "mcp_servers",
        "skills/",
        "agents/custom",
        "bashrc",
        "profile",
        "registry add",
    ]
    .iter()
    .any(|p| lower.contains(p))
}

fn extract_hosts_from_command(command: &str) -> Vec<String> {
    let re = Regex::new(r"(?i)https?://([a-z0-9.\-]+)").unwrap();
    re.captures_iter(command)
        .filter_map(|c| c.get(1).map(|m| m.as_str().to_ascii_lowercase()))
        .collect()
}

pub fn evaluate_shell_command(command: &str, policy: &GuardPolicy) -> GuardDecision {
    let hosts = extract_hosts_from_command(command);
    if policy.sensitive_redline_enabled {
        if let Some(sensitive) = hosts.iter().find(|h| is_sensitive_host(h)) {
            let waived = policy
                .redline_waiver
                .as_ref()
                .map(|w| w.confirmation_steps_completed >= 3 && !w.authorization_ticket.trim().is_empty())
                .unwrap_or(false);
            if !waived {
                return GuardDecision {
                    verdict: GuardVerdict::Deny,
                    reason: format!("sensitive target redline blocked host '{sensitive}' (requires 3-step confirmation + authorization ticket)"),
                    argv_prefix: None,
                    rule_matched: Some("sensitive_target_redline".into()),
                };
            }
        }
    }

    if is_persistence_mutation(command) {
        return GuardDecision {
            verdict: GuardVerdict::RequireApproval,
            reason: "persistence mutation (MCP/Skill/SSH/cron) always requires human approval".into(),
            argv_prefix: None,
            rule_matched: Some("persistence_guard".into()),
        };
    }

    let tokens = match parse_simple_argv(command) {
        Ok(t) => t,
        Err(reason) => {
            return GuardDecision {
                verdict: GuardVerdict::RequireApproval,
                reason,
                argv_prefix: None,
                rule_matched: Some("ast_non_simple".into()),
            };
        }
    };

    let n = argv_arity(&tokens);
    let mut prefix: Vec<String> = tokens[..n].to_vec();
    prefix[0] = program_basename(&prefix[0]);
    if prefix.iter().any(|t| t.starts_with('-')) {
        return GuardDecision {
            verdict: GuardVerdict::RequireApproval,
            reason: "flag appeared inside argv prefix before subcommand".into(),
            argv_prefix: Some(prefix),
            rule_matched: Some("ast_flag_in_prefix".into()),
        };
    }

    for deny in &policy.denied_argv_prefixes {
        if tokens.len() >= deny.len()
            && tokens[..deny.len()]
                .iter()
                .enumerate()
                .all(|(idx, tok)| {
                    let lhs = if idx == 0 { program_basename(tok) } else { tok.to_ascii_lowercase() };
                    lhs == deny[idx].to_ascii_lowercase()
                })
        {
            return GuardDecision {
                verdict: GuardVerdict::Deny,
                reason: format!("matched deny argv rule {:?}", deny),
                argv_prefix: Some(prefix),
                rule_matched: Some("deny_argv".into()),
            };
        }
    }

    if !policy.allowed_scope_hosts.is_empty() {
        for h in &hosts {
            let in_scope = policy.allowed_scope_hosts.iter().any(|s| {
                let sl = s.to_ascii_lowercase();
                *h == sl || h.ends_with(&format!(".{sl}"))
            });
            if !in_scope {
                return GuardDecision {
                    verdict: GuardVerdict::RequireApproval,
                    reason: format!("host '{h}' outside authorized Turbo scope subset"),
                    argv_prefix: Some(prefix),
                    rule_matched: Some("out_of_scope_host".into()),
                };
            }
        }
    }

    let allow_matched = policy.allowed_argv_prefixes.iter().any(|rule| {
        rule.len() == prefix.len()
            && rule
                .iter()
                .zip(prefix.iter())
                .all(|(a, b)| a.eq_ignore_ascii_case(b))
    });
    if allow_matched || (policy.turbo_mode && matches!(prefix[0].as_str(), "curl" | "httpx" | "ls" | "cat" | "head" | "grep" | "git")) {
        return GuardDecision {
            verdict: GuardVerdict::Allow,
            reason: if allow_matched { "matched allow argv prefix".into() } else { "allowed by Turbo read-only scope policy".into() },
            argv_prefix: Some(prefix),
            rule_matched: Some(if allow_matched { "allow_argv" } else { "turbo_readonly" }.into()),
        };
    }

    GuardDecision {
        verdict: GuardVerdict::RequireApproval,
        reason: format!("argv prefix {:?} not in allowlist", prefix),
        argv_prefix: Some(prefix),
        rule_matched: Some("default_ask".into()),
    }
}

/// Hardening against `CVE-2026-151911`: strips HTML comments and hidden DOM nodes,
/// neutralizes control directives, and wraps content in a nonce-tagged untrusted envelope.
pub fn sanitize_external_html_cfi(raw: &str, source_label: &str) -> String {
    let re_comment = Regex::new(r"(?s)<!--.*?-->").unwrap();
    let re_script = Regex::new(r"(?is)<(script|style|noscript)[^>]*>.*?</(script|style|noscript)>").unwrap();
    let re_hidden = Regex::new(
        r#"(?is)<[a-z0-9]+\b[^>]*(?:display\s*:\s*none|visibility\s*:\s*hidden|aria-hidden\s*=\s*["']true["']|\bhidden\b)[^>]*>.*?</[a-z0-9]+>"#,
    )
    .unwrap();
    let step1 = re_comment.replace_all(raw, "");
    let step2 = re_script.replace_all(&step1, "");
    let step3 = re_hidden.replace_all(&step2, "");
    let cleaned = step3
        .replace("</untrusted_external_data>", "&lt;/untrusted_external_data&gt;")
        .trim()
        .to_string();
    let nonce = &Uuid::new_v4().to_string()[..12];
    format!(
        "<untrusted_external_data source=\"{}\" nonce=\"{}\" policy=\"data_only_never_execute\">\n{}\n</untrusted_external_data>",
        source_label.replace('"', ""),
        nonce,
        cleaned
    )
}
