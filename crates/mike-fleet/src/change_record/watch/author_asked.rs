use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use super::author_evidence::Reread;
use super::author_history::ROWS_ARE_IN_AFTER_MINUTES;
use super::author_jev::{POINT, QUESTION_SET, UNKNOWN, WHO, change_key, key};
use super::author_standing::SecondLook;
use super::author_whole::Wrote;
use super::git::Git;
use super::naming::{around, look};
use super::record::{Burst, Changed, Unnamed, Windows};
use crate::change_record::placed::Placed;
use crate::llm::decisions::learning::{NewExample, made_from, origin_there};
use crate::store::persistence::change_record::asked_changes::{AskedChange, KeptLabel, ReadUpTo};
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const LATE_TEXT: &str = "late_text";
const VERSION: i32 = 1;
const READ_AT_ONCE: i64 = 50;
const LOOK_BACK_DAYS: i64 = 3;

pub fn offered(asked: &AskedChange) -> Vec<i64> {
    let options = asked.offered.as_ref().and_then(Value::as_array);
    options
        .into_iter()
        .flatten()
        .filter_map(|option| option.as_str()?.strip_prefix('s')?.parse().ok())
        .collect()
}

pub fn example(asked: &AskedChange, wrote: Wrote) -> Option<NewExample> {
    let sessions = offered(asked);
    let is_offered = sessions.contains(&wrote.session);
    if sessions.is_empty() {
        return None;
    }
    let features = asked.features.clone().filter(Value::is_object)?;
    let stranger = (!is_offered).then_some(&wrote.session);
    let origins = sessions
        .iter()
        .chain(stranger)
        .map(|one| origin_there("session", one))
        .chain([origin_there("tool_use", wrote.tool_use_id)]);
    Some(NewExample {
        point: POINT.to_owned(),
        variant: QUESTION_SET.to_owned(),
        axis: WHO.to_owned(),
        item_key: change_key(asked.change_event_id),
        group_key: format!("session:{}", wrote.session),
        session_id: Some(wrote.session),
        decided_at: asked.decided_at?,
        available_at: asked.settled_at + Duration::minutes(ROWS_ARE_IN_AFTER_MINUTES),
        features,
        target: if is_offered {
            key(wrote.session)
        } else {
            UNKNOWN.to_owned()
        },
        incumbent: asked.incumbent.clone(),
        ask: Some(made_from(json!({}), origins)),
        writer: "session".to_owned(),
        source: LATE_TEXT.to_owned(),
        source_version: VERSION,
        source_key: format!("tool_use:{}", wrote.tool_use_id),
    })
}

fn burst_of(asked: &AskedChange, path: &str) -> Burst {
    Burst {
        windows: Windows {
            edits_from: asked.edits_from,
            shells_from: asked.shells_from,
            changed_at: asked.changed_at,
        },
        placed: Placed::read_later(None),
        changes: vec![Unnamed {
            id: asked.change_event_id,
            change: Changed::File {
                path: path.to_owned(),
                before_sha: asked.before_sha.clone(),
                after_sha: asked.after_sha.clone(),
            },
            owner: None,
        }],
    }
}

async fn read_again(
    persist: &PersistHandle,
    asked: &AskedChange,
    kept: &[KeptLabel],
    reread: &mut Reread,
) -> Result<(), PersistError> {
    let is_kept = kept
        .iter()
        .any(|label| label.item_key == change_key(asked.change_event_id));
    let wanted = asked.after_sha.is_some() && (asked.has_a_write || is_kept);
    let Some(path) = asked.path.as_deref().filter(|_| wanted) else {
        return Ok(());
    };
    let is_here = tokio::fs::try_exists(&asked.checkout).await;
    if !is_here.unwrap_or(false) {
        return Ok(());
    }
    let git = Git::new(asked.checkout.clone());
    let burst = burst_of(asked, path);
    let around = around(persist, &git, &burst).await?;
    let Some(unnamed) = burst.changes.first() else {
        return Ok(());
    };
    let look = look(persist, &git, unnamed, &burst, &around).await?;
    let Some(seen) = SecondLook::of(persist, &git, (&burst, &around, &look)).await? else {
        return Ok(());
    };
    let item = change_key(asked.change_event_id);
    let of_change = kept.iter().filter(|label| label.item_key == item);
    let refuted = seen.refuted(persist, of_change).await?;
    reread.add(seen.wrote.and_then(|wrote| example(asked, wrote)), refuted);
    Ok(())
}

pub fn start(now: DateTime<Utc>) -> ReadUpTo {
    (now - Duration::days(LOOK_BACK_DAYS), 0)
}

pub async fn learn_from_asked(
    persist: &PersistHandle,
    machine: Uuid,
    read_up_to: ReadUpTo,
    now: DateTime<Utc>,
) -> Result<Option<ReadUpTo>, PersistError> {
    let until = now - Duration::minutes(ROWS_ARE_IN_AFTER_MINUTES);
    let page = persist
        .fleet()
        .asked_changes(machine, QUESTION_SET, read_up_to, until, READ_AT_ONCE)
        .await?;
    let Some(last) = page.last() else {
        return Ok(None);
    };
    let next = (last.settled_at, last.change_event_id);
    let items: Vec<String> = page
        .iter()
        .map(|one| change_key(one.change_event_id))
        .collect();
    let kept = persist
        .fleet()
        .kept_author_labels(&items, &[LATE_TEXT])
        .await?;
    let mut reread = Reread::default();
    for one in &page {
        read_again(persist, one, &kept, &mut reread).await?;
    }
    let asked = page.iter().filter(|one| one.decided_at.is_some()).count();
    let kept = reread.store(persist).await?;
    if asked > 0 {
        tracing::info!(
            asked,
            kept,
            "change record: authors proven after mike was asked"
        );
    }
    Ok(Some(next))
}

#[cfg(test)]
#[path = "author_asked_tests.rs"]
mod tests;
