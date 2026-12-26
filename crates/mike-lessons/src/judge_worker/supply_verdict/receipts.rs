use chrono::{DateTime, Utc};

use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::PendingVerdict;
use crate::store::persistence::{PersistError, PersistHandle};

pub(super) async fn with_receipts(
    persist: &PersistHandle,
    mut items: Vec<PendingVerdict>,
    now: DateTime<Utc>,
) -> Vec<PendingVerdict> {
    let ids: Vec<i64> = items.iter().map(|item| item.item_id).collect();
    let settled = crate::lesson_receipts::settle_items(persist, &ids, now).await;
    go_on_without_receipts("not settled", settled.err());
    let read = persist.lessons().attach_receipts(&mut items).await;
    go_on_without_receipts("not read", read.err());
    items
}

fn go_on_without_receipts(why: &'static str, error: Option<PersistError>) {
    if let Some(error) = error {
        tracing::warn!(%error, why, "supply_verdict: judging without the receipts");
    }
}
