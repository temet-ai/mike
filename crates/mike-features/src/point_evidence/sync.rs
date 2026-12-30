use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use sqlx::postgres::PgRow;

use super::examples::{
    self, BLIND_REVIEW, BLIND_SOURCES, CALLED_AN_EXCUSE, COMMITTED, DECLARED_TEST, FOLLOWED_UP,
    ISSUE_LANDED, RESTATED, Source, VERSION,
};
use super::later::{self, whole_sessions};
use super::phrases::of_excuse;
use super::rows::{BlindRow, ExcuseRow, LandedRow, ProbeRow, RestatedRow, ReviewedRow};
use crate::dossier::directive_point::state::units;
use crate::llm::decisions::learning::{NewExample, SyncScope, Synced};
use crate::store::persistence::dossier_repo::DossierPersist as _;
use crate::store::persistence::steerer_repo::SteererPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

const LOOK_BACK: Duration = Duration::days(180);
const LONGEST_BEFORE_IT_IS_ASKED: Duration = Duration::days(30);
const RECONCILE_BACK: Duration = Duration::days(2);

pub(super) async fn rows<R>(
    persist: &PersistHandle,
    sql: &'static str,
    since: DateTime<Utc>,
) -> Result<Vec<R>, PersistError>
where
    R: for<'r> sqlx::FromRow<'r, PgRow> + Send + Unpin,
{
    crate::metrics::time_db("point_evidence_rows", async move {
        Ok(sqlx::query_as::<_, R>(sql)
            .bind(since)
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

async fn acted_on(
    persist: &PersistHandle,
    point: &str,
    examples: &[NewExample],
) -> Result<HashMap<(String, String, String), String>, PersistError> {
    let mut items: Vec<String> = examples.iter().map(|e| e.item_key.clone()).collect();
    items.sort_unstable();
    items.dedup();
    if items.is_empty() {
        return Ok(HashMap::new());
    }
    let acted: Vec<(String, String, String, String)> =
        crate::metrics::time_db("point_evidence_acted_on", async move {
            sqlx::query_as(include_str!("sql/acted.sql"))
                .bind(point)
                .bind(items)
                .fetch_all(persist.pool())
                .await
        })
        .await?;
    Ok(acted
        .into_iter()
        .map(|(variant, axis, item, answer)| ((variant, axis, item), answer))
        .collect())
}

pub(super) async fn stored(
    persist: &PersistHandle,
    source: Source,
    found: &[NewExample],
    since: DateTime<Utc>,
) -> Result<Synced, PersistError> {
    let mut of_source: Vec<NewExample> = found
        .iter()
        .filter(|example| example.point == source.point && example.source == source.name)
        .cloned()
        .collect();
    let acted = acted_on(persist, source.point, &of_source).await?;
    for example in &mut of_source {
        let item = (
            example.variant.clone(),
            example.axis.clone(),
            example.item_key.clone(),
        );
        example.incumbent = acted.get(&item).cloned();
    }
    let scope = SyncScope {
        point: source.point.to_owned(),
        source: source.name.to_owned(),
        source_version: source.version,
        since,
    };
    crate::llm::decisions::store(persist)
        .sync_learning_examples(&scope, &of_source)
        .await
}

pub(super) async fn found_probes(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Vec<NewExample>, PersistError> {
    let opened_since = since - LONGEST_BEFORE_IT_IS_ASKED;
    let rows: Vec<ProbeRow> = rows(persist, include_str!("sql/probe.sql"), opened_since).await?;
    Ok(rows.iter().flat_map(examples::of_probe).collect())
}

async fn probes(persist: &PersistHandle, since: DateTime<Utc>) -> Result<Synced, PersistError> {
    let found = found_probes(persist, since).await?;
    let mut synced = stored(persist, COMMITTED, &found, since).await?;
    synced = synced.and(stored(persist, FOLLOWED_UP, &found, since).await?);
    Ok(synced.and(stored(persist, DECLARED_TEST, &found, since).await?))
}

pub(super) async fn found_directives(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Vec<NewExample>, PersistError> {
    let rows: Vec<RestatedRow> = rows(persist, include_str!("sql/restated.sql"), since).await?;
    let mut sessions: Vec<i64> = rows.iter().map(|row| row.session_id).collect();
    sessions.sort_unstable();
    sessions.dedup();
    let sources = persist.dossier().load_directive_sources(&sessions).await?;
    let said = units(&sources);
    Ok(rows
        .iter()
        .flat_map(|row| examples::of_restated(row, &said))
        .collect())
}

pub(super) async fn found_excuses(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Vec<NewExample>, PersistError> {
    let rows: Vec<ExcuseRow> = rows(persist, include_str!("sql/excuse.sql"), since).await?;
    Ok(rows.iter().filter_map(of_excuse).collect())
}

pub(super) async fn found_reviews(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Vec<NewExample>, PersistError> {
    let rows: Vec<ReviewedRow> =
        rows(persist, include_str!("sql/reviewed_turns.sql"), since).await?;
    Ok(rows.iter().filter_map(examples::of_review).collect())
}

async fn sessions(persist: &PersistHandle, since: DateTime<Utc>) -> Result<Synced, PersistError> {
    let rows: Vec<LandedRow> =
        rows(persist, include_str!("sql/own_issue_landed.sql"), since).await?;
    let about = rows.iter().map(|row| (row.session_id, row.decided_at));
    let wholes = whole_sessions(persist, about.collect()).await?;
    let found: Vec<NewExample> = rows
        .iter()
        .zip(&wholes)
        .filter_map(|(row, whole)| examples::of_landed(row, whole))
        .collect();
    stored(persist, ISSUE_LANDED, &found, since).await
}

async fn checked_points(persist: &PersistHandle) -> Result<Vec<(String, String)>, PersistError> {
    crate::metrics::time_db("blind_check_points", async move {
        Ok(sqlx::query_as(
            "SELECT DISTINCT point, source FROM decisions.learning_sources
              WHERE source = ANY($1) ORDER BY point, source",
        )
        .bind(BLIND_SOURCES.map(str::to_owned).to_vec())
        .fetch_all(persist.pool())
        .await?)
    })
    .await
}

async fn blind_examples(
    persist: &PersistHandle,
    (point, source): (String, String),
    found: &[NewExample],
    since: DateTime<Utc>,
) -> Result<Synced, PersistError> {
    let of_point: Vec<NewExample> = found
        .iter()
        .filter(|example| example.point == point && example.source == source)
        .cloned()
        .collect();
    let scope = SyncScope {
        point,
        source,
        source_version: VERSION,
        since,
    };
    crate::llm::decisions::store(persist)
        .sync_learning_examples(&scope, &of_point)
        .await
}

async fn confirm_effects(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<u64, PersistError> {
    crate::metrics::time_db("point_evidence_confirm_effects", async move {
        Ok(sqlx::query(include_str!("sql/confirm_effects.sql"))
            .bind(since)
            .execute(persist.pool())
            .await?
            .rows_affected())
    })
    .await
}

pub async fn sync_behavior_examples(persist: &PersistHandle) -> Result<Synced, PersistError> {
    let now = Utc::now();
    let since = now - LOOK_BACK;
    persist
        .steerer()
        .drop_excused_findings_since(now - RECONCILE_BACK)
        .await?;
    confirm_effects(persist, now - RECONCILE_BACK).await?;
    let mut synced = probes(persist, since).await?;
    for (source, found) in [
        (RESTATED, found_directives(persist, since).await?),
        (CALLED_AN_EXCUSE, found_excuses(persist, since).await?),
        (BLIND_REVIEW, found_reviews(persist, since).await?),
    ] {
        synced = synced.and(stored(persist, source, &found, since).await?);
    }
    synced = synced.and(sessions(persist, since).await?);
    Ok(synced.and(later::sync(persist, now).await?))
}

pub async fn sync_blind_examples(persist: &PersistHandle) -> Result<Synced, PersistError> {
    let since = Utc::now() - LOOK_BACK;
    super::blind::store_all_ready(persist).await?;
    super::blind::observe_again(persist).await?;
    let rows: Vec<BlindRow> = rows(persist, include_str!("sql/blind_answers.sql"), since).await?;
    let found: Vec<NewExample> = rows.iter().filter_map(examples::of_blind_check).collect();
    let mut synced = Synced::default();
    for checked in checked_points(persist).await? {
        synced = synced.and(blind_examples(persist, checked, &found, since).await?);
    }
    Ok(synced)
}

#[cfg(test)]
#[path = "effects_tests.rs"]
mod effects_tests;

#[cfg(test)]
#[path = "origins_tests.rs"]
mod origins_tests;
