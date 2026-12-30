//! Built-in industrial-grade subagent role prompts (each strictly 6 KiB ..= 20 KiB, StaticGlobal).

/// Minimum allowed byte length for built-in subagent role prompts (anti-stub guard).
pub const SUBAGENT_PROMPT_MIN_BYTES: usize = 6_144;
/// Maximum allowed byte length for built-in subagent role prompts (20 KiB hard ceiling).
pub const SUBAGENT_PROMPT_MAX_BYTES: usize = 20_480;

#[derive(Debug, Clone, Copy)]
pub struct BuiltinRolePrompt {
    pub slug: &'static str,
    pub content: &'static str,
}

/// All 16 built-in role prompts (covering all 15 `agents_registry` slugs + `coordinator`).
pub const BUILTIN_ROLE_PROMPTS: &[BuiltinRolePrompt] = &[
    BuiltinRolePrompt {
        slug: "mainagent",
        content: include_str!("../../../prompts/subagent_roles/mainagent.md"),
    },
    BuiltinRolePrompt {
        slug: "coordinator",
        content: include_str!("../../../prompts/subagent_roles/coordinator.md"),
    },
    BuiltinRolePrompt {
        slug: "goals",
        content: include_str!("../../../prompts/subagent_roles/goals.md"),
    },
    BuiltinRolePrompt {
        slug: "planner",
        content: include_str!("../../../prompts/subagent_roles/planner.md"),
    },
    BuiltinRolePrompt {
        slug: "worker",
        content: include_str!("../../../prompts/subagent_roles/worker.md"),
    },
    BuiltinRolePrompt {
        slug: "judge",
        content: include_str!("../../../prompts/subagent_roles/judge.md"),
    },
    BuiltinRolePrompt {
        slug: "reviewer",
        content: include_str!("../../../prompts/subagent_roles/reviewer.md"),
    },
    BuiltinRolePrompt {
        slug: "auto",
        content: include_str!("../../../prompts/subagent_roles/auto.md"),
    },
    BuiltinRolePrompt {
        slug: "pentest",
        content: include_str!("../../../prompts/subagent_roles/pentest.md"),
    },
    BuiltinRolePrompt {
        slug: "recon",
        content: include_str!("../../../prompts/subagent_roles/recon.md"),
    },
    BuiltinRolePrompt {
        slug: "web_auditor",
        content: include_str!("../../../prompts/subagent_roles/web_auditor.md"),
    },
    BuiltinRolePrompt {
        slug: "pwn_reverse",
        content: include_str!("../../../prompts/subagent_roles/pwn_reverse.md"),
    },
    BuiltinRolePrompt {
        slug: "crypto_decoder",
        content: include_str!("../../../prompts/subagent_roles/crypto_decoder.md"),
    },
    BuiltinRolePrompt {
        slug: "ai_security_auditor",
        content: include_str!("../../../prompts/subagent_roles/ai_security_auditor.md"),
    },
    BuiltinRolePrompt {
        slug: "reporter",
        content: include_str!("../../../prompts/subagent_roles/reporter.md"),
    },
    BuiltinRolePrompt {
        slug: "retester",
        content: include_str!("../../../prompts/subagent_roles/retester.md"),
    },
];

/// Looks up a built-in role prompt by slug (normalizing aliases such as `master` -> `mainagent`).
pub fn subagent_role_prompt(slug: &str) -> Option<&'static str> {
    let norm = slug.trim().to_ascii_lowercase().replace('-', "_");
    let canonical = match norm.as_str() {
        "master" | "commander" | "main" => "mainagent",
        "observer" => "reviewer",
        "recon_scout" => "recon",
        "exploit_builder" => "worker",
        "forensics_observer" => "reviewer",
        other => other,
    };
    BUILTIN_ROLE_PROMPTS
        .iter()
        .find(|p| p.slug == canonical)
        .map(|p| p.content)
}

/// Validates every built-in role prompt meets the `6 KiB <= bytes <= 20 KiB` invariant.
pub fn validate_builtin_role_prompts() -> Result<(), String> {
    for role in BUILTIN_ROLE_PROMPTS {
        let len = role.content.len();
        if len < SUBAGENT_PROMPT_MIN_BYTES {
            return Err(format!(
                "role '{}' prompt too small: {} bytes < {} bytes minimum",
                role.slug, len, SUBAGENT_PROMPT_MIN_BYTES
            ));
        }
        if len > SUBAGENT_PROMPT_MAX_BYTES {
            return Err(format!(
                "role '{}' prompt exceeds 20 KiB cap: {} bytes > {} bytes maximum",
                role.slug, len, SUBAGENT_PROMPT_MAX_BYTES
            ));
        }
    }
    Ok(())
}
