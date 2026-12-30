use chrono::{DateTime, Utc};

use super::filings::{Filed, GuidanceEdit};
use super::reviews::{
    AGENT_DESCRIPTION, FILED_APART, FILED_AS_GUIDANCE, FILED_LATER, LOGGED_AS_PROGRESS,
    TOPIC_TAKEN_OVER,
};
use super::sync::stored;
use super::{filed_examples, filed_later, filings, topic_use};
use crate::lesson_proposer::{purpose_pick, relate_pick, shape_gate};
use crate::llm::decisions::learning::{NewExample, Synced};
use crate::store::persistence::{PersistError, PersistHandle};

const SOURCES: [(&str, &str); 7] = [
    (relate_pick::POINT, FILED_AS_GUIDANCE),
    (relate_pick::POINT, FILED_LATER),
    (relate_pick::POINT, AGENT_DESCRIPTION),
    (shape_gate::POINT, FILED_AS_GUIDANCE),
    (shape_gate::POINT, LOGGED_AS_PROGRESS),
    (purpose_pick::POINT, FILED_APART),
    (purpose_pick::POINT, TOPIC_TAKEN_OVER),
];

fn of_edits(edits: &[GuidanceEdit], filed: &[Filed]) -> Vec<NewExample> {
    let described = filings::agents_described(edits);
    let alone = || filed.iter().filter(|filed| filed.alone);
    alone()
        .filter_map(filed_examples::of_home)
        .chain(alone().filter_map(filed_examples::of_no_persona))
        .chain(alone().filter_map(filed_examples::of_guidance))
        .chain(described.iter().filter_map(filed_examples::of_persona))
        .collect()
}

pub(super) async fn found_since(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Vec<NewExample>, PersistError> {
    let edits = filings::edits(persist, since).await?;
    let filed = filings::still_filed(&edits);
    let mut found = of_edits(&edits, &filed);
    found.extend(filed_later::examples(persist, &filed, since).await?);
    found.extend(filed_examples::progress(persist, since).await?);
    found.extend(topic_use::examples(persist, since).await?);
    Ok(found)
}

pub async fn sync(persist: &PersistHandle, since: DateTime<Utc>) -> Result<Synced, PersistError> {
    let found = found_since(persist, since).await?;
    let mut synced = Synced::default();
    for source in SOURCES {
        synced = synced.and(stored(persist, source, &found, since).await?);
    }
    Ok(synced)
}

#[cfg(test)]
#[path = "unasked_db_tests.rs"]
mod db_tests;
