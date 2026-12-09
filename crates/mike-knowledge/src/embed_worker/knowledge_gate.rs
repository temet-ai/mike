use chrono::{DateTime, Utc};

use crate::store::models::RowChangedTable;
use crate::store::persistence::fresh_marks::FreshTicket;
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub(super) const NOTHING_TO_EMBED: &str = "embed_worker.knowledge_nothing_to_embed";
pub(super) const KNOWLEDGE_ITEMS: &[RowChangedTable] = &[RowChangedTable::KnowledgeItems];
pub(super) const KNOWLEDGE_BACKSTOP: chrono::Duration = chrono::Duration::seconds(3_600);

pub(super) fn nothing_to_embed(persist: &PersistHandle, now: DateTime<Utc>) -> bool {
    persist.is_fresh(NOTHING_TO_EMBED, KNOWLEDGE_ITEMS, now)
}

pub(super) fn rest_until(due: Option<DateTime<Utc>>, now: DateTime<Utc>) -> DateTime<Utc> {
    let backstop = now + KNOWLEDGE_BACKSTOP;
    due.map_or(backstop, |due| due.min(backstop))
}

pub(super) async fn rest_until_due(
    persist: &PersistHandle,
    ticket: Option<FreshTicket>,
    now: DateTime<Utc>,
) -> Result<(), PersistError> {
    let due = persist.knowledge().next_knowledge_embedding_due().await?;
    persist.mark_fresh(NOTHING_TO_EMBED, ticket, Some(rest_until(due, now)));
    Ok(())
}

#[cfg(test)]
#[path = "knowledge_gate_tests.rs"]
mod knowledge_gate_tests;
