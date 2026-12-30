use chrono::{DateTime, Utc};

use super::reviews::{AUTHORED_TOPIC, TAGGED_TOPIC};
use super::sync::{
    AuthoredRow, DeclaredRow, LOOK_BACK, of_authored, of_declared, of_declared_neighbour, rows,
};
use super::{authored_audience, unasked};
use crate::lesson_proposer::{audience_pass, purpose_pick, relate_pick, shape_gate, topic_pick};
use crate::lesson_relations::decide as relation;
use crate::llm::decisions::learning::NewExample;
use crate::llm::decisions::learning::gather::earliest;
use crate::llm::decisions::learning::training_set::Example;
use crate::store::persistence::{PersistError, PersistHandle};

pub(super) async fn authored_rows(
    persist: &PersistHandle,
    source: &str,
    since: DateTime<Utc>,
) -> Result<Vec<AuthoredRow>, PersistError> {
    crate::metrics::time_db("lesson_topics_of_authors", async {
        Ok(sqlx::query_as(include_str!("sql/authored_topics.sql"))
            .bind(since)
            .bind(source)
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

pub(super) async fn found_topics(
    persist: &PersistHandle,
    source: &'static str,
    since: DateTime<Utc>,
) -> Result<Vec<NewExample>, PersistError> {
    let authored = authored_rows(persist, source, since).await?;
    Ok(authored.iter().filter_map(of_authored).collect())
}

pub(super) async fn declared_since(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Vec<DeclaredRow>, PersistError> {
    rows(
        persist,
        include_str!("sql/declared_replacements.sql"),
        since,
    )
    .await
}

pub async fn read_again(
    persist: &PersistHandle,
    wanted: &[Example],
) -> Result<Vec<NewExample>, PersistError> {
    let longest = Utc::now() - LOOK_BACK;
    let of = |points: &[&str]| {
        let first = points
            .iter()
            .filter_map(|point| earliest(wanted, point))
            .min();
        first.map(|at| at.min(longest))
    };
    let mut found = Vec::new();
    if let Some(since) = of(&[topic_pick::POINT]) {
        found.extend(found_topics(persist, AUTHORED_TOPIC, since).await?);
        found.extend(found_topics(persist, TAGGED_TOPIC, since).await?);
    }
    if let Some(since) = of(&[audience_pass::POINT]) {
        found.extend(authored_audience::examples(persist, since).await?);
    }
    if let Some(since) = of(&[relation::POINT, relate_pick::POINT]) {
        let declared = declared_since(persist, since).await?;
        found.extend(declared.iter().filter_map(of_declared));
        found.extend(declared.iter().filter_map(of_declared_neighbour));
    }
    let unasked = [relate_pick::POINT, shape_gate::POINT, purpose_pick::POINT];
    if let Some(since) = of(&unasked) {
        found.extend(unasked::found_since(persist, since).await?);
    }
    Ok(found)
}
