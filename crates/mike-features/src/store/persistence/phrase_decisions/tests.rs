use chrono::{Duration, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;

use super::FindingInForce;
use crate::analysis::phrase_point::refined::{DecidedFinding, SettledBy};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::steerer_repo::SteererPersist as _;
use crate::store::persistence::test_support::acquire_ephemeral_db;

fn finding(start: i64, kept: bool) -> DecidedFinding {
    DecidedFinding {
        category: "avoiding_work",
        analyzer: "avoiding_work".to_owned(),
        matched_text: "for now".to_owned(),
        match_start: start,
        match_end: start + 7,
        advice: "do it".to_owned(),
        kept,
        decided_by: SettledBy::Answer,
        written_as: "own_words",
        other_hits: 3,
        found_at: Utc::now(),
    }
}

fn in_force(match_start: i32, kept: bool) -> FindingInForce {
    FindingInForce {
        category: "avoiding_work".to_owned(),
        match_start,
        kept,
    }
}

async fn decided(
    persist: &PersistHandle,
    record: i64,
    rows: &[DecidedFinding],
) -> anyhow::Result<Vec<FindingInForce>> {
    let store = persist.steerer();
    let mut found = store.store_phrase_decisions(77, Some(record), rows).await?;
    found.sort_by_key(|finding| finding.match_start);
    Ok(found)
}

async fn stored_whole(pool: &PgPool) -> anyhow::Result<Vec<Value>> {
    Ok(
        sqlx::query_scalar("SELECT to_jsonb(d) FROM requests.diagnostics d ORDER BY d.id")
            .fetch_all(pool)
            .await?,
    )
}

async fn restored(pool: &PgPool) -> anyhow::Result<Vec<bool>> {
    Ok(
        sqlx::query_scalar("SELECT restored FROM requests.restore_findings()")
            .fetch_all(pool)
            .await?,
    )
}

async fn seed(pool: &PgPool) -> anyhow::Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(include_str!("fixture.sql"))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

#[tokio::test]
async fn a_replay_with_another_answer_changes_neither_the_decision_nor_the_findings()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let pool = persist.pool();
    seed(pool).await?;
    let first = vec![in_force(10, true), in_force(40, false)];
    let opposite = [finding(10, false), finding(40, true)];
    let given = decided(&persist, 5, &[finding(10, true), finding(40, false)]).await?;
    assert_eq!(given, first);
    let after_the_first = stored_whole(pool).await?;
    assert_eq!(after_the_first.len(), 1);
    assert_eq!(after_the_first[0]["match_range"], json!([10, 17]));
    assert_eq!(decided(&persist, 6, &opposite).await?, first);
    assert_eq!(stored_whole(pool).await?, after_the_first);
    persist
        .steerer()
        .mark_findings_delivered(77, Some(78))
        .await?;
    let stored: Vec<(i32, bool, i64, Option<i64>)> = sqlx::query_as(
        "SELECT match_start, kept, record_id, delivered_request_id
           FROM requests.diagnostic_decisions WHERE request_id = 77 ORDER BY match_start",
    )
    .fetch_all(pool)
    .await?;
    assert_eq!(stored, vec![(10, true, 5, Some(78)), (40, false, 5, None)]);
    pool.close().await;
    db.cleanup().await
}

#[tokio::test]
async fn a_withdrawn_finding_comes_back_exactly_as_it_was_and_stays() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let pool = persist.pool();
    seed(pool).await?;
    let before = stored_whole(pool).await?;
    decided(&persist, 5, &[finding(10, false), finding(40, false)]).await?;
    assert!(stored_whole(pool).await?.is_empty());
    assert_eq!(restored(pool).await?, vec![true, true]);
    assert_eq!(stored_whole(pool).await?, before);
    let since = Utc::now() - Duration::days(1);
    let dropped = persist.steerer().drop_excused_findings_since(since).await?;
    assert_eq!(dropped, 0);
    let replayed = decided(&persist, 6, &[finding(10, false)]).await?;
    assert_eq!(replayed, vec![in_force(10, true), in_force(40, true)]);
    assert_eq!(stored_whole(pool).await?, before);
    assert!(restored(pool).await?.is_empty());
    pool.close().await;
    db.cleanup().await
}

#[tokio::test]
async fn a_finding_captured_again_since_is_not_replaced_by_the_old_one() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let pool = persist.pool();
    seed(pool).await?;
    decided(&persist, 5, &[finding(10, true), finding(40, false)]).await?;
    sqlx::query(
        "INSERT INTO requests.diagnostics
             (request_id, category, analyzer, advice, matched_text, match_range)
         VALUES (77, 'avoiding_work', 'avoiding_work', 'newer', 'for now', '[40, 47]')",
    )
    .execute(pool)
    .await?;
    let newer = stored_whole(pool).await?;
    assert_eq!(restored(pool).await?, vec![false]);
    assert_eq!(stored_whole(pool).await?, newer);
    let since = Utc::now() - Duration::days(1);
    let dropped = persist.steerer().drop_excused_findings_since(since).await?;
    assert_eq!(dropped, 1);
    assert_eq!(restored(pool).await?, vec![false, true]);
    let advice: Vec<Value> = stored_whole(pool)
        .await?
        .iter()
        .map(|finding| finding["advice"].clone())
        .collect();
    assert_eq!(advice, vec![json!("do it"), json!("newer")]);
    pool.close().await;
    db.cleanup().await
}
