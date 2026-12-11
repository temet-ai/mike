use std::collections::HashMap;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{DEFER_HOURS, LEASE_ROLE};
use crate::state_store::{
    MemoKind, MemoView, Read, WORKER_READ_BUDGET, WorkerMemo, session_memos, worker_memos,
};
use crate::store::persistence::supplied_items::PendingVerdict;

pub(super) const STANDING_COVERED: &str = "standing_covered";

pub(super) static DEFERRED: MemoView<DateTime<Utc>> = MemoView::new(MemoKind::VerdictDeferred);

pub(super) fn defer(item: &PendingVerdict, now: DateTime<Utc>) {
    let until = now + chrono::Duration::hours(DEFER_HOURS);
    DEFERRED.put(
        &item.session_uuid.to_string(),
        &item.item_id.to_string(),
        until,
        Some(until),
    );
}

#[derive(Default)]
pub(super) struct Reloaded(HashMap<Uuid, bool>);

impl Reloaded {
    async fn known(&mut self, session: Uuid) -> bool {
        if let Some(known) = self.0.get(&session) {
            return *known;
        }
        let known = session_memos()
            .reload_worker_kinds(&session.to_string(), WORKER_READ_BUDGET)
            .await
            .known();
        self.0.insert(session, known);
        known
    }
}

pub(super) async fn is_deferred(
    item: &PendingVerdict,
    reloaded: &mut Reloaded,
    now: DateTime<Utc>,
) -> bool {
    if !reloaded.known(item.session_uuid).await {
        return true;
    }
    match DEFERRED.get(&item.session_uuid.to_string(), &item.item_id.to_string()) {
        Read::Known(Some(until)) => *until > now,
        Read::Known(None) => false,
        Read::Unknown => true,
    }
}

pub(super) struct Ready {
    pub items: Vec<PendingVerdict>,
    pub skipped: usize,
}

pub(super) async fn ready(
    items: Vec<PendingVerdict>,
    reloaded: &mut Reloaded,
    now: DateTime<Utc>,
    cap: i64,
) -> Ready {
    let batch = usize::try_from(cap).unwrap_or(usize::MAX);
    let mut ready = Ready {
        items: Vec::new(),
        skipped: 0,
    };
    for item in items {
        if ready.items.len() >= batch {
            break;
        }
        if is_deferred(&item, reloaded, now).await {
            ready.skipped += 1;
        } else {
            ready.items.push(item);
        }
    }
    ready
}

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
