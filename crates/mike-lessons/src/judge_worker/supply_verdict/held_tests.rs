use chrono::{Duration, Utc};
use serde_json::{Value, json};

use super::tests::{FakeJudge, answer};
use super::{JudgeError, jev, judge_batch};
use crate::llm::decisions::{store, weekly::weeks_until};
use crate::reminders::supply_floor::rows_tests::{asked_bodies, decider, stub};
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::tests::{Fixture, lesson};

fn our_model_says_used() -> Value {
    let noul = |value: f64| json!({"type": "noul", "noul": value});
    json!({
        "model": "small-1",
        "answers": {
            "situation_met": noul(0.9),
            "next_message_corrects_memory": noul(0.1),
            "acted_on_memory": noul(0.9),
        },
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
    })
}

async fn held_then_sent_anyway(f: &Fixture) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO decisions.records
             (created_at, point, mode, question_set, question_set_hash, model_requested, state,
              questions, request_body, outcome, composed, applied, session_id)
         SELECT now() - interval '1 minute', 'lesson_supply', 'on', 'test_v1', 'h',
                'local/small-1', '{}', '{}', '{}', 'ok', $1, 'held', s.id
           FROM sessions.sessions s WHERE s.session_uuid = $2",
    )
    .bind(json!({"verdict": {
        "keep": [f.lessons[1]], "hold": [f.lessons[0]],
        "let_through": [f.lessons[0]], "let_through_chance": 0.05,
    }}))
    .bind(f.session)
    .execute(f.handle.pool())
    .await?;
    let supplied = [
        lesson(f.lessons[0], "tether", None),
        lesson(f.lessons[1], "tether", None),
    ];
    f.handle
        .lessons()
        .record_supplied_lessons(f.requests[0], f.session, &supplied, Default::default())
        .await?;
    Ok(())
}

async fn verdicts(f: &Fixture) -> anyhow::Result<Vec<(i64, String, String)>> {
    Ok(sqlx::query_as(
        "SELECT i.lesson_id, v.verdict, v.model FROM memory.supplied_item_verdicts v
           JOIN memory.supplied_items i ON i.id = v.supplied_item_id ORDER BY i.lesson_id",
    )
    .fetch_all(f.handle.pool())
    .await?)
}

async fn judged_holds(f: &Fixture) -> anyhow::Result<Vec<(i64, i64, i64)>> {
    let holds = store(&f.handle)
        .weekly_lesson_holds(&weeks_until(Utc::now()))
        .await?;
    Ok(holds
        .iter()
        .map(|week| (week.let_through, week.judged, week.right))
        .collect())
}

#[tokio::test]
async fn a_held_lesson_sent_anyway_is_judged_by_claude_and_not_by_the_model_that_held_it()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    held_then_sent_anyway(&f).await?;
    let server = stub(200, our_model_says_used()).await;
    let claude = FakeJudge::new(vec![answer("ignored")]);
    let judge = jev::JevJudge::new(&claude, decider(&server, &f.handle));

    judge_batch(&f.handle, &judge, Utc::now() + Duration::hours(1)).await;

    let stored = verdicts(&f).await?;
    assert_eq!(stored.len(), 2, "{stored:?}");
    assert_eq!(
        stored[0],
        (f.lessons[0], "ignored".to_owned(), "fake-judge".to_owned())
    );
    assert_eq!((stored[1].0, stored[1].1.as_str()), (f.lessons[1], "used"));
    assert!(stored[1].2.starts_with("local/"), "{stored:?}");
    assert_eq!(asked_bodies(&server).await.len(), 1);

    sqlx::query("UPDATE memory.supplied_item_verdicts SET model = 'claude/sonnet' WHERE model = 'fake-judge'")
        .execute(f.handle.pool())
        .await?;
    assert_eq!(judged_holds(&f).await?, [(1, 1, 1)]);
    sqlx::query("UPDATE memory.supplied_item_verdicts SET model = 'local/small-1'")
        .execute(f.handle.pool())
        .await?;
    assert_eq!(
        judged_holds(&f).await?,
        [(1, 0, 0)],
        "our model's own verdict does not score its hold"
    );
    f._db.cleanup().await
}

#[tokio::test]
async fn a_held_lesson_sent_anyway_waits_while_claude_is_busy() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    held_then_sent_anyway(&f).await?;
    let server = stub(200, our_model_says_used()).await;
    let claude = FakeJudge::new(vec![Err(JudgeError::RateLimited("limit".to_owned()))]);
    let judge = jev::JevJudge::new(&claude, decider(&server, &f.handle));

    let pass = judge_batch(&f.handle, &judge, Utc::now() + Duration::hours(1)).await;

    assert_eq!((pass.judged, pass.rate_limited), (1, true));
    let judged: Vec<i64> = verdicts(&f).await?.into_iter().map(|row| row.0).collect();
    assert_eq!(judged, [f.lessons[1]]);
    f._db.cleanup().await
}
