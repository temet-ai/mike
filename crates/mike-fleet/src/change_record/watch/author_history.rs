use std::collections::BTreeSet;

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::author_evidence::{self, OTHERS_DID_NOT, Reread, SHELL_TEXT, without_author_key};
use super::author_jev::change_key;
use super::author_standing::SecondLook;
use super::git::Git;
use super::naming::{around, look};
use super::record::{Burst, Changed, Unnamed, Windows};
use crate::change_record::placed::Placed;
use crate::store::persistence::change_record::asked_changes::KeptLabel;
use crate::store::persistence::change_record::past_changes::PastChange;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

const PAGE: (i64, i64) = (200, author_evidence::ONE_EDIT_IN);
const SMALL_PAGE: (i64, i64) = (50, author_evidence::ONE_EDIT_IN);
const PAST_DAYS: i64 = 60;
const RECENT_DAYS: i64 = 3;
pub const ROWS_ARE_IN_AFTER_MINUTES: i64 = 35;
const LOOKED_BACK_SECONDS: i64 = 2;
const EDIT_WINDOW_SECONDS: i64 = 30;

fn burst_of(change: &PastChange) -> Burst {
    Burst {
        windows: Windows::of_files(
            change.at,
            Duration::seconds(LOOKED_BACK_SECONDS),
            Duration::seconds(EDIT_WINDOW_SECONDS),
        ),
        placed: Placed::read_later(None),
        changes: vec![Unnamed {
            id: change.id,
            change: Changed::File {
                path: change.path.clone(),
                before_sha: change.before_sha.clone(),
                after_sha: Some(change.after_sha.clone()),
            },
            owner: None,
        }],
    }
}

pub fn one_a_minute(changes: Vec<PastChange>) -> Vec<PastChange> {
    let mut seen: BTreeSet<(String, i64)> = BTreeSet::new();
    changes
        .into_iter()
        .filter(|change| {
            let minute = change.at.timestamp().div_euclid(60);
            seen.insert((change.checkout.clone(), minute))
        })
        .collect()
}

fn items_of(change: i64) -> [String; 2] {
    [change_key(change), without_author_key(change)]
}

async fn read_again(
    persist: &PersistHandle,
    change: &PastChange,
    kept: &[KeptLabel],
    reread: &mut Reread,
) -> Result<(), PersistError> {
    let git = Git::new(change.checkout.clone());
    let burst = burst_of(change);
    let around = around(persist, &git, &burst).await?;
    let Some(unnamed) = burst.changes.first() else {
        return Ok(());
    };
    let look = look(persist, &git, unnamed, &burst, &around).await?;
    let Some(seen) = SecondLook::of(persist, &git, (&burst, &around, &look)).await? else {
        return Ok(());
    };
    let items = items_of(change.id);
    let of_change = kept.iter().filter(|label| items.contains(&label.item_key));
    let refuted = seen.refuted(persist, of_change).await?;
    let found = author_evidence::shown_by(change.id, &look, seen.wrote);
    reread.add(found, refuted);
    Ok(())
}

async fn learn_from(
    persist: &PersistHandle,
    changes: Vec<PastChange>,
) -> Result<usize, PersistError> {
    let changes = one_a_minute(changes);
    let items: Vec<String> = changes.iter().flat_map(|one| items_of(one.id)).collect();
    let sources = [SHELL_TEXT, OTHERS_DID_NOT];
    let kept = persist.fleet().kept_author_labels(&items, &sources).await?;
    let mut reread = Reread::default();
    for change in &changes {
        let here = tokio::fs::try_exists(&change.checkout).await;
        if here.unwrap_or(false) {
            read_again(persist, change, &kept, &mut reread).await?;
        }
    }
    reread.store(persist).await
}

pub async fn learn_from_past(
    persist: &PersistHandle,
    machine: Uuid,
    now: DateTime<Utc>,
) -> Result<Option<usize>, PersistError> {
    let Some(before) = persist.fleet().past_changes_cursor(machine).await? else {
        return Ok(None);
    };
    let settled = now - Duration::minutes(ROWS_ARE_IN_AFTER_MINUTES);
    let within = (now - Duration::days(PAST_DAYS), settled);
    let read = persist
        .fleet()
        .past_hard_changes(0..before, within, PAGE, false)
        .await?;
    let next = read.last().map(|change| change.id);
    let kept = learn_from(persist, read).await?;
    persist
        .fleet()
        .move_past_changes_cursor(machine, next)
        .await?;
    Ok(next.map(|_| kept))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Recent {
    read_up_to: i64,
    before: Option<i64>,
    newest: i64,
}

impl Recent {
    fn finished(&mut self) {
        self.read_up_to = self.read_up_to.max(self.newest);
        self.before = None;
    }
}

pub async fn learn_from_recent(
    persist: &PersistHandle,
    recent: &mut Recent,
    now: DateTime<Utc>,
) -> Result<bool, PersistError> {
    let settled = now - Duration::minutes(ROWS_ARE_IN_AFTER_MINUTES);
    let within = (now - Duration::days(RECENT_DAYS), settled);
    let ids = recent.read_up_to..recent.before.unwrap_or(i64::MAX);
    let read = persist
        .fleet()
        .past_hard_changes(ids, within, SMALL_PAGE, true)
        .await?;
    let Some((first, last)) = read.first().zip(read.last()) else {
        recent.finished();
        return Ok(true);
    };
    recent.newest = recent.newest.max(first.id);
    recent.before = Some(last.id);
    let kept = learn_from(persist, read).await?;
    if kept > 0 {
        tracing::info!(
            kept,
            "change record: recent changes with a proven author kept"
        );
    }
    Ok(false)
}

#[cfg(test)]
#[path = "author_history_tests.rs"]
mod tests;
