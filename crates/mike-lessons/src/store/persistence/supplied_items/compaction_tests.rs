use chrono::Duration;

use super::context_tests::{WHOLE, tether};
use super::tests::Fixture;
use super::{SuppliedLesson, SuppliedTopic};
use crate::lesson_cache::assignment::SentBy;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

fn topic() -> [SuppliedTopic; 1] {
    [SuppliedTopic {
        topic: "deploy".to_owned(),
        route: "tether",
        text: "Project memory topic relevant here: deploy.".to_owned(),
    }]
}

impl Fixture {
    async fn supply(&self, request: i64, supplies: i32) -> anyhow::Result<(u64, u64)> {
        let lessons = tether(self.lessons[0]).map(|lesson| SuppliedLesson {
            supplies: Some(supplies),
            sent_by: SentBy::NoDecision,
            as_sent: None,
            ..lesson
        });
        let repo = self.handle.lessons();
        Ok((
            repo.record_supplied_lessons(request, self.session, &lessons, WHOLE)
                .await?,
            repo.record_supplied_topics(request, self.session, &topic(), WHOLE)
                .await?,
        ))
    }
}

#[tokio::test]
async fn compaction_request_stored_after_the_new_context_began_adds_no_supply() -> anyhow::Result<()>
{
    let f = Fixture::shared().await?;
    let [given, compaction, next] = f.requests[..] else {
        anyhow::bail!("three requests are seeded");
    };
    f.context("first", Duration::hours(2)).await?;
    assert_eq!(f.supply(given, 1).await?, (1, 1));
    f.sent_now(compaction).await?;
    f.context("compacted", Duration::zero()).await?;
    assert_eq!(
        f.supply(compaction, 1).await?,
        (0, 0),
        "the compaction request carries what the session already had"
    );
    f.sent_now(next).await?;
    assert_eq!(
        f.supply(next, 1).await?,
        (1, 1),
        "a request sent in the new context records its supply"
    );
    assert_eq!((f.rows("lesson").await?, f.rows("topic").await?), (2, 2));
    Ok(())
}

#[tokio::test]
async fn compaction_request_records_a_lesson_it_was_the_first_to_carry() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let [given, compaction, _] = f.requests[..] else {
        anyhow::bail!("three requests are seeded");
    };
    f.context("first", Duration::hours(2)).await?;
    assert_eq!(f.supply(given, 1).await?, (1, 1));
    f.sent_now(compaction).await?;
    f.context("compacted", Duration::zero()).await?;
    assert_eq!(
        f.supply(compaction, 2).await?,
        (1, 0),
        "the lesson was supplied a second time with the compaction request"
    );
    Ok(())
}

const REPEATS_REMOVED: &str = include_str!(
    "../../../../../mike-base/src/store/persistence/migrations/20261231229300_compaction_repeats_removed.sql"
);
const REPEATS: [(i64, i64, i64); 5] = [
    (22203, 1_294_451, 4739),
    (22241, 1_300_441, 5098),
    (22242, 1_300_441, 5072),
    (22243, 1_300_441, 4860),
    (22264, 1_306_366, 5012),
];

pub(super) async fn judged_items(
    tx: &mut sqlx::PgConnection,
    f: &Fixture,
    items: &[(i64, i64, i64)],
) -> anyhow::Result<()> {
    let ids: Vec<i64> = items.iter().map(|item| item.0).collect();
    let requests: Vec<i64> = items.iter().map(|item| item.1).collect();
    let lessons: Vec<i64> = items.iter().map(|item| item.2).collect();
    sqlx::query(
        "INSERT INTO requests.requests
                (id, session_id, project_id, method_id, path, is_streaming, message_count,
                 is_tool_loop, status_id, params, last_user_message, human_prompt, turn_type_id,
                 turn_origin_id, created_at, completed_at)
         OVERRIDING SYSTEM VALUE
         SELECT DISTINCT u.id, r.session_id, r.project_id, r.method_id, r.path, r.is_streaming,
                r.message_count, r.is_tool_loop, r.status_id, r.params, r.last_user_message,
                r.human_prompt, r.turn_type_id, r.turn_origin_id, r.created_at, r.completed_at
           FROM unnest($1::bigint[]) u(id), requests.requests r
          WHERE r.id = $2
             ON CONFLICT (id) DO NOTHING",
    )
    .bind(&requests)
    .bind(f.requests[0])
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO memory.lessons (id, project_id, kind_id, text, stage_id)
         OVERRIDING SYSTEM VALUE
         SELECT DISTINCT u.id, l.project_id, l.kind_id, 'lesson ' || u.id, l.stage_id
           FROM unnest($1::bigint[]) u(id), memory.lessons l
          WHERE l.id = $2
             ON CONFLICT (id) DO NOTHING",
    )
    .bind(&lessons)
    .bind(f.lessons[0])
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "WITH item AS (
             INSERT INTO memory.supplied_items
                    (id, session_id, request_id, item_kind, lesson_id, route, chance, item_text)
             OVERRIDING SYSTEM VALUE
             SELECT u.id, s.id, u.request_id, 'lesson', u.lesson_id, 'tether', 1.0, 'text'
               FROM unnest($1::bigint[], $2::bigint[], $3::bigint[]) u(id, request_id, lesson_id),
                    sessions.sessions s
              WHERE s.session_uuid = $4
             RETURNING id)
         INSERT INTO memory.supplied_item_verdicts
                (supplied_item_id, verdict, rationale, model, input_text)
         SELECT id, 'not_applicable', 'test', 'fake', 'input' FROM item",
    )
    .bind(&ids)
    .bind(&requests)
    .bind(&lessons)
    .bind(f.session)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

pub(super) async fn kept(
    tx: &mut sqlx::PgConnection,
    f: &Fixture,
) -> anyhow::Result<Vec<(i64, bool)>> {
    Ok(sqlx::query_as(
        "SELECT i.id, v.supplied_item_id IS NOT NULL
           FROM memory.supplied_items i
           JOIN sessions.sessions s ON s.id = i.session_id
           LEFT JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = i.id
          WHERE s.session_uuid = $1 ORDER BY i.id",
    )
    .bind(f.session)
    .fetch_all(tx)
    .await?)
}

#[tokio::test]
async fn compaction_repeats_migration_removes_the_five_rows_and_no_others() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let neighbours = [(22202, 1_294_451, 4739), (22265, 1_306_366, 5012)];
    let mut tx = f.handle.pool().begin().await?;
    judged_items(&mut tx, &f, &[&REPEATS[..], &neighbours[..]].concat()).await?;
    assert_eq!(kept(&mut tx, &f).await?.len(), 7);
    sqlx::raw_sql(REPEATS_REMOVED).execute(&mut *tx).await?;
    assert_eq!(kept(&mut tx, &f).await?, [(22202, true), (22265, true)]);
    let verdicts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM memory.supplied_item_verdicts WHERE supplied_item_id = ANY($1)",
    )
    .bind(&REPEATS.map(|item| item.0)[..])
    .fetch_one(&mut *tx)
    .await?;
    assert_eq!(verdicts, 0);
    tx.rollback().await?;
    Ok(())
}

#[tokio::test]
async fn compaction_repeats_migration_keeps_other_rows_with_the_same_ids() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let mut tx = f.handle.pool().begin().await?;
    let own = REPEATS.map(|(id, _, _)| (id, f.requests[0], f.lessons[0]));
    judged_items(&mut tx, &f, &own).await?;
    sqlx::raw_sql(REPEATS_REMOVED).execute(&mut *tx).await?;
    assert_eq!(
        kept(&mut tx, &f).await?,
        REPEATS.map(|item| (item.0, true)),
        "another installation's rows are not the ones of the issue"
    );
    tx.rollback().await?;
    Ok(())
}
