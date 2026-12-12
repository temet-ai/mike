use chrono::{DateTime, Utc};

use super::LEASE_ROLE;
use crate::state_store::{Read, WORKER_READ_BUDGET, WorkerMemo, worker_memos};

pub(super) const STANDING_COVERED: &str = "standing_covered";

fn standing_key() -> (String, String) {
    (LEASE_ROLE.name.to_owned(), STANDING_COVERED.to_owned())
}

pub(super) async fn standing_covered() -> Option<DateTime<Utc>> {
    match worker_memos()
        .get_or_load(&standing_key(), WORKER_READ_BUDGET)
        .await
    {
        Read::Known(Some(WorkerMemo(value))) => serde_json::from_value(value).ok(),
        Read::Known(None) | Read::Unknown => None,
    }
}

pub(super) fn cover_standing(before: DateTime<Utc>) {
    if let Ok(value) = serde_json::to_value(before) {
        worker_memos().put(standing_key(), WorkerMemo(value));
    }
}
