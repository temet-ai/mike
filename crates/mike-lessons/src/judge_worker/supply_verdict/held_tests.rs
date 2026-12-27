use chrono::{Duration, Utc};
use serde_json::{Value, json};
use uuid::Uuid;
use wiremock::MockServer;

use super::tests::{FakeJudge, answer};
use super::{JudgeError, jev, judge_batch};
use crate::lesson_cache::Choice;
use crate::lesson_cache::assignment::{Assignment, SentBy};
use crate::lesson_receipts::sweep_tests::bash;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::{store, trace, typed_stub, weekly::weeks_until};
use crate::reminders::supply_floor::rows_tests::{asked_bodies, decider, stub};
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::tests::{Fixture, lesson};
use crate::store::persistence::supplied_items::{AsSent, SuppliedLesson};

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

const SHARE: f64 = 0.05;

async fn draw(f: &Fixture, attempt: Uuid) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO decisions.lesson_draws (attempt_id, lesson_id, session_id, stage, chance, drawn)
         SELECT $1, $2, s.id, 'model', $3, true FROM sessions.sessions s WHERE s.session_uuid = $4",
    )
    .bind(attempt)
    .bind(f.lessons[0])
    .bind(SHARE)
    .bind(f.session)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn words_of(f: &Fixture, lesson: i64) -> anyhow::Result<String> {
    Ok(
        sqlx::query_scalar("SELECT text FROM memory.lessons WHERE id = $1")
            .bind(lesson)
            .fetch_one(f.handle.pool())
            .await?,
    )
}

fn sent_as(lesson_id: i64, sent_by: SentBy, text: String) -> SuppliedLesson {
    SuppliedLesson {
        choice: Some(Choice::TEXT),
        sent_by,
        as_sent: Some(AsSent {
            text,
            revision: None,
            at_step: false,
        }),
        ..lesson(lesson_id, "tether", None)
    }
}

async fn supply(f: &Fixture, supplied: &[SuppliedLesson]) -> anyhow::Result<()> {
    f.handle
        .lessons()
        .record_supplied_lessons(f.requests[0], f.session, supplied, Default::default())
        .await?;
    Ok(())
}

async fn held_then_sent_anyway(f: &Fixture) -> anyhow::Result<()> {
    let attempt = Uuid::new_v4();
    draw(f, attempt).await?;
    draw(f, Uuid::new_v4()).await?;
    let by = |chance| SentBy::Decision(Assignment { attempt, chance });
    let supplied = [
        sent_as(f.lessons[0], by(SHARE), words_of(f, f.lessons[0]).await?),
        sent_as(f.lessons[1], by(1.0), words_of(f, f.lessons[1]).await?),
    ];
    supply(f, &supplied).await
}

async fn checked_by_hand(f: &Fixture, verdict: &str) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE memory.supplied_item_verdicts v
            SET hand_verdict = $1, hand_checked_by = 'operator', hand_checked_at = now()
           FROM memory.supplied_items i
          WHERE i.id = v.supplied_item_id AND i.lesson_id = $2",
    )
    .bind(verdict)
    .bind(f.lessons[0])
    .execute(f.handle.pool())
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
    checked_by_hand(&f, "used").await?;
    assert_eq!(
        judged_holds(&f).await?,
        [(1, 0, 0)],
        "nothing proves who checked it, so no rate counts it"
    );
    let drawn: Vec<(bool, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT supplied_item_id IS NOT NULL, verdict, writer FROM decisions.let_through_lessons
          ORDER BY supplied_item_id",
    )
    .fetch_all(f.handle.pool())
    .await?;
    assert_eq!(
        drawn,
        [
            (true, Some("used".to_owned()), Some("unknown".to_owned())),
            (false, None, None)
        ],
        "the draw that sent nothing stays, and gets no supply of another attempt"
    );
    f._db.cleanup().await
}

#[tokio::test]
async fn a_held_lesson_sent_anyway_is_still_judged_after_the_others_are_given_up()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    held_then_sent_anyway(&f).await?;
    sqlx::query("UPDATE memory.supplied_items SET supplied_at = now() - interval '20 days'")
        .execute(f.handle.pool())
        .await?;
    let claude = FakeJudge::new(vec![answer("ignored")]);

    let pass = judge_batch(&f.handle, &claude, Utc::now() + Duration::hours(1)).await;

    assert_eq!(pass.judged, 1);
    let judged: Vec<i64> = verdicts(&f).await?.into_iter().map(|row| row.0).collect();
    assert_eq!(judged, [f.lessons[0]]);
    f._db.cleanup().await
}

async fn supplied_days_earlier(f: &Fixture, days: i32) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE memory.supplied_items
            SET supplied_at = supplied_at - make_interval(days => $1)",
    )
    .bind(days)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn a_chosen_lesson_that_a_draw_could_keep_back_is_judged_like_any_chosen_one()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    held_then_sent_anyway(&f).await?;
    sqlx::query(
        "UPDATE decisions.lesson_draws
            SET stage = 'model_need', context_id = 1, lesson_revision = 1",
    )
    .execute(f.handle.pool())
    .await?;
    let server = stub(200, our_model_says_used()).await;
    let claude = FakeJudge::new(Vec::new());
    let judge = jev::JevJudge::new(&claude, decider(&server, &f.handle));
    let now = Utc::now() + Duration::hours(1);

    supplied_days_earlier(&f, 20).await?;
    let late = judge_batch(&f.handle, &judge, now).await;
    supplied_days_earlier(&f, -20).await?;
    judge_batch(&f.handle, &judge, now).await;

    assert_eq!(late.judged, 0, "it does not wait a month longer");
    let stored = verdicts(&f).await?;
    assert_eq!(stored.len(), 2, "{stored:?}");
    assert!(
        stored.iter().all(|(_, _, by)| by.starts_with("local/")),
        "{stored:?}"
    );
    sqlx::query("UPDATE memory.supplied_item_verdicts SET model = 'claude/sonnet'")
        .execute(f.handle.pool())
        .await?;
    assert!(judged_holds(&f).await?.is_empty(), "nothing was held");
    f._db.cleanup().await
}

fn decider_of_verdicts(server: &MockServer, f: &Fixture, mode: DecisionMode) -> Decider {
    let overlay = typed_stub::overlay(&server.uri());
    Decider::with_mode(&f.handle, &overlay, jev::POINT, mode)
}

async fn credited(f: &Fixture) -> anyhow::Result<Vec<(bool, Option<String>)>> {
    trace::settled(&f.handle).await;
    Ok(sqlx::query_as(
        "SELECT v.decision_attempt IS NOT NULL, a.role FROM memory.supplied_item_verdicts v
           JOIN memory.supplied_items i ON i.id = v.supplied_item_id
           LEFT JOIN decisions.attempts a ON a.id = v.decision_attempt ORDER BY i.lesson_id",
    )
    .fetch_all(f.handle.pool())
    .await?)
}

async fn comparisons_kept(f: &Fixture) -> anyhow::Result<(i64, bool)> {
    Ok(sqlx::query_as(
        "SELECT count(DISTINCT a.id),
                bool_and(coalesce(e.status = 'no_action' AND e.destination = '', false))
           FROM decisions.attempts a LEFT JOIN decisions.effects e ON e.attempt_id = a.id
          WHERE a.role = 'comparison' AND a.outcome = 'answered'",
    )
    .fetch_one(f.handle.pool())
    .await?)
}

async fn compared_verdicts_credit_no_attempt(
    f: &Fixture,
    server: &MockServer,
) -> anyhow::Result<()> {
    let active = (true, Some("active".to_owned()));
    assert_eq!(credited(f).await?, [active.clone(), active]);
    let claude = FakeJudge::new(vec![answer("ignored")]);
    let shadow = decider_of_verdicts(server, f, DecisionMode::Shadow);
    let judge = jev::JevJudge::new(&claude, shadow);

    let pass = judge_batch(&f.handle, &judge, Utc::now() + Duration::hours(1)).await;

    assert_eq!((pass.judged, pass.rate_limited), (2, false));
    let by = |lesson, verdict: &str, model: &str| (lesson, verdict.to_owned(), model.to_owned());
    assert_eq!(
        verdicts(f).await?,
        [
            by(f.lessons[0], "used", "lesson_receipt"),
            by(f.lessons[1], "ignored", "fake-judge"),
        ]
    );
    assert_eq!(credited(f).await?, [(false, None), (false, None)]);
    assert_eq!(comparisons_kept(f).await?, (2, true));
    Ok(())
}

const REPLY: &str = "No, check only the crate you changed.";

async fn answered_by_the_operator(f: &Fixture) -> anyhow::Result<()> {
    sqlx::query(
        "WITH reply AS (
             UPDATE requests.requests SET human_prompt = $3 WHERE id = $2 RETURNING id)
         UPDATE memory.turn_facts f
            SET next_state = 'resolved', next_genuine_request_id = reply.id
           FROM reply, requests.requests r
          WHERE r.id = $1 AND f.operator_turn_id = r.operator_turn_id",
    )
    .bind(f.requests[0])
    .bind(f.requests[1])
    .bind(REPLY)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn leave_out_where_it_was_written(f: &Fixture) -> anyhow::Result<()> {
    sqlx::query(
        "WITH wrote AS (
             INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
             SELECT gen_random_uuid(), project_id, now(), now() FROM memory.lessons WHERE id = $1
             RETURNING id),
         batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES ('where it was written', '{}', '{}', 'test') RETURNING id),
         written AS (
             UPDATE memory.lessons l SET session_id = wrote.id FROM wrote WHERE l.id = $1)
         INSERT INTO eval.population_exclusions (session_id, reason, import_batch_id)
         SELECT wrote.id, 'probe_prompt', batch.id FROM wrote, batch",
    )
    .bind(f.lessons[0])
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn is_left_out(f: &Fixture) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT decisions.item_is_left_out(d.item_id)
           FROM memory.supplied_items i
           JOIN decisions.decided_items d ON d.item_key = 'supplied_item:' || i.id
          WHERE i.lesson_id = $1 AND d.axis = 'next_message_corrects_memory'",
    )
    .bind(f.lessons[0])
    .fetch_one(f.handle.pool())
    .await?)
}

async fn left_for_a_blind_check(f: &Fixture) -> anyhow::Result<(String, String, bool, bool)> {
    trace::settled(&f.handle).await;
    Ok(sqlx::query_as(
        "SELECT d.reason, d.state ->> 'operator_next_message',
                d.question IS NOT NULL AND d.answer IS NULL
                    AND jsonb_typeof(d.features -> d.question_key) = 'object'
                    AND (d.features -> d.question_key) <> '{}'::jsonb,
                n.sources @> jsonb_build_array(jsonb_build_object('kind', 'request', 'id', $2::text))
           FROM memory.supplied_items i
           JOIN decisions.decided_items d ON d.item_key = 'supplied_item:' || i.id
           JOIN decisions.snapshots n ON n.opportunity_id = d.opportunity_id
          WHERE i.lesson_id = $1 AND d.point = 'supply_verdict'
            AND d.axis = 'next_message_corrects_memory' AND d.eligibility = 'settled_by_rule'",
    )
    .bind(f.lessons[0])
    .bind(f.requests[1].to_string())
    .fetch_one(f.handle.pool())
    .await?)
}

#[tokio::test]
async fn a_held_lesson_settled_by_the_sessions_own_call_needs_no_model() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    sqlx::query("UPDATE memory.lessons SET text = 'Run `tool check --all`.' WHERE id = $1")
        .bind(f.lessons[0])
        .execute(f.handle.pool())
        .await?;
    held_then_sent_anyway(&f).await?;
    answered_by_the_operator(&f).await?;
    bash(&f, f.requests[0], "tool check --all").await?;
    let server = stub(200, our_model_says_used()).await;
    let claude = FakeJudge::new(vec![Err(JudgeError::RateLimited("limit".to_owned()))]);
    let judge = jev::JevJudge::new(&claude, decider_of_verdicts(&server, &f, DecisionMode::On));

    let pass = judge_batch(&f.handle, &judge, Utc::now() + Duration::hours(1)).await;

    assert_eq!((pass.judged, pass.rate_limited), (2, false));
    assert_eq!(
        verdicts(&f).await?[0],
        (f.lessons[0], "used".to_owned(), "lesson_receipt".to_owned())
    );
    assert_eq!(judged_holds(&f).await?, [(1, 1, 0)]);
    assert_eq!(
        left_for_a_blind_check(&f).await?,
        ("lesson_receipt".to_owned(), REPLY.to_owned(), true, true),
        "whether his reply corrects it can still be asked, about this very message"
    );
    compared_verdicts_credit_no_attempt(&f, &server).await?;
    assert!(!is_left_out(&f).await?);
    leave_out_where_it_was_written(&f).await?;
    assert!(
        is_left_out(&f).await?,
        "its words belong to the session that wrote it, not to the one that got it"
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

async fn third_lesson(f: &Fixture) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.lessons (project_id, kind_id, text, stage_id)
         SELECT project_id, kind_id, 'Name the port', stage_id FROM memory.lessons WHERE id = $1
         RETURNING id",
    )
    .bind(f.lessons[0])
    .fetch_one(f.handle.pool())
    .await?)
}

#[tokio::test]
async fn a_lesson_that_may_have_been_held_is_judged_by_claude_and_one_nobody_held_by_our_model()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let decided = SentBy::Decision(Assignment {
        attempt: Uuid::new_v4(),
        chance: 1.0,
    });
    let [other_words, unclear] = f.lessons[..] else {
        anyhow::bail!("two lessons are seeded");
    };
    let nobody_held = third_lesson(&f).await?;
    let supplied = [
        sent_as(other_words, decided, "Words it no longer has".to_owned()),
        sent_as(unclear, SentBy::Unclear, words_of(&f, unclear).await?),
        sent_as(
            nobody_held,
            SentBy::NoDecision,
            words_of(&f, nobody_held).await?,
        ),
    ];
    supply(&f, &supplied).await?;
    let server = stub(200, our_model_says_used()).await;
    let claude = FakeJudge::new(vec![answer("ignored"), answer("ignored")]);
    let judge = jev::JevJudge::new(&claude, decider(&server, &f.handle));

    judge_batch(&f.handle, &judge, Utc::now() + Duration::hours(1)).await;

    let stored = verdicts(&f).await?;
    let by_claude = |lesson| (lesson, "ignored".to_owned(), "fake-judge".to_owned());
    assert_eq!(
        stored[..2],
        [by_claude(other_words), by_claude(unclear)],
        "nobody can say which decision sent them"
    );
    assert_eq!((stored.len(), stored[2].0), (3, nobody_held));
    assert!(stored[2].2.starts_with("local/"), "{stored:?}");
    assert_eq!(asked_bodies(&server).await.len(), 1);
    f._db.cleanup().await
}
