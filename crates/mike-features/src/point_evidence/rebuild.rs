use chrono::{DateTime, Utc};
use serde_json::Value;

use super::examples::{ON_RETURN, SCORED, SHARE_NAMED, Source, WENT_ON_ALONE};
use super::pauses;
use crate::judge_worker::session_poll::jev::questions::{OUTCOME, QUALITY};
use crate::judge_worker::session_poll::jev::whole_session;
use crate::llm::decisions::learning::hydrate::{Rebuilder, Rebuilding};
use crate::store::persistence::{PersistError, PersistHandle};

fn next_turn_in(source_key: &str) -> Option<i64> {
    source_key.strip_prefix("turn:")?.parse().ok()
}

async fn pause_before(
    persist: &PersistHandle,
    next_turn: i64,
) -> Result<Option<(i64, DateTime<Utc>)>, PersistError> {
    crate::metrics::time_db("point_evidence_pause_before", async move {
        Ok(sqlx::query_as(include_str!("sql/pause_before.sql"))
            .bind(next_turn)
            .fetch_optional(persist.pool())
            .await?)
    })
    .await
}

async fn asked_at_the_pause(
    persist: &PersistHandle,
    source_key: &str,
    question: &str,
) -> Result<Option<Value>, PersistError> {
    let Some(next_turn) = next_turn_in(source_key) else {
        return Ok(None);
    };
    let Some((session, at)) = pause_before(persist, next_turn).await? else {
        return Ok(None);
    };
    let whole = whole_session(persist, session, at).await;
    Ok(whole
        .filter(pauses::is_whole)
        .map(|whole| pauses::text_of(&whole, question)))
}

fn outcome<'a>(persist: &'a PersistHandle, source_key: &'a str) -> Rebuilding<'a> {
    Box::pin(asked_at_the_pause(persist, source_key, OUTCOME))
}

fn quality<'a>(persist: &'a PersistHandle, source_key: &'a str) -> Rebuilding<'a> {
    Box::pin(asked_at_the_pause(persist, source_key, QUALITY))
}

const fn rebuilder(
    source: Source,
    rebuild: for<'a> fn(&'a PersistHandle, &'a str) -> Rebuilding<'a>,
) -> Rebuilder {
    Rebuilder {
        source: source.name,
        source_version: source.version,
        rebuild,
    }
}

pub fn rebuilders() -> Vec<Rebuilder> {
    vec![
        rebuilder(WENT_ON_ALONE, outcome),
        rebuilder(ON_RETURN, outcome),
        rebuilder(SCORED, quality),
        rebuilder(SHARE_NAMED, quality),
    ]
}

#[cfg(test)]
#[path = "rebuild_tests.rs"]
mod tests;
