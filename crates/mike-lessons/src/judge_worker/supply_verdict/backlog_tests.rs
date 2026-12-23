use chrono::{DateTime, Duration, Utc};

use super::actor_tests::quiet_for_days;
use super::prompt::Answer;
use super::{
    JudgeError, Judgment, LIVE_BATCH_LIMIT, LOOKBACK_DAYS, Purpose, SupplyJudge, judge_batch,
};
use crate::session_state::actors::{SessionView, calls};
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::PendingVerdict;
use crate::store::persistence::supplied_items::tests::{Fixture, any_session, lesson};

const RUBRIC: &str = "backlog-test-v1";
const NEW_RUBRIC: &str = "backlog-test-v2";

struct UnsureAbout(i64);

impl SupplyJudge for UnsureAbout {
    fn model(&self) -> &str {
        "backlog-test"
    }

    fn rubric(&self) -> String {
        RUBRIC.to_owned()
    }

    async fn judge(
        &self,
        item: &PendingVerdict,
        _user: &str,
        _purpose: Purpose,
    ) -> Result<Judgment, JudgeError> {
        if item.item_id == self.0 {
            return Ok(Judgment::Unsure);
        }
        Ok(Judgment::Label(Answer {
            verdict: "used".to_owned(),
            rationale: "judged".to_owned(),
            evidence: String::new(),
        }))
    }
}

async fn answered(
    f: &Fixture,
    count: i32,
    days_ago: i32,
    now: DateTime<Utc>,
) -> anyhow::Result<Vec<i64>> {
    let items = supply_new_lessons(f, count, days_ago).await?;
    let pass = judge_batch(&f.handle, &UnsureAbout(items[0]), now).await;
    assert_eq!((pass.unresolved, pass.judged), (1, items.len() - 1));
    Ok(items)
}

async fn picked_under(f: &Fixture, rubric: &str, now: DateTime<Utc>) -> anyhow::Result<Vec<i64>> {
    Ok(f.handle
        .lessons()
        .supplied_items_pending_verdict(
            LIVE_BATCH_LIMIT,
            now - Duration::days(LOOKBACK_DAYS),
            now,
            &any_session().for_judgment(rubric.to_owned(), now),
        )
        .await?
        .iter()
        .map(|item| item.item_id)
        .collect())
}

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
            &any_session(),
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
    assert_eq!(&first[..20], &arrived[5..]);
    assert_eq!(&first[20..], &old[..5]);

    supply_new_lessons(&f, 25, 0).await?;
    let second = tick(&f, now).await?;
    assert_eq!(second.len(), 25);
    assert_eq!(&second[20..], [&old[5..], &arrived[..4]].concat());
    f._db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn answered_items_are_picked_under_a_new_rubric_only_while_their_session_is_active()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let now = Utc::now() + Duration::hours(1);
    let items = answered(&f, 2, 3, now).await?;

    assert!(picked_under(&f, RUBRIC, now).await?.is_empty());
    assert_eq!(picked_under(&f, NEW_RUBRIC, now).await?.len(), items.len());
    quiet_for_days(&f).await?;
    assert!(picked_under(&f, NEW_RUBRIC, now).await?.is_empty());
    f._db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn unanswered_item_is_picked_before_older_answered_ones_under_a_new_rubric()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let now = Utc::now() + Duration::hours(1);
    answered(&f, 6, 3, now).await?;
    let unanswered = supply_new_lessons(&f, 1, 2).await?;
    supply_new_lessons(&f, 25, 0).await?;

    let picked = picked_under(&f, NEW_RUBRIC, now).await?;

    assert_eq!(picked.len(), 25);
    assert!(
        picked.contains(&unanswered[0]),
        "{picked:?} lacks {unanswered:?}"
    );
    f._db.cleanup().await?;
    Ok(())
}

async fn hand_to_another_session(f: &Fixture, items: &[i64]) -> anyhow::Result<()> {
    let other: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         SELECT gen_random_uuid(), project_id, now(), now()
           FROM sessions.sessions WHERE session_uuid = $1
         RETURNING id",
    )
    .bind(f.session)
    .fetch_one(f.handle.pool())
    .await?;
    for statement in [
        "UPDATE requests.requests SET session_id = $1 WHERE id = $2",
        "UPDATE memory.turn_facts SET session_id = $1 WHERE max_request_id = $2",
        "UPDATE memory.operator_turns SET session_id = $1 WHERE start_request_id = $2",
    ] {
        sqlx::query(statement)
            .bind(other)
            .bind(f.requests[2])
            .execute(f.handle.pool())
            .await?;
    }
    sqlx::query(
        "UPDATE memory.supplied_items SET session_id = $1, request_id = $2 WHERE id = ANY($3)",
    )
    .bind(other)
    .bind(f.requests[2])
    .bind(items)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn session_at_its_call_cap_leaves_its_places_in_the_batch_to_other_sessions()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    supply_new_lessons(&f, 5, 9).await?;
    let others = supply_new_lessons(&f, 3, 5).await?;
    supply_new_lessons(&f, 30, 1).await?;
    hand_to_another_session(&f, &others).await?;
    let capped: i64 =
        sqlx::query_scalar("SELECT id FROM sessions.sessions WHERE session_uuid = $1")
            .bind(f.session)
            .fetch_one(f.handle.pool())
            .await?;
    calls::remember([SessionView {
        session_uuid: Some(f.session),
        calls_24h: i64::MAX,
        ..SessionView::unknown(capped)
    }]);

    let now = Utc::now() + Duration::hours(1);
    let pass = judge_batch(&f.handle, &UnsureAbout(0), now).await;

    assert_eq!((pass.judged, pass.failed), (others.len(), 0));
    let mut judged: Vec<i64> =
        sqlx::query_scalar("SELECT supplied_item_id FROM memory.supplied_item_verdicts")
            .fetch_all(f.handle.pool())
            .await?;
    judged.sort_unstable();
    let mut expected = others;
    expected.sort_unstable();
    assert_eq!(judged, expected);
    Ok(())
}
