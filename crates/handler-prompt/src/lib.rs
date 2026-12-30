//! `handler-prompt`: Handler v0.9.1 Single-Stack Claude-Paradigm 6-Layer Prompt Runtime.

pub mod hash;
pub mod layers;
pub mod observability;
pub mod section;
pub mod subagents;

pub use hash::{estimate_tokens, sha256_hex, truncate_to_token_budget};
pub use layers::{
    build_dynamic_sections, build_effective_system_prompt, build_runtime_context_sections,
    build_using_tools_section, default_static_sections, format_memory_index_block,
    format_policy_redline_block, DynamicLayerInput, EffectivePromptRequest, SystemContext,
    TaskPromptKind, UserContext, COVERAGE_FRONTIER_MAX_TOKENS, MEMORY_INDEX_MAX_BYTES,
    MEMORY_INDEX_MAX_LINES, POLICY_REDLINE_MAX_TOKENS,
};
pub use observability::{
    dump_prompts_env_enabled, maybe_dump_prompt, write_prompt_dump_jsonl, PromptDumpRecord,
    SessionPromptCache,
};
pub use section::{
    AssembledSystemPrompt, CachePolicy, ContextSectionAudit, PromptContextSnapshot, PromptSection,
    SYSTEM_PROMPT_DYNAMIC_BOUNDARY,
};
pub use subagents::{
    subagent_role_prompt, validate_builtin_role_prompts, BuiltinRolePrompt, BUILTIN_ROLE_PROMPTS,
    SUBAGENT_PROMPT_MAX_BYTES, SUBAGENT_PROMPT_MIN_BYTES,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t121_all_builtin_subagent_prompts_within_6kb_to_20kb_and_clean() {
        validate_builtin_role_prompts().expect("all built-in role prompts must satisfy 6..=20 KiB");
        assert!(BUILTIN_ROLE_PROMPTS.len() >= 15);
        for role in BUILTIN_ROLE_PROMPTS {
            let lower = role.content.to_ascii_lowercase();
            assert!(
                !lower.contains("/small-model"),
                "role '{}' must not reference removed /small-model",
                role.slug
            );
            assert!(
                !lower.contains("skillrouter"),
                "role '{}' must not reference removed SkillRouter",
                role.slug
            );
            assert!(
                role.content.contains("find_skill") && role.content.contains("load_skill"),
                "role '{}' must instruct on-demand find_skill/load_skill",
                role.slug
            );
        }
    }

    #[test]
    fn t122_static_prefix_sha256_stable_across_10_turns_with_dynamic_changes() {
        let mut cache = SessionPromptCache::new();
        let tools = vec![
            "Read".to_string(),
            "Write".to_string(),
            "run_shell".to_string(),
            "find_skill".to_string(),
            "load_skill".to_string(),
        ];

        let mut first_hash = String::new();
        for turn in 0..10 {
            let req = EffectivePromptRequest {
                enabled_tools: tools.clone(),
                dynamic: DynamicLayerInput {
                    host_label: "local".into(),
                    work_dir: "/workspace/demo".into(),
                    isolation_level: "HardOsTopicJail".into(),
                    policy_redlines: Some("Proof-of-Existence only; no bulk dumps.".into()),
                    memory_index: Some(format!("- [Turn {turn}](t{turn}.md) — dynamic index note")),
                    language_preference: Some("Chinese".into()),
                    mcp_instructions: Some(format!("Mounted MCP count: {}", turn % 3)),
                    docker_workbench_summary: None,
                },
                ..Default::default()
            };
            let assembled = cache.assemble_turn(req);
            if turn == 0 {
                first_hash = assembled.static_prefix_sha256.clone();
            } else {
                assert_eq!(assembled.static_prefix_sha256, first_hash);
                assert!(!assembled.cache_break_detected);
            }
            let rendered = assembled.render_with_boundary();
            assert!(rendered.contains(SYSTEM_PROMPT_DYNAMIC_BOUNDARY));
            let (static_part, dynamic_part) = assembled.split_for_cache_control();
            assert!(!static_part.is_empty());
            assert!(dynamic_part.contains("Mounted MCP count:"));
        }
    }

    #[test]
    fn layer3_override_precedence_and_append_bus() {
        let req = EffectivePromptRequest {
            override_system_prompt: Some("OVERRIDE_ONLY".into()),
            coordinator_prompt: Some("COORD".into()),
            agent_definition_prompt: Some("AGENT".into()),
            custom_system_prompt: Some("CUSTOM".into()),
            append_system_prompt: vec!["APPEND_TAIL".into()],
            ..Default::default()
        };
        let out = build_effective_system_prompt(&req);
        assert!(out.static_prefix.contains("OVERRIDE_ONLY"));
        assert!(!out.static_prefix.contains("COORD"));
        assert!(out.static_prefix.contains("APPEND_TAIL"));

        let req_coord = EffectivePromptRequest {
            coordinator_prompt: Some("COORD_PROMPT".into()),
            agent_definition_prompt: Some("AGENT".into()),
            ..Default::default()
        };
        let out_coord = build_effective_system_prompt(&req_coord);
        assert!(out_coord.static_prefix.contains("COORD_PROMPT"));
        assert!(!out_coord.static_prefix.contains("AGENT"));
    }

    #[test]
    fn memory_index_and_policy_redline_caps() {
        let huge_redlines = "No destructive actions, no bulk exports, no out-of-scope pivots. ".repeat(40);
        let redline = format_policy_redline_block(&huge_redlines);
        assert!(estimate_tokens(&redline) <= POLICY_REDLINE_MAX_TOKENS);

        let long_mem = (0..260)
            .map(|i| format!("- [Note {i}](note_{i}.md) — pointer entry {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let (formatted, truncated) = format_memory_index_block(&long_mem);
        assert!(truncated);
        assert!(formatted.contains("indexNotUpdated"));
    }

    #[test]
    fn dump_prompts_writes_jsonl() {
        let dir = tempfile::tempdir().unwrap();
        let assembled = build_effective_system_prompt(&EffectivePromptRequest::default());
        let path = maybe_dump_prompt(
            dir.path(),
            true,
            "thread-01",
            1,
            "test-model",
            &assembled,
            vec![serde_json::json!({"role": "user", "content": "hi"})],
            vec![],
        )
        .expect("dump file written");
        let body = std::fs::read_to_string(path).unwrap();
        assert!(body.contains(&assembled.static_prefix_sha256));
    }
}
