use chrono::{DateTime, Utc};

use super::natural::Natural;
use super::{
    Candidates, Gathered, TURNS_AT_ONCE, TurnExampleReport, facts, look_at, natural, outcomes,
};
use crate::llm::decisions::learning::{ExampleKey, Synced, upsert_examples, withdraw_examples};
use crate::store::persistence::{PersistError, PersistHandle};

const A_PASS: usize = 8_000;
const LOOKED_AT_ONCE: i64 = 500;
const EARLIER_TURNS: &str = concat!(
    include_str!("earlier_turns.sql"),
    include_str!("standing.sql")
);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EarlierTurns {
    pub looked_at: usize,
    pub read: usize,
    pub kept: Synced,
    pub is_done: bool,
}

fn job() -> String {
    format!(
        "turn_examples/{}/{}/{}",
        facts::SOURCE_VERSION,
        natural::SOURCE_VERSION,
        outcomes::RULES_REVISION
    )
}

async fn starts_before(persist: &PersistHandle, job: &str) -> Result<Option<i64>, PersistError> {
    crate::metrics::time_db("turn_examples_earlier_place", async move {
        let place: Option<(i64, bool)> = sqlx::query_as(
            "SELECT before_id, done FROM decisions.capture_backfills WHERE job = $1",
        )
        .bind(job)
        .fetch_optional(persist.pool())
        .await?;
        Ok(match place {
            Some((_, true)) => None,
            Some((before, false)) => Some(before),
            None => Some(i64::MAX),
        })
    })
    .await
}

struct Place {
    before: i64,
    is_done: bool,
    read: usize,
    added: u64,
}

async fn save(persist: &PersistHandle, job: &str, place: Place) -> Result<(), PersistError> {
    crate::metrics::time_db("turn_examples_earlier_save", async move {
        sqlx::query(include_str!("earlier_place.sql"))
            .bind(job)
            .bind(place.before)
            .bind(place.is_done)
            .bind(i64::try_from(place.read).unwrap_or(i64::MAX))
            .bind(i64::try_from(place.added).unwrap_or(i64::MAX))
            .execute(persist.pool())
            .await?;
        Ok(())
    })
    .await
}

#[derive(Debug, PartialEq, Eq)]
struct Page {
    lowest: i64,
    looked_at: usize,
    standing: Vec<(i64, String)>,
}

impl Page {
    fn of(rows: Vec<(i64, Option<String>)>) -> Option<Self> {
        Some(Self {
            lowest: rows.iter().map(|(turn, _)| *turn).min()?,
            looked_at: rows.len(),
            standing: Candidates::of(rows).standing,
        })
    }
}

async fn page_before(
    persist: &PersistHandle,
    since: DateTime<Utc>,
    before: i64,
) -> Result<Option<Page>, PersistError> {
    crate::metrics::time_db("turn_examples_earlier_turns", async move {
        let rows = sqlx::query_as(EARLIER_TURNS)
            .bind(since)
            .bind(before)
            .bind(LOOKED_AT_ONCE)
            .fetch_all(persist.pool())
            .await?;
        Ok(Page::of(rows))
    })
    .await
}

fn weaker_labels_replaced(natural: &Natural) -> Vec<ExampleKey> {
    natural
        .examples
        .iter()
        .filter(|example| example.source == outcomes::DIRECT)
        .map(|example| ExampleKey {
            source: outcomes::READ.to_owned(),
            ..example.key()
        })
        .collect()
}

async fn keep(persist: &PersistHandle, gathered: Gathered) -> Result<Synced, PersistError> {
    let replaced = weaker_labels_replaced(&gathered.natural);
    let mut examples = gathered.settled;
    examples.extend(gathered.natural.examples);
    if examples.is_empty() {
        return Ok(Synced::default());
    }
    let kept = upsert_examples(persist, &examples).await?;
    if replaced.is_empty() {
        return Ok(kept);
    }
    let withdrawn = withdraw_examples(persist, &replaced).await?;
    Ok(Synced { withdrawn, ..kept })
}

pub async fn look_back(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<EarlierTurns, PersistError> {
    let job = job();
    let mut pass = EarlierTurns::default();
    let Some(mut before) = starts_before(persist, &job).await? else {
        pass.is_done = true;
        return Ok(pass);
    };
    while pass.looked_at < A_PASS && !pass.is_done {
        let page = page_before(persist, since, before).await?;
        pass.is_done = page.is_none();
        let standing = page.map_or_else(Vec::new, |page| {
            before = page.lowest;
            pass.looked_at += page.looked_at;
            page.standing
        });
        let mut gathered = Gathered::default();
        let mut seen = TurnExampleReport::default();
        for batch in standing.chunks(TURNS_AT_ONCE) {
            look_at(persist, batch.to_vec(), &mut gathered, &mut seen).await?;
        }
        let kept = keep(persist, gathered).await?;
        let place = Place {
            before,
            is_done: pass.is_done,
            read: standing.len(),
            added: kept.added,
        };
        save(persist, &job, place).await?;
        pass.read += standing.len();
        pass.kept = pass.kept.and(kept);
    }
    tracing::info!(
        looked_at = pass.looked_at,
        turns = pass.read,
        kept = ?pass.kept,
        is_done = pass.is_done,
        "earlier turns read for evidence"
    );
    Ok(pass)
}

#[cfg(test)]
#[path = "earlier_tests.rs"]
mod tests;
