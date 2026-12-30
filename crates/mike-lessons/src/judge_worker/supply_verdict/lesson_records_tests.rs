use chrono::Utc;

use super::super::Pass;
use super::*;
use crate::lesson_use::sync::VARIANT;
use crate::store::persistence::lessons::situation_test_fixture::SituationFixture;

async fn many_receipts(f: &SituationFixture, sessions: i32) -> anyhow::Result<()> {
    let text = "Run `scripts/cx` for every build";
    let lesson = f.lesson(text).await?;
    sqlx::query(
        "WITH family AS (
             INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
             SELECT gen_random_uuid(), $2, now(), now() FROM generate_series(1, $4)
             RETURNING id),
         item AS (
             INSERT INTO memory.supplied_items
                    (session_id, request_id, item_kind, lesson_id, route, item_text, supplied_at)
             SELECT id, $1, 'lesson', $3, 'tether', $5,
                    now() - (1 + row_number() OVER (ORDER BY id) * 40.0 / $4) * interval '1 day'
               FROM family
             RETURNING id, supplied_at),
         at_random AS (
             SELECT *, row_number() OVER (ORDER BY id) % 3 = 0 AS applied FROM item)
         INSERT INTO decisions.lesson_receipts
                (supplied_item_id, revision, verdict, applicable, both_ways, available_at, writer, source,
                 source_key, exposed_at)
         SELECT id, 1, CASE WHEN applied THEN 'used' ELSE 'not_applicable' END, applied, true,
                supplied_at + interval '1 hour', 'session', 'lesson_action_v1', 'tool:' || id,
                supplied_at
           FROM at_random",
    )
    .bind(f.requests[0])
    .bind(f.project)
    .bind(lesson)
    .bind(sessions)
    .bind(text)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn after(f: &SituationFixture, mut tick: Tick) -> anyhow::Result<()> {
    refresh(&f.handle, &mut tick, Utc::now()).await;
    if let Tick::Ran(pass) = &tick {
        anyhow::ensure!(!pass.database_failed, "the pass failed: {:?}", pass.error);
    }
    Ok(())
}

fn ran() -> Tick {
    Tick::Ran(Pass::default())
}

async fn cases(f: &SituationFixture) -> anyhow::Result<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT count(DISTINCT item_key),
                count(DISTINCT item_key) FILTER (WHERE decisions.learning_example_stands(id))
           FROM decisions.learning_evidence
          WHERE point = 'lesson_supply' AND variant = $1",
    )
    .bind(VARIANT)
    .fetch_one(f.handle.pool())
    .await?)
}

#[tokio::test]
async fn new_receipts_are_counted_for_each_lesson_and_kept_as_examples() -> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    many_receipts(&f, 60).await?;
    after(&f, Tick::NoClient).await?;
    assert_eq!(cases(&f).await?, (0, 0), "no pass ran");
    after(&f, ran()).await?;
    let records: i64 = sqlx::query_scalar("SELECT count(*) FROM memory.lesson_receipt_records")
        .fetch_one(f.handle.pool())
        .await?;
    assert_eq!(records, 1);
    assert_eq!(cases(&f).await?, (60, 60));

    many_receipts(&f, 3).await?;
    after(&f, ran()).await?;
    assert_eq!(cases(&f).await?, (63, 63));
    f.db.cleanup().await
}

#[tokio::test]
async fn an_exclusion_or_a_reworded_lesson_takes_the_kept_examples_out() -> anyhow::Result<()> {
    let f = SituationFixture::isolated().await?;
    many_receipts(&f, 60).await?;
    after(&f, ran()).await?;
    sqlx::query(
        "INSERT INTO decisions.learning_reserved_groups (group_key, reason)
         SELECT 'session:' || max(session_id), 'test' FROM memory.supplied_items",
    )
    .execute(f.handle.pool())
    .await?;
    after(&f, ran()).await?;
    assert_eq!(cases(&f).await?.0, 59);
    sqlx::query(
        "WITH batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES ('test', '{}', '{}', 'test') RETURNING id)
         INSERT INTO eval.population_exclusions (session_id, reason, import_batch_id)
         SELECT min(i.session_id), 'scratch_project', min(batch.id)
           FROM memory.supplied_items i, batch",
    )
    .execute(f.handle.pool())
    .await?;
    after(&f, ran()).await?;
    assert_eq!(cases(&f).await?, (58, 58));
    sqlx::query("UPDATE memory.lessons SET text = 'Run `scripts/cx` for every test'")
        .execute(f.handle.pool())
        .await?;
    assert_eq!(cases(&f).await?, (58, 0), "before the next pass");
    after(&f, ran()).await?;
    assert_eq!(cases(&f).await?, (0, 0));
    f.db.cleanup().await
}
