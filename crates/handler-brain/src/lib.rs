pub mod distiller;
pub mod error;
pub mod evolution;
pub mod kb_evolution;
pub mod migration;
pub mod model;
pub mod prompt_assembler;
pub mod schema;
pub mod shared_memory;
pub mod skill_export;
pub mod skill_opt;
pub mod skills_index;
pub mod store;

pub use distiller::{extract_confirmed_chains, PostMortemDistiller};
pub use error::{BrainError, BrainResult};
pub use evolution::{
    compute_surprise_score, record_run_telemetry, summarize_telemetry_for_skillopt,
    DualTrackDistillation, DualTrackDistiller, NegativeAntiPattern, PositivePattern,
    RunTelemetryInput, SkillOptTelemetrySummary, SurpriseDecision, SurpriseEvaluation,
    SurpriseInput, TrajectoryEvent,
};
pub use kb_evolution::{
    build_unified_diff, incremental_reindex_kb_entry, route_kb_target_dir, KbApplyResult,
    KbEvolutionOp, KbEvolutionWriter, KbSampleKind, KbSanitizer, SanitizationReport,
    StageKbProposalRequest,
};
pub use migration::{
    execute_memory_migration, load_authoritative_store, plan_memory_migration_dry_run,
    rollback_memory_migration, AuthoritativeLogicalMemoryStore, AuthoritativeMemoryRecord,
    DualReadMemoryAdapter, MemoryInventoryEntry, MemoryMigrationPlan, MemoryMigrationReceipt,
    MemorySourceKind, MemorySourceSpec, MigrationItemMapping, MigrationItemStatus,
    MigrationJournal,
};
pub use model::{
    ConfirmedCausalChain, DistillSummary, ExperienceCard, ExportedSkillResult, RecalledExperience,
    SkillExportOptions,
};
pub use prompt_assembler::{
    assemble_three_layer_prompt, assemble_three_layer_prompt_with_profile,
    detect_versioned_service_banner, format_policy_redline_block, load_role_prompt_template,
    AssembledThreeLayerPrompt, DynamicPromptContext, PromptProfile, PromptRole,
    TurnReminderContext, POLICY_REDLINE_MAX_TOKENS,
};
pub use schema::INIT_BRAIN_SQL;
pub use shared_memory::{
    compute_decay_weight, compute_memory_strength, extract_query_terms, extract_wikilinks,
    format_three_section_memory_body, generate_human_readable_memory_title,
    generate_memory_description, has_forbidden_memory_title_noise,
    is_user_interrupted_empty_boilerplate, should_skip_empty_session_report,
    truncate_single_line_description, validate_three_section_memory_body, EmbeddingConfig,
    EmbeddingSyncReport, MemoryCleanReport, MemoryKind, MemoryReadStatus, MemoryScope, MemoryVerdict, SessionReportInput,
    SharedMemoryEngine, SharedMemoryRecord, SharedMemorySearchHit, SharedMemoryUpdateRequest,
    SharedMemoryWriteRequest, MEMORY_DESCRIPTION_MAX_CHARS,
};
pub use skill_export::{
    ensure_skills_root, export_card_to_skill, render_skill_markdown, slugify_skill_name,
};
pub use skill_opt::{
    apply_ops_and_enforce_budget, PatchOpKind, RejectedEditEntry, SkillOptEngine, SkillOptProposal,
    SkillPatchOp, SKILL_OPT_MAX_OPS, SKILL_OPT_MAX_TOKENS,
};
pub use skills_index::{
    cyberstrike_mcp_templates, link_or_copy_dir, parse_skill_mentions, IndexedSkillRecord,
    SkillEnableMode, SkillLibraryManager, SkillLibraryState, SkillLifecycleStage, SkillSearchResult,
    SkillSyncReport, SkillsIndexStore, SyncPackSummary,
};
pub use store::BrainStore;
