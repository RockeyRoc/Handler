//! `handler-kb` — Three-tier SQLite FTS5 + BM25 tactical knowledge base engine
//! with ARTEX taxonomy ingestion, external KB CRUD/sync, and Agent 3-hook flywheel.

pub mod external;
pub mod models;
pub mod seed;
pub mod store;

pub use external::{ExternalKbSource, ExternalKbSourceKind, ExternalSyncReport};
pub use models::{
    BackfillFindingInput, BackfillOutcome, KbEntry, KbEntryDraft, KbEntryType, KbListFilter,
    KbPreflightBundle, KbStats, KbTier, VectorHit, VectorRetriever, KB_CATEGORIES,
};
pub use store::KnowledgeBaseStore;
