use chrono::{DateTime, Utc};
use serde_json::json;

use super::sources::{self, Failures};
use super::worker::Pass;
use crate::llm::decisions::learning::{NewExample, upsert_examples};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::seed_project;
use crate::store::test_support::TestDb;

fn example(item: &str, session: i64, at: DateTime<Utc>) -> NewExample {
    NewExample {
        point: "a_point".to_owned(),
        variant: "a_point_v1".to_owned(),
        axis: "right".to_owned(),
        item_key: item.to_owned(),
        group_key: item.to_owned(),
        session_id: Some(session),
        decided_at: at,
        available_at: at,
        features: json!({"signal": 0.5}),
        target: "true".to_owned(),
        incumbent: None,
        ask: None,
        writer: "code".to_owned(),
        source: "receipt".to_owned(),
        source_version: 1,
        source_key: item.to_owned(),
    }
}

async fn collect(persist: &PersistHandle) -> Failures {
    let sessions: Vec<i64> = sqlx::query_scalar("SELECT id FROM sessions.sessions ORDER BY id")
        .fetch_all(persist.pool())
        .await
        .unwrap_or_default();
    let examples: Vec<NewExample> = sessions
        .iter()
        .map(|id| example(&format!("case:{id}"), *id, DateTime::UNIX_EPOCH))
        .collect();
    let written = upsert_examples(persist, &examples).await;
    let mut failures = vec!["evidence from another source: it could not be read".to_owned()];
    failures.extend(written.err().map(|error| error.to_string()));
    failures
}

async fn standing(persist: &PersistHandle) -> anyhow::Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM decisions.learning_evidence")
            .fetch_one(persist.pool())
            .await?,
    )
}

#[tokio::test]
async fn a_pass_collects_evidence_and_withdraws_what_no_longer_stands() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let persist = db.persist().await?;
    sqlx::query(
        "INSERT INTO decisions.learning_sources
                (point, source, version, writer, role, observes, reason, whole_point)
         VALUES ('a_point', 'receipt', 1, 'code', 'fit', 'a test event', 'a test', true)",
    )
    .execute(persist.pool())
    .await?;
    let project = seed_project(persist.pool(), "/lessons").await?;
    sqlx::query(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         SELECT gen_random_uuid(), $1, now(), now() FROM generate_series(1, 2)",
    )
    .bind(project)
    .execute(persist.pool())
    .await?;
    sources::install(|persist| Box::pin(collect(persist)));

    let mut first = Pass::default();
    first.collect_evidence(&persist).await;
    assert_eq!(first.errors.len(), 1, "one source failed: {first:?}");
    assert_eq!(first.examples_withdrawn, 0);
    assert_eq!(standing(&persist).await?, 2);

    sqlx::query(
        "WITH batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES ('test', '{}', '{}', 'test') RETURNING id)
         INSERT INTO eval.population_exclusions (session_id, reason, import_batch_id)
         SELECT min(s.id), 'scratch_project', min(batch.id) FROM sessions.sessions s, batch",
    )
    .execute(persist.pool())
    .await?;
    let mut second = Pass::default();
    second.collect_evidence(&persist).await;
    assert_eq!(second.examples_withdrawn, 1);
    assert_eq!(standing(&persist).await?, 1);
    persist.pool().close().await;
    db.cleanup().await
}
