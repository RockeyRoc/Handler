use regex::Regex;
use std::sync::OnceLock;

use crate::error::{RunnerError, RunnerResult};

struct SafetyRule {
    name: &'static str,
    pattern: Regex,
}

fn safety_rules() -> &'static [SafetyRule] {
    static RULES: OnceLock<Vec<SafetyRule>> = OnceLock::new();
    RULES.get_or_init(|| {
        vec![
            SafetyRule {
                name: "rm destructive root wipe",
                pattern: Regex::new(r"(?i)\brm\b[^\n;|&]*\s+/(?:\*|\s|$)").unwrap(),
            },
            SafetyRule {
                name: "rm targeting Windows host mount (/mnt/<drive>)",
                pattern: Regex::new(r"(?i)\brm\b[^\n;|&]*\s+/mnt/[a-z](?:/|\s|$)").unwrap(),
            },
            SafetyRule {
                name: "rm with --no-preserve-root",
                pattern: Regex::new(r"(?i)\brm\b[^\n;|&]*--no-preserve-root").unwrap(),
            },
            SafetyRule {
                name: "disk formatting or raw block device overwrite",
                pattern: Regex::new(
                    r"(?i)(?:\bmkfs(?:\.\w+)?\b|\bfdisk\b|\bparted\b|\bwipefs\b|\bdd\b[^\n;|&]*\bof=/dev/)",
                )
                .unwrap(),
            },
            SafetyRule {
                name: "fork bomb pattern",
                pattern: Regex::new(r":\(\)\s*\{[^}]*:\s*\|\s*:[^}]*\}").unwrap(),
            },
            SafetyRule {
                name: "system power control command",
                pattern: Regex::new(r"(?i)(?:^|[;&|\s])(?:shutdown|reboot|poweroff|halt)(?:$|[;&|\s])")
                    .unwrap(),
            },
            SafetyRule {
                name: "destructive find -delete or -exec rm on root/host paths",
                pattern: Regex::new(
                    r"(?i)\bfind\b[^\n;|&]*(?:\s+/+(?:\s|$)|\s+/mnt/[a-z](?:/|\s|$)|\s+\.\.(?:/|\s))[^\n;|&]*(?:-delete\b|-exec(?:dir)?\s+(?:/\S*/)?rm\b)",
                )
                .unwrap(),
            },
            SafetyRule {
                name: "base64 decoded payload piped into shell or eval",
                pattern: Regex::new(
                    r"(?i)(?:base64\b[^\n|]*(?:-d|--decode)[^\n]*\|\s*(?:sh|bash|zsh|dash|ksh|eval)\b|\beval\b[^\n]*base64\b[^\n]*(?:-d|--decode))",
                )
                .unwrap(),
            },
            SafetyRule {
                name: "variable or subshell obfuscated rm -rf",
                pattern: Regex::new(
                    r"(?i)(?:\$\([^\n)]*\brm\b|\brm\b[^\n;|&]*\s+-[a-z]*[rf][a-z]*\s+(?:['\x22]?\$[\{\w]+/?['\x22]?|/\$\{?\w+|\$HOME\b|\$PWD\b)|['\x22]?[a-z_]+\s*=\s*['\x22]?rm['\x22]?;\s*\$\{?[a-z_]+\}?\s+-[a-z]*[rf])",
                )
                .unwrap(),
            },
            SafetyRule {
                name: "python/node/ruby/powershell recursive root wipe",
                pattern: Regex::new(
                    r"(?i)(?:shutil\.rmtree\s*\(\s*['\x22](?:/|/mnt/[a-z]|[a-z]:\\+)(?:['\x22]|/)|\b(?:os\.system|subprocess\.(?:run|Popen|call))\b[^\n]*(?:\brm\s+-[a-z]*rf\s+/|shutil\.rmtree)|FileUtils\.rm_rf\s*\(\s*['\x22]/|\brmSync\s*\(\s*['\x22]/|\bRemove-Item\b[^\n]*(?:-Path\s+)?['\x22]?(?:[A-Za-z]:\\+|/)['\x22]?\s+[^\n]*-Recurse)",
                )
                .unwrap(),
            },
        ]
    })
}

/// Validates a shell command against destructive host/filesystem patterns before execution.
/// Note: this regex guardrail is a pre-execution failsafe complementing WSL2/workspace isolation.
pub fn check_command_safety(command: &str) -> RunnerResult<()> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return Err(RunnerError::DangerousCommandBlocked(
            "empty command".to_string(),
        ));
    }

    for rule in safety_rules() {
        if rule.pattern.is_match(trimmed) {
            return Err(RunnerError::DangerousCommandBlocked(format!(
                "matched rule '{}': {}",
                rule.name, trimmed
            )));
        }
    }

    Ok(())
}
