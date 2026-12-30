//! `handler-memory` — Scoped Topic/Agent Memory Owners, Index-Budgeted Progressive Disclosure,
//! Two-Phase Consolidation with External Merge Lock & Fencing Leases, Context Compaction & Blob
//! Externalization, File Checkpoints/Rewind, and 6-Point Crash Reconciliation
//! (`design-v0-9-0.md` M5, M7, T101, T102, T111, T114 & T116).

pub mod compaction;
pub mod crash_journal;
pub mod rewind;
pub mod scoped_store;

pub use compaction::{
    microcompact_historical_outputs, render_verified_anchor_block, BlobExternalizer, BlobPointer,
    CompactionBudgetConfig, CompactionCircuitBreaker, CompactionInputItem, CompactionResult,
    ContextCompactor, MicrocompactReport, CAPPED_DEFAULT_MAX_TOKENS,
    DEFAULT_MICROCOMPACT_THRESHOLD_BYTES, ESCALATED_MAX_TOKENS,
};
pub use crash_journal::{
    CrashJournal, CrashPhase, CrashRecord, ReconcileAction, ReconcileReport,
};
pub use rewind::{FileCheckpoint, FileCheckpointStore, RewindReport};
pub use scoped_store::{
    AgentMemoryScope, AgentMemoryStore, ConsolidationLease, ConsolidationReceipt,
    MemoryIndexBudget, MemoryWriteStatus, TopicMemoryStore, TopicNoteRecord,
    TwoPhaseMemoryConsolidator,
};
