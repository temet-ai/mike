use mike::resync::ResyncEngine;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::captured_content::{FIRST, SECOND, capture, request_ids};
use crate::test_db::TestDb;

const DECIDED_LOCALLY: &str = "
    WITH found AS (
        INSERT INTO requests.diagnostics
            (request_id, category, analyzer, advice, matched_text, match_range, other_hits, created_at)
        SELECT $1, 'avoiding_work', 'avoiding_work', 'do it', 'for now', jsonb_build_array(at, at + 7),
               '3', '2026-12-01 10:00:00.123456Z'
          FROM unnest(ARRAY[10, 40]) AS at
    ), cut AS (
        INSERT INTO requests.response_cuts
            (request_id, word, word_start, sentence, cut_at, judged_weasel, judged_probability, judged_at)
        VALUES ($2, 'just', 4, 'It just works.', '2026-12-01 10:01Z', true, 0.75, '2026-12-01 10:02Z')
    )
    INSERT INTO requests.diagnostic_decisions
        (request_id, category, match_start, match_end, analyzer, matched_text, advice, kept, decided_by,
         written_as, record_id, decided_at, delivered_at, delivered_request_id, other_hits, found_at)
    VALUES
        ($1, 'avoiding_work', 10, 17, 'avoiding_work', 'for now', 'do it', true, 'answer', 'own_words',
         5, '2026-12-01 10:03Z', '2026-12-01 10:04Z', $2, '3', '2026-12-01 10:00Z'),
        ($1, 'avoiding_work', 40, 47, 'avoiding_work', 'for now', 'do it', false, 'answer', 'own_words',
         6, '2026-12-01 10:03Z', NULL, NULL, '3', '2026-12-01 10:00Z'),
        (999999, 'avoiding_work', 1, 8, 'avoiding_work', 'for now', 'do it', false, 'place_rule', 'quoted',
         NULL, '2026-12-01 10:03Z', NULL, NULL, '0', '2026-12-01 10:00Z')";

const WITHDRAW: &str = "
    SELECT requests.withdraw_findings(ARRAY(
           SELECT id FROM requests.diagnostics WHERE (match_range ->> 0)::int = 40))";

async fn rows(pool: &PgPool, sql: &'static str) -> anyhow::Result<Vec<Value>> {
    Ok(sqlx::query_scalar(sql).fetch_all(pool).await?)
}

async fn decisions(pool: &PgPool) -> anyhow::Result<Vec<Value>> {
    rows(
        pool,
        "SELECT to_jsonb(d) FROM requests.diagnostic_decisions d
          WHERE request_id <> 999999 ORDER BY match_start",
    )
    .await
}

async fn cuts(pool: &PgPool) -> anyhow::Result<Vec<Value>> {
    rows(pool, "SELECT to_jsonb(c) FROM requests.response_cuts c").await
}

async fn findings(pool: &PgPool) -> anyhow::Result<Vec<Value>> {
    rows(
        pool,
        "SELECT to_jsonb(g) - 'id' FROM requests.diagnostics g ORDER BY match_range",
    )
    .await
}

fn renumbered(mut rows: Vec<Value>, from: &[i64], to: &[i64]) -> Vec<Value> {
    let remote = |local: &Value| {
        let at = from.iter().position(|id| json!(id) == *local);
        at.map_or(Value::Null, |at| json!(to[at]))
    };
    for row in &mut rows {
        for column in ["request_id", "delivered_request_id"] {
            if let Some(id) = row.get_mut(column) {
                *id = remote(id);
            }
        }
        if let Some(record) = row.get_mut("record_id") {
            *record = Value::Null;
        }
    }
    rows
}

#[tokio::test]
async fn replay_pending_carries_what_was_decided_locally_once_and_keeps_what_the_remote_decided()
-> anyhow::Result<()> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let (source_db, dest_db) = (
        test_db.acquire_isolated().await?,
        test_db.acquire_isolated().await?,
    );
    let (source, dest) = (source_db.persist().await?, dest_db.persist().await?);
    let session = uuid::Uuid::new_v4().to_string();
    capture(&source, &session, FIRST).await?;
    capture(&source, &session, SECOND).await?;
    capture(&dest, &uuid::Uuid::new_v4().to_string(), FIRST).await?;
    sqlx::query("SELECT setval(pg_get_serial_sequence('requests.requests', 'id'), 5000)")
        .execute(dest.pool())
        .await?;
    let local = request_ids(&source).await?;
    sqlx::query(DECIDED_LOCALLY)
        .bind(local[0])
        .bind(local[1])
        .execute(source.pool())
        .await?;
    let as_found = findings(source.pool()).await?;
    sqlx::query(WITHDRAW).execute(source.pool()).await?;

    let engine = ResyncEngine::new(source.pool().clone(), dest.pool().clone());
    assert!(engine.has_pending().await?);
    engine.replay_pending().await?;
    assert!(!engine.has_pending().await?);

    let remote = request_ids(&dest).await?.split_off(1);
    assert!(remote.iter().all(|id| *id > 5000));
    let expected = renumbered(decisions(source.pool()).await?, &local, &remote);
    assert_eq!(expected[0]["delivered_request_id"], json!(remote[1]));
    assert_eq!(decisions(dest.pool()).await?, expected);
    let expected = renumbered(cuts(source.pool()).await?, &local, &remote);
    assert_eq!(cuts(dest.pool()).await?, expected);

    let kept = renumbered(as_found.clone(), &local, &remote);
    assert_eq!(findings(dest.pool()).await?, kept[..1]);

    assert_eq!(engine.replay_pending().await?.total_rows, 0);
    sqlx::query("UPDATE requests.diagnostic_decisions SET advice = 'decided on the remote'")
        .execute(dest.pool())
        .await?;
    let on_the_remote = decisions(dest.pool()).await?;
    sqlx::query("DELETE FROM sync.cursor WHERE table_name LIKE 'requests.diagnostic_%'")
        .execute(source.pool())
        .await?;
    engine.replay_pending().await?;
    assert_eq!(decisions(dest.pool()).await?, on_the_remote);
    let withdrawn: i64 = sqlx::query_scalar("SELECT count(*) FROM requests.diagnostic_withdrawals")
        .fetch_one(dest.pool())
        .await?;
    assert_eq!(withdrawn, 1);

    let restored = rows(
        dest.pool(),
        "SELECT to_jsonb(restored) FROM requests.restore_findings()",
    )
    .await?;
    assert_eq!(restored, vec![json!(true)]);
    assert_eq!(findings(dest.pool()).await?, kept);
    source_db.cleanup().await?;
    dest_db.cleanup().await?;
    Ok(())
}
