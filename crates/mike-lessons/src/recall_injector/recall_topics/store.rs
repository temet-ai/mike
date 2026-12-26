use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use tokio::sync::mpsc::{self, UnboundedReceiver};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use super::{Accepted, CAPACITY, RecallTopics, TopicRow};
use crate::change_feed::ChangeFeed;
use crate::recall_injector::topic::QUESTION_SET;
use crate::state::AppState;
use crate::store::persistence::project_state::refresh::{
    Checkpoint, RECALL_TOPICS, follow_generation, generation_subscription, initial_load,
};
use crate::store::persistence::{PersistError, PersistHandle};

const BATCH: usize = 64;

const LIVE_ROWS: &str = "SELECT project_id, topic, mapped, seen_at
   FROM memory.recall_topics
  WHERE seen_at > now() - interval '24 hours'
    AND (mapped IS NOT NULL OR seen_at > now() - interval '1 hour')
    AND policy = $2
  ORDER BY seen_at DESC
  LIMIT $1";

const UPSERT: &str = "INSERT INTO memory.recall_topics (project_id, topic, mapped, seen_at, policy)
 SELECT u.project_id, u.topic, u.mapped, u.seen_at, $5
   FROM UNNEST($1::bigint[], $2::text[], $3::text[], $4::timestamptz[])
        AS u(project_id, topic, mapped, seen_at)
  WHERE EXISTS (SELECT 1 FROM projects.projects p WHERE p.id = u.project_id)
 ON CONFLICT (project_id, topic) DO UPDATE
    SET mapped = EXCLUDED.mapped, seen_at = EXCLUDED.seen_at, policy = EXCLUDED.policy
  WHERE memory.recall_topics.seen_at <= EXCLUDED.seen_at";

const DELETE_EXPIRED: &str = "DELETE FROM memory.recall_topics
  WHERE project_id = ANY($1::bigint[])
    AND (seen_at <= now() - interval '24 hours'
         OR (mapped IS NULL AND seen_at <= now() - interval '1 hour'))";

pub async fn live_rows(persist: &PersistHandle) -> Result<Vec<TopicRow>, PersistError> {
    let limit = i64::try_from(CAPACITY).unwrap_or(i64::MAX);
    let rows: Vec<(i64, String, Option<String>, DateTime<Utc>)> = sqlx::query_as(LIVE_ROWS)
        .bind(limit)
        .bind(QUESTION_SET)
        .fetch_all(persist.pool())
        .await?;
    Ok(rows
        .into_iter()
        .map(|(project_id, topic, mapped, seen_at)| TopicRow {
            project_id,
            topic,
            mapped,
            seen_at,
        })
        .collect())
}

pub async fn reload(persist: &PersistHandle) -> Result<(), PersistError> {
    let rows = live_rows(persist).await?;
    persist.memo::<RecallTopics>().replace(rows, Utc::now());
    Ok(())
}

pub async fn commit(persist: &PersistHandle, rows: &[TopicRow]) -> Result<(), PersistError> {
    let mut tx = persist.pool().begin().await?;
    sqlx::query(UPSERT)
        .bind(rows.iter().map(|row| row.project_id).collect::<Vec<_>>())
        .bind(rows.iter().map(|row| row.topic.clone()).collect::<Vec<_>>())
        .bind(
            rows.iter()
                .map(|row| row.mapped.clone())
                .collect::<Vec<_>>(),
        )
        .bind(rows.iter().map(|row| row.seen_at).collect::<Vec<_>>())
        .bind(QUESTION_SET)
        .execute(&mut *tx)
        .await?;
    let mut projects: Vec<i64> = rows.iter().map(|row| row.project_id).collect();
    projects.sort_unstable();
    projects.dedup();
    sqlx::query(DELETE_EXPIRED)
        .bind(projects)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

fn latest_per_key(batch: Vec<Accepted>) -> Vec<Accepted> {
    let mut latest: HashMap<(i64, String), Accepted> = HashMap::new();
    for accepted in batch {
        let key = (accepted.row.project_id, accepted.row.topic.clone());
        match latest.get(&key) {
            Some(kept) if kept.seq > accepted.seq => {}
            _ => {
                latest.insert(key, accepted);
            }
        }
    }
    latest.into_values().collect()
}

async fn write_batch(persist: &PersistHandle, topics: &RecallTopics, batch: Vec<Accepted>) {
    let batch = latest_per_key(batch);
    let rows: Vec<TopicRow> = batch.iter().map(|accepted| accepted.row.clone()).collect();
    if let Err(error) = commit(persist, &rows).await {
        tracing::error!(%error, rows = rows.len(), "recall topics: could not commit accepted topics");
    }
    let done: Vec<(i64, String, u64)> = batch
        .into_iter()
        .map(|accepted| (accepted.row.project_id, accepted.row.topic, accepted.seq))
        .collect();
    topics.committed(&done);
}

async fn run_writer(
    persist: PersistHandle,
    topics: Arc<RecallTopics>,
    mut accepted: UnboundedReceiver<Accepted>,
    shutdown: CancellationToken,
) {
    let mut batch = Vec::with_capacity(BATCH);
    loop {
        tokio::select! {
            biased;
            () = shutdown.cancelled() => break,
            received = accepted.recv_many(&mut batch, BATCH) => {
                if received == 0 {
                    return;
                }
                write_batch(&persist, &topics, std::mem::take(&mut batch)).await;
            }
        }
    }
    while let Ok(left) = accepted.try_recv() {
        batch.push(left);
    }
    if !batch.is_empty() {
        write_batch(&persist, &topics, batch).await;
    }
}

pub async fn start_with(
    persist: &PersistHandle,
    feed: ChangeFeed,
    tracker: &TaskTracker,
    shutdown: CancellationToken,
) {
    let topics = persist.memo::<RecallTopics>();
    let (writer, accepted) = mpsc::unbounded_channel();
    if !topics.attach_writer(writer) {
        return;
    }
    let dirty = generation_subscription(&feed);
    let checkpoint = initial_load(persist, RECALL_TOPICS, || reload(persist))
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "recall topics: initial load failed; follower will retry");
            Checkpoint::pending(RECALL_TOPICS)
        });
    tracker.spawn(run_writer(
        persist.clone(),
        topics,
        accepted,
        shutdown.clone(),
    ));
    let refreshing = persist.clone();
    tokio::spawn(async move {
        follow_generation(
            refreshing.clone(),
            feed,
            dirty,
            checkpoint,
            shutdown,
            || {
                let persist = refreshing.clone();
                async move { reload(&persist).await }
            },
        )
        .await;
    });
}

pub async fn start(state: &AppState) {
    let Some(persist) = state.persist.as_ref() else {
        return;
    };
    start_with(
        persist,
        state.change_feed.clone(),
        &state.tracker,
        state.shutdown(),
    )
    .await;
}
