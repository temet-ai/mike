use chrono::{DateTime, Duration, SubsecRound as _, Utc};
use serde_json::json;

use super::sweep::{settle_items, sweep};
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::tests::{Fixture, lesson};

pub(crate) async fn bash(f: &Fixture, request: i64, command: &str) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO tools.uses
             (wire_tool_use_id, request_id, ord, tool_name, input, session_id)
         SELECT 'toolu_' || gen_random_uuid(), r.id,
                (SELECT count(*) FROM tools.uses u WHERE u.request_id = r.id), 'Bash', $2,
                r.session_id
           FROM requests.requests r WHERE r.id = $1",
    )
    .bind(request)
    .bind(json!({ "command": command }))
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn supplied(f: &Fixture, request: i64, text: &str) -> anyhow::Result<i64> {
    let lesson_id: i64 = sqlx::query_scalar(
        "INSERT INTO memory.lessons (project_id, kind_id, text, stage_id)
         SELECT project_id, kind_id, $2, stage_id FROM memory.lessons WHERE id = $1 RETURNING id",
    )
    .bind(f.lessons[0])
    .bind(text)
    .fetch_one(f.handle.pool())
    .await?;
    f.handle
        .lessons()
        .record_supplied_lessons(
            request,
            f.session,
            &[lesson(lesson_id, "tether", None)],
            Default::default(),
        )
        .await?;
    Ok(
        sqlx::query_scalar("SELECT id FROM memory.supplied_items WHERE lesson_id = $1")
            .bind(lesson_id)
            .fetch_one(f.handle.pool())
            .await?,
    )
}

type Held = (Option<String>, Option<String>, i32);

async fn held(f: &Fixture, item: i64) -> anyhow::Result<Held> {
    Ok(sqlx::query_as(
        "SELECT verdict, unsettled, revision FROM decisions.lesson_receipts
          WHERE supplied_item_id = $1",
    )
    .bind(item)
    .fetch_one(f.handle.pool())
    .await?)
}

async fn as_of(f: &Fixture, item: i64, at: DateTime<Utc>) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT verdict FROM decisions.lesson_receipt_log
          WHERE supplied_item_id = $1 AND verdict IS NOT NULL AND available_at <= $2
            AND (superseded_at IS NULL OR superseded_at > $2)",
    )
    .bind(item)
    .bind(at)
    .fetch_all(f.handle.pool())
    .await?)
}

fn settled(verdict: &str, revision: i32) -> Held {
    (Some(verdict.to_owned()), None, revision)
}

fn open(why: &str, revision: i32) -> Held {
    (None, Some(why.to_owned()), revision)
}

#[tokio::test]
async fn settle_items_settles_each_supply_from_the_calls_of_its_own_window() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let [first, second] = [f.requests[0], f.requests[1]];
    let used = supplied(&f, first, "Run `tool check --all`.").await?;
    let again = supplied(&f, second, "Always run `tool check --all`.").await?;
    let broken = supplied(&f, first, "Never run `tool start --all`.").await?;
    let absent = supplied(&f, first, "Before deploying, read the log.").await?;
    let vague = supplied(&f, first, "Keep answers short.").await?;
    bash(&f, first, "cd /w && tool check --all | tail -3").await?;
    bash(&f, first, "tool start --all").await?;
    bash(&f, second, "tool check --all").await?;

    let items = [used, again, broken, absent, vague];
    let early = settle_items(&f.handle, &items, Utc::now()).await?;
    assert_eq!(early.looked_at, 0, "a window that just closed waits");

    let now = Utc::now() + Duration::hours(1);
    let swept = settle_items(&f.handle, &items, now).await?;
    assert_eq!((swept.looked_at, swept.written, swept.settled), (5, 5, 3));
    assert_eq!(held(&f, used).await?, settled("used", 1));
    assert_eq!(held(&f, again).await?, open("already_doing", 1));
    assert_eq!(held(&f, broken).await?, settled("ignored", 1));
    assert_eq!(held(&f, absent).await?, settled("not_applicable", 1));
    assert_eq!(held(&f, vague).await?, open("no_checkable_action", 1));

    let unchanged = settle_items(&f.handle, &items, now + Duration::minutes(10)).await?;
    assert_eq!((unchanged.looked_at, unchanged.written), (0, 0));
    Ok(())
}

#[tokio::test]
async fn settle_items_revises_a_receipt_on_a_late_call_and_keeps_what_was_known_before()
-> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let text = "Use `scripts/cx test`, never `cargo test`.";
    let item = supplied(&f, f.requests[0], text).await?;
    bash(&f, f.requests[0], "scripts/cx test").await?;
    let first = Utc::now() + Duration::hours(1);
    settle_items(&f.handle, &[item], first).await?;
    assert_eq!(held(&f, item).await?, settled("used", 1));

    bash(&f, f.requests[0], "cargo test").await?;
    let second = first + Duration::hours(1);
    sqlx::query(
        "UPDATE memory.turn_facts f SET built_at = $1
           FROM sessions.sessions s WHERE s.id = f.session_id AND s.session_uuid = $2",
    )
    .bind(first + Duration::minutes(30))
    .bind(f.session)
    .execute(f.handle.pool())
    .await?;
    settle_items(&f.handle, &[item], second).await?;

    assert_eq!(held(&f, item).await?, open("conflict", 2));
    assert_eq!(
        as_of(&f, item, second - Duration::minutes(1)).await?,
        ["used"]
    );
    assert!(as_of(&f, item, second).await?.is_empty());
    let backdated = sqlx::query(
        "UPDATE decisions.lesson_receipts SET revision = 3, available_at = $2
          WHERE supplied_item_id = $1",
    )
    .bind(item)
    .bind(first)
    .execute(f.handle.pool())
    .await;
    assert!(backdated.is_err(), "a revision cannot be available earlier");
    let silent = sqlx::query(
        "UPDATE decisions.lesson_receipts SET verdict = 'ignored', unsettled = NULL
          WHERE supplied_item_id = $1",
    )
    .bind(item)
    .execute(f.handle.pool())
    .await;
    assert!(silent.is_err(), "a changed verdict needs its own revision");
    Ok(())
}

#[tokio::test]
async fn settle_items_takes_back_a_receipt_the_operator_judged_otherwise() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let item = supplied(&f, f.requests[0], "Before deploying, read the log.").await?;
    let first = Utc::now() + Duration::hours(1);
    settle_items(&f.handle, &[item], first).await?;
    assert_eq!(held(&f, item).await?, settled("not_applicable", 1));

    sqlx::query(
        "INSERT INTO memory.supplied_item_verdicts
                (supplied_item_id, verdict, rationale, model, input_text, hand_verdict, hand_checked_at)
         VALUES ($1, 'not_applicable', '', 'claude/sonnet', '', 'used', $2)",
    )
    .bind(item)
    .bind(first + Duration::minutes(1))
    .execute(f.handle.pool())
    .await?;
    settle_items(&f.handle, &[item], first + Duration::hours(1)).await?;

    assert_eq!(held(&f, item).await?, open("conflict", 2));
    Ok(())
}

#[tokio::test]
async fn sweep_keeps_an_earlier_draw_once_and_ties_it_to_no_supply() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let item = supplied(&f, f.requests[0], "Keep answers short.").await?;
    sqlx::query(
        "WITH given AS (UPDATE memory.supplied_items SET chance = 0.05 WHERE id = $1
                        RETURNING lesson_id, session_id)
         INSERT INTO decisions.records
                (created_at, point, mode, question_set, question_set_hash, model_requested, state,
                 questions, request_body, outcome, composed, applied, session_id)
         SELECT now() - interval '40 days', 'lesson_supply', 'on', 'test_v1', 'h', 'local/small-1',
                '{}', '{}', '{}', 'ok',
                jsonb_build_object('verdict', jsonb_build_object(
                    'let_through', jsonb_build_array(lesson_id), 'let_through_chance', 0.05)),
                'held', session_id
           FROM given",
    )
    .bind(item)
    .execute(f.handle.pool())
    .await?;
    sweep(&f.handle, Utc::now()).await?;
    sweep(&f.handle, Utc::now()).await?;

    let draws: Vec<(String, f64, Option<i64>)> =
        sqlx::query_as("SELECT stage, chance, supplied_item_id FROM decisions.let_through_lessons")
            .fetch_all(f.handle.pool())
            .await?;
    assert_eq!(draws, [("legacy".to_owned(), 0.05, None)]);
    f._db.cleanup().await
}

#[tokio::test]
async fn sweep_dates_history_from_its_evidence_and_live_receipts_from_the_sweep()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let closed = (Utc::now() - Duration::days(3)).trunc_subsecs(0);
    let old = supplied(&f, f.requests[0], "Run `tool check --all`.").await?;
    let live = supplied(&f, f.requests[1], "Run `tool check --all` first.").await?;
    sqlx::query(
        "WITH item AS (UPDATE memory.supplied_items SET supplied_at = $2 WHERE id = $1
                       RETURNING request_id)
         UPDATE memory.operator_turns ot SET closed_at = $2
           FROM item JOIN requests.requests r ON r.id = item.request_id
          WHERE ot.id = r.operator_turn_id",
    )
    .bind(old)
    .bind(closed)
    .execute(f.handle.pool())
    .await?;
    sqlx::query("UPDATE decisions.lesson_receipt_sources SET installed_at = $1")
        .bind(closed + Duration::days(2))
        .execute(f.handle.pool())
        .await?;
    let now = (Utc::now() + Duration::hours(1)).trunc_subsecs(0);
    sweep(&f.handle, now).await?;

    let dates: Vec<(i64, DateTime<Utc>)> = sqlx::query_as(
        "SELECT supplied_item_id, available_at FROM decisions.lesson_receipts ORDER BY 1",
    )
    .fetch_all(f.handle.pool())
    .await?;
    let after = |id: i64, from: DateTime<Utc>| {
        dates
            .iter()
            .find(|(item, _)| *item == id)
            .map(|(_, at)| (*at - from).num_milliseconds())
    };
    assert_eq!(after(old, closed), Some(30 * 60 * 1000));
    assert_eq!(after(live, now), Some(0));
    f._db.cleanup().await
}

async fn retried(f: &Fixture, with_the_lesson: bool) -> anyhow::Result<i64> {
    let (carrier, retry) = (f.requests[0], f.requests[1]);
    let item = supplied(f, carrier, "Run `make check` before you end.").await?;
    bash(f, carrier, "make check").await?;
    sqlx::query(
        "WITH failed AS (
             UPDATE requests.requests SET status_id = (
                    SELECT id FROM requests.statuses WHERE code = 'error') WHERE id = $1
             RETURNING operator_turn_id),
         again AS (
             UPDATE requests.requests SET operator_turn_id = failed.operator_turn_id
               FROM failed WHERE requests.requests.id = $2),
         texts AS (
             SELECT * FROM (VALUES
                    (1, 'Lesson [lesson:' || (SELECT lesson_id FROM memory.supplied_items WHERE id = $4)
                        || '] [rule]: Run `make check` before you end.'),
                    (2, 'the last words of the failed request'),
                    (3, 'the last words of the next one')) AS t(n, text)),
         said AS (
             INSERT INTO messages.messages (message_sha256, body, byte_size, role_id)
             SELECT md5($4 || ' ' || n) || md5(n || ' ' || $4),
                    jsonb_build_object('content', text), length(text), r.id
               FROM texts, (SELECT id FROM messages.roles WHERE code = 'user') r
             RETURNING id, body ->> 'content' AS text)
         INSERT INTO requests.messages (request_id, message_id, ord)
         SELECT carried.request_id, said.id, texts.n
           FROM (VALUES ($1, 1), ($1, 2), ($2, CASE WHEN $3 THEN 1 END), ($2, 3))
                    AS carried(request_id, n)
           JOIN texts USING (n)
           JOIN said USING (text)",
    )
    .bind(carrier)
    .bind(retry)
    .bind(with_the_lesson)
    .bind(item)
    .execute(f.handle.pool())
    .await?;
    Ok(item)
}

#[tokio::test]
async fn settle_items_credits_nothing_done_in_a_request_that_failed() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let item = retried(&f, true).await?;
    bash(&f, f.requests[1], "make check").await?;
    settle_items(&f.handle, &[item], Utc::now() + Duration::hours(1)).await?;
    let (verdict, unsettled, _) = held(&f, item).await?;
    assert_eq!(
        (verdict, unsettled.as_deref()),
        (None, Some("already_doing")),
        "it ran the command before the request that got through"
    );
    Ok(())
}

#[tokio::test]
async fn settle_items_takes_no_later_request_for_a_retry_without_the_message_that_held_the_lesson()
-> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let item = retried(&f, false).await?;
    bash(&f, f.requests[1], "make check").await?;
    settle_items(&f.handle, &[item], Utc::now() + Duration::hours(1)).await?;
    let (verdict, unsettled, _) = held(&f, item).await?;
    assert_eq!((verdict, unsettled.as_deref()), (None, Some("not_exposed")));
    Ok(())
}
