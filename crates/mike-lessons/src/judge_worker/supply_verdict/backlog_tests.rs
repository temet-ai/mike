use chrono::{DateTime, Duration, Utc};

use super::{LIVE_BATCH_LIMIT, LOOKBACK_DAYS};
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::tests::{Fixture, any_session, lesson};

async fn supply_new_lessons(f: &Fixture, count: i32, days_ago: i32) -> anyhow::Result<Vec<i64>> {
    let lessons: Vec<i64> = sqlx::query_scalar(
        "INSERT INTO memory.lessons (project_id, kind_id, text, stage_id)
         SELECT l.project_id, l.kind_id, 'lesson ' || g || ' of ' || gen_random_uuid(), l.stage_id
           FROM memory.lessons l CROSS JOIN generate_series(1, $2) g WHERE l.id = $1
         RETURNING id",
    )
    .bind(f.lessons[0])
    .bind(count)
    .fetch_all(f.handle.pool())
    .await?;
    let supplied: Vec<_> = lessons
        .iter()
        .map(|&id| lesson(id, "proxy", None))
        .collect();
    f.handle
        .lessons()
        .record_supplied_lessons(f.requests[0], f.session, &supplied, Default::default())
        .await?;
    Ok(sqlx::query_scalar(
        "WITH aged AS (
             UPDATE memory.supplied_items
                SET supplied_at = now() - make_interval(days => $2, secs => -id % 1000)
              WHERE lesson_id = ANY($1)
          RETURNING id, supplied_at)
         SELECT id FROM aged ORDER BY supplied_at, id",
    )
    .bind(&lessons)
    .bind(days_ago)
    .fetch_all(f.handle.pool())
    .await?)
}

async fn tick(f: &Fixture, now: DateTime<Utc>) -> anyhow::Result<Vec<i64>> {
    let picked: Vec<i64> = f
        .handle
        .lessons()
        .supplied_items_pending_verdict(
            LIVE_BATCH_LIMIT,
            now - Duration::days(LOOKBACK_DAYS),
            now,
            &any_session(now),
        )
        .await?
        .iter()
        .map(|item| item.item_id)
        .collect();
    sqlx::query(
        "INSERT INTO memory.supplied_item_verdicts
             (supplied_item_id, verdict, rationale, evidence, model, input_text)
         SELECT id, 'used', '', '', 'test', '' FROM unnest($1::bigint[]) id",
    )
    .bind(&picked)
    .execute(f.handle.pool())
    .await?;
    Ok(picked)
}

#[tokio::test]
async fn oldest_items_are_picked_while_every_tick_brings_a_full_batch_of_new_ones()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let now = Utc::now() + Duration::hours(1);
    let old = supply_new_lessons(&f, 6, 5).await?;

    let arrived = supply_new_lessons(&f, 25, 0).await?;
    let first = tick(&f, now).await?;
    assert_eq!(first.len(), 25);
    assert_eq!(&first[..5], &old[..5]);
    assert_eq!(&first[5..], &arrived[5..]);

    supply_new_lessons(&f, 25, 0).await?;
    let second = tick(&f, now).await?;
    assert_eq!(second.len(), 25);
    assert_eq!(&second[..5], [&old[5..], &arrived[..4]].concat());
    f._db.cleanup().await?;
    Ok(())
}
