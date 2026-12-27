use chrono::{Duration, Utc};
use uuid::Uuid;

use super::draw_report::draw_report;
use super::sweep::sweep;
use super::sweep_tests::bash;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::tests::Fixture;

const ORDER: &str = "Run `make check` before you end.";
const BAN: &str = "Never run `make deploy`.";

async fn draw(f: &Fixture, text: &str, drawn: bool) -> anyhow::Result<i64> {
    let draw = unlinked_draw(f, text, drawn).await?;
    sqlx::query(
        "INSERT INTO decisions.attempt_requests (attempt_id, request_id, how)
         SELECT attempt_id, $2, 'prompt' FROM decisions.lesson_draws WHERE id = $1",
    )
    .bind(draw)
    .bind(f.requests[0])
    .execute(f.handle.pool())
    .await?;
    Ok(draw)
}

async fn unlinked_draw(f: &Fixture, text: &str, drawn: bool) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "WITH made AS (
             INSERT INTO memory.lessons (project_id, kind_id, text, stage_id)
             SELECT project_id, kind_id, $2, stage_id FROM memory.lessons WHERE id = $1
             RETURNING id, revision)
         INSERT INTO decisions.lesson_draws
                (attempt_id, lesson_id, session_id, lesson_revision, stage, chance, drawn, drawn_at)
         SELECT $3, made.id, r.session_id, made.revision, 'model', 0.05, $4,
                r.created_at - interval '1 second'
           FROM made, requests.requests r WHERE r.id = $5
         RETURNING id",
    )
    .bind(f.lessons[0])
    .bind(text)
    .bind(Uuid::new_v4())
    .bind(drawn)
    .bind(f.requests[0])
    .fetch_one(f.handle.pool())
    .await?)
}

type Outcome = (
    Option<String>,
    Option<bool>,
    Option<bool>,
    Option<bool>,
    Option<i32>,
    Option<bool>,
);

async fn outcome(f: &Fixture, draw: i64) -> anyhow::Result<Outcome> {
    Ok(sqlx::query_as(
        "SELECT censored, did, broke, delivered, later_requests, broke_later
           FROM decisions.lesson_draw_outcomes WHERE draw_id = $1",
    )
    .bind(draw)
    .fetch_one(f.handle.pool())
    .await?)
}

async fn rewritten(f: &Fixture) -> anyhow::Result<i64> {
    let sent = draw(f, ORDER, true).await?;
    sqlx::query(
        "UPDATE memory.lessons SET text = 'Run `make lint` before you end.'
          WHERE id = (SELECT lesson_id FROM decisions.lesson_draws WHERE id = $1)",
    )
    .bind(sent)
    .execute(f.handle.pool())
    .await?;
    Ok(sent)
}

async fn delivered(f: &Fixture, of_this_draw: bool) -> anyhow::Result<i64> {
    let sent = draw(f, ORDER, true).await?;
    sqlx::query(
        "INSERT INTO memory.supplied_items
                (session_id, request_id, item_kind, lesson_id, route, item_text, chance,
                 decision_attempt, lesson_revision, given_at, decision_known)
         SELECT session_id, $1, 'lesson', lesson_id, 'tether', $3, CASE WHEN $4 THEN chance END,
                CASE WHEN $4 THEN attempt_id END, 1, 'prompt', $4
           FROM decisions.lesson_draws WHERE id = $2",
    )
    .bind(f.requests[0])
    .bind(sent)
    .bind(ORDER)
    .bind(of_this_draw)
    .execute(f.handle.pool())
    .await?;
    Ok(sent)
}

async fn reached(f: &Fixture, draw: i64) -> anyhow::Result<(Option<bool>, Option<bool>)> {
    Ok(sqlx::query_as(
        "SELECT delivered, reached_otherwise FROM decisions.lesson_draw_outcomes WHERE draw_id = $1",
    )
    .bind(draw)
    .fetch_one(f.handle.pool())
    .await?)
}

#[tokio::test]
async fn sweep_reads_every_draw_from_the_work_after_its_own_request() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let sent = draw(&f, ORDER, true).await?;
    let kept = draw(&f, ORDER, false).await?;
    let ban = draw(&f, BAN, false).await?;
    let old_words = rewritten(&f).await?;
    let nobodys = unlinked_draw(&f, ORDER, true).await?;
    let arrived = delivered(&f, true).await?;
    let unclear = delivered(&f, false).await?;
    bash(&f, f.requests[0], "make check").await?;
    sweep(&f.handle, Utc::now() + Duration::hours(1)).await?;

    let did = (None, Some(true), None, Some(false), None, None);
    assert_eq!(outcome(&f, sent).await?, did, "sent, and it never arrived");
    assert_eq!(
        outcome(&f, kept).await?,
        did,
        "kept back, from the same work"
    );
    assert_eq!(
        outcome(&f, ban).await?,
        (None, None, Some(false), Some(false), None, None)
    );
    let (censored, did, ..) = outcome(&f, old_words).await?;
    assert_eq!((censored.as_deref(), did), (Some("text_changed"), None));
    assert_eq!(
        outcome(&f, nobodys).await?,
        (Some("no_request".to_owned()), None, None, None, None, None),
        "a request of the session began one second later, and time proves nothing"
    );
    assert_eq!(reached(&f, arrived).await?, (Some(true), Some(false)));
    assert_eq!(
        reached(&f, unclear).await?,
        (Some(false), None),
        "nobody can say whose decision that supply was"
    );

    let since = Utc::now() - Duration::days(1);
    assert_eq!(draw_report(&f.handle, since).await?.at_prompts.draws, 7);
    sqlx::query(
        "WITH batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES ('test', '{}', '{}', 'test') RETURNING id)
         INSERT INTO eval.population_exclusions (session_id, operator_turn_id, reason, import_batch_id)
         SELECT r.session_id, r.operator_turn_id, 'probe_prompt', batch.id
           FROM batch, requests.requests r WHERE r.id = $1",
    )
    .bind(f.requests[0])
    .execute(f.handle.pool())
    .await?;
    let left = draw_report(&f.handle, since).await?;
    assert_eq!(
        left.at_prompts.draws, 1,
        "only the draw of no known request is outside the excluded turn"
    );
    sqlx::query("UPDATE eval.population_exclusions SET withdrawn_at = now()")
        .execute(f.handle.pool())
        .await?;
    assert_eq!(draw_report(&f.handle, since).await?.at_prompts.draws, 7);

    sqlx::query("UPDATE decisions.lesson_draws SET context_id = 1")
        .execute(f.handle.pool())
        .await?;
    held_again(&f, kept, "model").await?;
    held_again(&f, kept, "step").await?;
    let counted = draw_report(&f.handle, since).await?;
    assert_eq!(counted.at_prompts.draws, 7, "the dice were thrown once");
    assert_eq!(counted.after_a_step.draws, 1, "and once more for the steps");
    f._db.cleanup().await
}

async fn held_again(f: &Fixture, draw: i64, stage: &str) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO decisions.lesson_draws
                (attempt_id, lesson_id, session_id, lesson_revision, context_id, stage, chance, drawn, drawn_at)
         SELECT gen_random_uuid(), lesson_id, session_id, lesson_revision, context_id, $2, chance, drawn,
                drawn_at + interval '1 minute'
           FROM decisions.lesson_draws WHERE id = $1",
    )
    .bind(draw)
    .bind(stage)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn was_chosen(f: &Fixture, draw: i64, context: Option<i64>) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE decisions.lesson_draws SET stage = 'model_need', context_id = $2 WHERE id = $1",
    )
    .bind(draw)
    .bind(context)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn a_chosen_lesson_that_a_draw_could_keep_back_is_read_but_never_counted_as_held()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let held = draw(&f, ORDER, true).await?;
    let sent = delivered(&f, true).await?;
    let kept = draw(&f, ORDER, false).await?;
    was_chosen(&f, sent, Some(1)).await?;
    was_chosen(&f, kept, Some(1)).await?;
    assert!(
        was_chosen(&f, held, None).await.is_err(),
        "without its context nobody could say which draw came first"
    );
    bash(&f, f.requests[0], "make check").await?;
    sweep(&f.handle, Utc::now() + Duration::hours(1)).await?;

    let did = |arrived| (None, Some(true), None, Some(arrived), None, None);
    assert_eq!(outcome(&f, sent).await?, did(true));
    assert_eq!(outcome(&f, kept).await?, did(false));

    held_again(&f, kept, "model").await?;
    let since = Utc::now() - Duration::days(1);
    let report = draw_report(&f.handle, since).await?;
    assert_eq!(
        report.at_prompts.draws, 2,
        "the same lesson held later in that context still counts"
    );
    let weeks = &report.holds_by_week;
    assert_eq!(weeks.iter().map(|week| week.holds).sum::<i64>(), 2);
    assert!(weeks.iter().all(|week| week.stage == "model"));

    let figures = f.handle.lessons().lesson_draw_figures(since).await?;
    let counted: Vec<_> = figures
        .iter()
        .map(|row| (row.stage.as_str(), row.holds, row.drawn, row.arrived))
        .collect();
    assert_eq!(counted, [("model", 2, 1, 0), ("model_need", 2, 1, 1)]);
    f._db.cleanup().await
}

#[tokio::test]
async fn sweep_adds_a_later_repeat_once_the_context_has_ended() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let kept = draw(&f, BAN, false).await?;
    sweep(&f.handle, Utc::now() + Duration::hours(1)).await?;
    assert_eq!(outcome(&f, kept).await?.4, None, "the context goes on");

    bash(&f, f.requests[1], "make deploy").await?;
    sqlx::query(
        "INSERT INTO state.session_contexts (session_id, began_at, cause, reported_by)
         SELECT session_id, now() + interval '1 minute', 'compacted', 'proxy'
           FROM requests.requests WHERE id = $1",
    )
    .bind(f.requests[0])
    .execute(f.handle.pool())
    .await?;
    sweep(&f.handle, Utc::now() + Duration::hours(9)).await?;
    assert_eq!(
        outcome(&f, kept).await?,
        (None, None, Some(false), Some(false), Some(2), Some(true))
    );
    f._db.cleanup().await
}
