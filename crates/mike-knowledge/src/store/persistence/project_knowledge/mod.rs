#[cfg(test)]
pub mod checkouts_db_tests;
pub mod documents;
pub mod embeddings;
pub mod guidance;
pub mod machine_locations;
#[cfg(test)]
pub mod machine_sources_db_tests;
pub mod memos;
#[cfg(test)]
pub mod memos_tests;
pub mod model_keys;
#[cfg(test)]
pub mod state_counts_memo_tests;
pub use embeddings::{KNOWLEDGE_COUNT_CAP, KnowledgeStateCounts, PENDING_BATCH};
pub mod items;
pub use items::{KnowledgeEmbeddingSource, PendingKnowledge};
pub mod kinds;
pub use kinds::{
    KindDefinition, KindError, KindPreview, KindRefusal, KindUpdate, KnowledgeKindRow,
    KnowledgeTable, TableColumn,
};
pub use model_keys::{ModelKeys, QueryEmbedding};
#[cfg(test)]
pub mod health;
#[cfg(test)]
pub mod knowledge_roots_db_tests;
#[cfg(test)]
pub mod knowledge_roots_register_db_tests;
pub mod lesson_sync;
pub mod location_view;
pub mod locations;
pub mod nearest_first;
pub mod project_select;
pub mod reference;
#[cfg(test)]
pub mod reference_tests;
pub mod rerank_passages;
#[cfg(test)]
pub mod rerank_passages_tests;
pub mod search;
pub mod semantic_hits;
pub mod session_scope;
#[cfg(test)]
mod session_scope_tests;
pub mod sources;
pub mod twins;
pub mod window;

pub use crate::store::persistence::project_placement::MachineLocationRoot;
pub use documents::{
    DocumentInput, MachineSourceInput, RegisteredSource, ScanInput, SourceInput, SourceOwner,
};
pub use guidance::{AGENTS_SOURCE, MEMORY_SOURCE, RULES_SOURCE, SKILLS_SOURCE};
pub use guidance::{GuidanceRow, ShownGuidance};
pub use lesson_sync::LessonImport;
pub use location_view::is_scratch;
pub use locations::{LocationInput, ProjectIdentity};
pub use search::KnowledgeQuery;
pub use search::REFERENCE_NOT_IN_PROJECT;
pub use search::SemanticCut;
pub use search::cut_for;
pub use search::search_page;
pub use twins::ProjectTwin;

use super::PersistError;

fn invalid(message: &str) -> PersistError {
    PersistError::DataInvariant(message.to_string())
}

#[cfg(test)]
pub mod health_tests;
#[cfg(test)]
pub mod location_register_tests;
#[cfg(test)]
pub mod search_filters_tests;
#[cfg(test)]
mod tests;
