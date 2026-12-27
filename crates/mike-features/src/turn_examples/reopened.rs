use std::collections::BTreeSet;

use super::earlier::keep;
use super::{
    Candidates, Gathered, POINT, TURNS_AT_ONCE, TurnExampleReport, facts, links, look_at, natural,
    outcomes,
};
use crate::dossier::turn_receipts::EXTRACTOR;
use crate::llm::decisions::learning::{ExampleKey, Synced, withdraw_examples};
use crate::store::persistence::{PersistError, PersistHandle};

const MOST_AT_ONCE: i64 = 500;
const LABELS_HELD: &str = include_str!("labels_held.sql");
const CONTRADICTED_TURNS: &str = concat!(
    include_str!("contradicted_turns.sql"),
    include_str!("standing.sql")
);

type Held = (String, String, String, String, String, i32, String);

struct Sources {
    points: Vec<&'static str>,
    names: Vec<&'static str>,
    versions: Vec<i32>,
}

impl Sources {
    fn of_a_turn() -> Self {
        let of_natural = natural::SOURCES
            .into_iter()
            .filter(|(_, source)| *source != links::SOURCE)
            .map(|(point, source)| (point, source, natural::SOURCE_VERSION));
        let mut all = Self {
            points: Vec::new(),
            names: Vec::new(),
            versions: Vec::new(),
        };
        for (point, name, version) in of_natural.chain([(POINT, EXTRACTOR, facts::SOURCE_VERSION)])
        {
            all.points.push(point);
            all.names.push(name);
            all.versions.push(version);
        }
        all
    }
}

pub(super) type Given = BTreeSet<ExampleKey>;

fn no_longer_given(held: Vec<ExampleKey>, given: &Given) -> Vec<ExampleKey> {
    held.into_iter()
        .filter(|key| !given.contains(key))
        .collect()
}

async fn held_about(
    persist: &PersistHandle,
    turns: &[i64],
) -> Result<Vec<ExampleKey>, PersistError> {
    let sources = Sources::of_a_turn();
    crate::metrics::time_db("turn_examples_labels_held", async move {
        let held: Vec<Held> = sqlx::query_as(LABELS_HELD)
            .bind(sources.points)
            .bind(sources.names)
            .bind(sources.versions)
            .bind(turns)
            .fetch_all(persist.pool())
            .await?;
        Ok(held
            .into_iter()
            .map(
                |(point, variant, axis, item_key, source, source_version, source_key)| ExampleKey {
                    point,
                    variant,
                    axis,
                    item_key,
                    source,
                    source_version,
                    source_key,
                },
            )
            .collect())
    })
    .await
}

pub(super) async fn withdraw(
    persist: &PersistHandle,
    looked_at: &[i64],
    given: &Given,
) -> Result<u64, PersistError> {
    if looked_at.is_empty() {
        return Ok(0);
    }
    let gone = no_longer_given(held_about(persist, looked_at).await?, given);
    if gone.is_empty() {
        return Ok(0);
    }
    withdraw_examples(persist, &gone).await
}

async fn contradicted(persist: &PersistHandle) -> Result<Candidates, PersistError> {
    let sources = Sources::of_a_turn();
    crate::metrics::time_db("turn_examples_contradicted", async move {
        let turns = sqlx::query_as(CONTRADICTED_TURNS)
            .bind(sources.points)
            .bind(sources.names)
            .bind(sources.versions)
            .bind(outcomes::DIRECT)
            .bind(outcomes::READ)
            .bind(MOST_AT_ONCE)
            .fetch_all(persist.pool())
            .await?;
        Ok(Candidates::of(turns))
    })
    .await
}

pub(super) async fn look_again(persist: &PersistHandle) -> Result<Synced, PersistError> {
    let turns = contradicted(persist).await?;
    let mut gathered = Gathered::default();
    let mut seen = TurnExampleReport::default();
    for batch in turns.standing.chunks(TURNS_AT_ONCE) {
        look_at(persist, batch.to_vec(), &mut gathered, &mut seen).await?;
    }
    let kept = keep(persist, &turns.looked_at, gathered).await?;
    if !turns.looked_at.is_empty() {
        tracing::info!(
            turns = turns.looked_at.len(),
            ?kept,
            "labels their newest evidence contradicts were read again"
        );
    }
    Ok(kept)
}

#[cfg(test)]
#[path = "reopened_tests.rs"]
mod tests;
