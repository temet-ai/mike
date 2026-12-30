use chrono::{DateTime, Duration, Utc};
use futures::{StreamExt as _, TryStreamExt as _};

use super::carried_out::{CarriedOutRow, of_carried_out};
use super::examples::{
    CARRIED_OUT, MEANT, ON_RETURN, PUT_OFF_CUT, PUT_OFF_PHRASE, SCOPE_OF_A_CUT, SCOPE_OF_A_PHRASE,
    SCORED, SHARE_NAMED, Source, TASK_OF_A_CUT, TASK_OF_A_PHRASE, WENT_ON_ALONE,
};
use super::meant::{MeantRow, of_meant};
use super::pauses::{PauseRow, may_settle, of_pause};
use super::phrases::{PhraseRow, of_phrase};
use super::sync::{rows, stored};
use crate::judge_worker::session_poll::jev::{WholeSession, whole_session};
use crate::llm::decisions::learning::{NewExample, Synced};
use crate::store::persistence::{PersistError, PersistHandle};

const HISTORY: Duration = Duration::days(45);
const LOOKED_AT_AGAIN: Duration = Duration::days(14);
const RARE: Duration = Duration::days(180);
const PHRASES_BACK: Duration = Duration::days(60);
const AT_ONCE: usize = 4;

pub(super) async fn whole_sessions(
    persist: &PersistHandle,
    about: Vec<(i64, DateTime<Utc>)>,
) -> Result<Vec<WholeSession>, PersistError> {
    futures::stream::iter(about)
        .map(|(session, at)| async move {
            whole_session(persist, session, at)
                .await
                .filter(|whole| whole.ledger.is_some())
                .ok_or_else(|| {
                    PersistError::DataInvariant(format!(
                        "session {session} could not be read, so its examples stay as they are"
                    ))
                })
        })
        .buffered(AT_ONCE)
        .try_collect()
        .await
}

async fn since_last_look(
    persist: &PersistHandle,
    source: Source,
    now: DateTime<Utc>,
) -> Result<DateTime<Utc>, PersistError> {
    let was_read: bool = crate::metrics::time_db("point_evidence_was_read", async move {
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM decisions.learning_examples
                             WHERE point = $1 AND source = $2 AND source_version = $3)",
        )
        .bind(source.point)
        .bind(source.name)
        .bind(source.version)
        .fetch_one(persist.pool())
        .await
    })
    .await?;
    Ok(now - if was_read { LOOKED_AT_AGAIN } else { HISTORY })
}

async fn all_stored(
    persist: &PersistHandle,
    sources: &[Source],
    found: &[NewExample],
    since: DateTime<Utc>,
) -> Result<Synced, PersistError> {
    let mut synced = Synced::default();
    for source in sources {
        synced = synced.and(stored(persist, *source, found, since).await?);
    }
    Ok(synced)
}

pub(super) async fn pauses(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Synced, PersistError> {
    let mut paused: Vec<PauseRow> = rows(persist, include_str!("sql/pauses.sql"), since).await?;
    paused.retain(may_settle);
    let about = paused.iter().map(|row| (row.session_id, row.decided_at));
    let wholes = whole_sessions(persist, about.collect()).await?;
    let found: Vec<NewExample> = paused
        .iter()
        .zip(&wholes)
        .flat_map(|(row, whole)| of_pause(row, whole))
        .collect();
    let sources = [ON_RETURN, SCORED, SHARE_NAMED, WENT_ON_ALONE];
    all_stored(persist, &sources, &found, since).await
}

pub(super) async fn found_meanings(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Vec<NewExample>, PersistError> {
    let said: Vec<MeantRow> = rows(persist, include_str!("sql/meant.sql"), since).await?;
    Ok(of_meant(&said))
}

pub(super) async fn meanings(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Synced, PersistError> {
    let found = found_meanings(persist, since).await?;
    stored(persist, MEANT, &found, since).await
}

pub(super) async fn found_replies(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Vec<NewExample>, PersistError> {
    let replied: Vec<CarriedOutRow> =
        rows(persist, include_str!("sql/carried_out.sql"), since).await?;
    Ok(replied.iter().filter_map(of_carried_out).collect())
}

pub(super) async fn replies(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Synced, PersistError> {
    let found = found_replies(persist, since).await?;
    stored(persist, CARRIED_OUT, &found, since).await
}

pub(super) async fn found_phrases(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Vec<NewExample>, PersistError> {
    let settled: Vec<PhraseRow> =
        rows(persist, include_str!("sql/settled_phrases.sql"), since).await?;
    Ok(settled.iter().filter_map(of_phrase).collect())
}

pub(super) async fn phrases(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Synced, PersistError> {
    let found = found_phrases(persist, since).await?;
    let sources = [
        SCOPE_OF_A_PHRASE,
        TASK_OF_A_PHRASE,
        PUT_OFF_PHRASE,
        SCOPE_OF_A_CUT,
        TASK_OF_A_CUT,
        PUT_OFF_CUT,
    ];
    all_stored(persist, &sources, &found, since).await
}

pub(super) async fn sync(
    persist: &PersistHandle,
    now: DateTime<Utc>,
) -> Result<Synced, PersistError> {
    let paused_since = since_last_look(persist, WENT_ON_ALONE, now).await?;
    let replied_since = since_last_look(persist, CARRIED_OUT, now).await?;
    let mut synced = pauses(persist, paused_since).await?;
    synced = synced.and(meanings(persist, now - RARE).await?);
    synced = synced.and(replies(persist, replied_since).await?);
    synced = synced.and(phrases(persist, now - PHRASES_BACK).await?);
    tracing::info!(?synced, "evidence from later messages and events collected");
    Ok(synced)
}

#[cfg(test)]
#[path = "later_tests.rs"]
mod tests;
