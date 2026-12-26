use chrono::{Duration, TimeZone as _, Utc};
use serde_json::json;

use super::{NewExample, SyncScope, Synced, upsert_examples};
use crate::llm::decisions::store;
use crate::store::persistence::test_support::TestDb;

fn example(point: &str, item: &str, target: &str) -> anyhow::Result<NewExample> {
    let decided_at = Utc
        .with_ymd_and_hms(2026, 12, 1, 9, 0, 0)
        .single()
        .ok_or_else(|| anyhow::anyhow!("a real time"))?;
    Ok(NewExample {
        point: point.to_owned(),
        variant: "v1".to_owned(),
        axis: "right".to_owned(),
        item_key: item.to_owned(),
        group_key: format!("task:{item}"),
        session_id: None,
        decided_at,
        available_at: decided_at + Duration::hours(1),
        features: json!({"age": 1.5, "count": 2}),
        target: target.to_owned(),
        incumbent: Some("true".to_owned()),
        ask: None,
        writer: "code".to_owned(),
        source: "receipt".to_owned(),
        source_version: 1,
        source_key: format!("event:{item}"),
    })
}

fn synced(added: u64, revised: u64, withdrawn: u64, unchanged: u64) -> Synced {
    Synced {
        added,
        revised,
        withdrawn,
        unchanged,
        refused: 0,
    }
}

async fn counted(
    persist: &crate::store::persistence::PersistHandle,
    point: &str,
) -> Vec<(String, String)> {
    sqlx::query_as(
        "SELECT item_key, target FROM decisions.learning_evidence WHERE point = $1 ORDER BY item_key",
    )
    .bind(point)
    .fetch_all(persist.pool())
    .await
    .unwrap_or_default()
}

#[tokio::test]
async fn sync_corrected_and_missing_evidence_revises_and_withdraws_once() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire().await?;
    let persist = db.persist().await?;
    let point = "learning_sync_test";
    sqlx::query(
        "INSERT INTO decisions.learning_sources (point, source, version, writer, role, observes, reason)
         VALUES ($1, 'receipt', 1, 'code', 'fit', 'a test event', 'a test')
         ON CONFLICT DO NOTHING",
    )
    .bind(point)
    .execute(persist.pool())
    .await?;
    let first = [example(point, "a", "true")?, example(point, "b", "false")?];
    let scope = SyncScope {
        point: point.to_owned(),
        source: "receipt".to_owned(),
        source_version: 1,
        since: first[0].decided_at - Duration::days(1),
    };
    let decisions = store(&persist);

    assert_eq!(
        decisions.sync_learning_examples(&scope, &first).await?,
        synced(2, 0, 0, 0)
    );
    assert_eq!(
        decisions.sync_learning_examples(&scope, &first).await?,
        synced(0, 0, 0, 2)
    );

    let corrected = [example(point, "a", "false")?];
    assert_eq!(
        decisions.sync_learning_examples(&scope, &corrected).await?,
        synced(0, 1, 1, 0)
    );
    assert_eq!(
        decisions.sync_learning_examples(&scope, &corrected).await?,
        synced(0, 0, 0, 1)
    );
    assert_eq!(
        counted(&persist, point).await,
        [("a".to_owned(), "false".to_owned())]
    );

    assert_eq!(
        upsert_examples(&persist, &first[1..]).await?,
        synced(0, 1, 0, 0)
    );
    assert_eq!(counted(&persist, point).await.len(), 2);

    sqlx::query("UPDATE decisions.learning_sources SET version = 2 WHERE point = $1")
        .bind(point)
        .execute(persist.pool())
        .await?;
    assert!(counted(&persist, point).await.is_empty());

    let changed =
        sqlx::query("UPDATE decisions.learning_examples SET target = 'x' WHERE point = $1")
            .bind(point)
            .execute(persist.pool())
            .await;
    assert!(changed.is_err_and(|error| error.to_string().contains("insert the next revision")));
    db.cleanup().await
}

#[tokio::test]
async fn evidence_from_a_source_nobody_allowed_does_not_count() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire().await?;
    let persist = db.persist().await?;
    let point = "learning_unlisted_test";
    upsert_examples(&persist, &[example(point, "a", "true")?]).await?;

    assert!(counted(&persist, point).await.is_empty());
    db.cleanup().await
}
