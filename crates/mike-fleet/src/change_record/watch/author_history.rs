use std::collections::BTreeSet;

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::author_evidence;
use super::git::Git;
use super::naming::{around, look};
use super::record::{Burst, Changed, Unnamed, Windows};
use crate::change_record::placed::Placed;
use crate::store::persistence::change_record::past_changes::PastChange;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

const READ_AT_ONCE: i64 = 200;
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

async fn example_from(
    persist: &PersistHandle,
    change: &PastChange,
) -> Result<Option<crate::llm::decisions::learning::NewExample>, PersistError> {
    let git = Git::new(change.checkout.clone());
    let burst = burst_of(change);
    let around = around(persist, &git, &burst).await?;
    let Some(unnamed) = burst.changes.first() else {
        return Ok(None);
    };
    let look = look(persist, &git, unnamed, &burst, &around).await?;
    Ok(look
        .proven
        .as_ref()
        .and_then(|facts| author_evidence::example(change.id, &look.who, facts)))
}

pub async fn learn_from_past(
    persist: &PersistHandle,
    machine: Uuid,
    now: DateTime<Utc>,
) -> Result<Option<usize>, PersistError> {
    let Some(before) = persist.fleet().past_changes_cursor(machine).await? else {
        return Ok(None);
    };
    let read = persist
        .fleet()
        .past_hard_changes(before, now, READ_AT_ONCE)
        .await?;
    let next = read.last().map(|change| change.id);
    let mut examples = Vec::new();
    for change in one_a_minute(read) {
        let here = tokio::fs::try_exists(&change.checkout).await;
        if !here.unwrap_or(false) {
            continue;
        }
        examples.extend(example_from(persist, &change).await?);
    }
    let kept = examples.len();
    author_evidence::keep(persist, examples).await?;
    persist
        .fleet()
        .move_past_changes_cursor(machine, next)
        .await?;
    Ok(next.map(|_| kept))
}

#[cfg(test)]
#[path = "author_history_tests.rs"]
mod tests;
