use chrono::{Duration, Utc};
use serde_json::{Value, json};

use super::{Asked, Opportunity, Window, comparisons, records, unavailable_because};
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::tests::{Fixture, lesson};

async fn asked_about(f: &Fixture, verdict: Value) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO decisions.records
             (created_at, point, mode, question_set, question_set_hash, model_requested, state,
              questions, request_body, outcome, composed, applied, session_id, request_id)
         SELECT min(t.created_at) - interval '1 second', 'lesson_supply', 'on', 'test_v1', 'h',
                'test/model', $1, '{}', '{}', 'ok', $2, 'held', s.id, 0
           FROM sessions.sessions s JOIN memory.operator_turns t ON t.session_id = s.id
          WHERE s.session_uuid = $3
          GROUP BY s.id",
    )
    .bind(json!({"lessons": {
        (f.lessons[0].to_string()): {"kind": "correction", "text": "When a, do b"},
        (f.lessons[1].to_string()): {"kind": "correction", "text": "When c, do d"},
    }}))
    .bind(json!({ "verdict": verdict }))
    .bind(f.session)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn first_turn_ran_a_check_and_was_corrected(f: &Fixture) -> anyhow::Result<()> {
    sqlx::query(
        "WITH turn AS (
             UPDATE memory.operator_turns
                SET closed_at = now() + interval '30 minutes', reaction = 'corrected',
                    outcome_projected_at = now(), opened_by = 'operator',
                    total_output_tokens = 120
              WHERE start_request_id = $1
              RETURNING id),
         request AS (
             UPDATE requests.requests SET model = 'model-a' WHERE id = $1)
         UPDATE memory.turn_facts f
            SET last_change_use_id = 1, last_change_at = now(),
                checks_run = jsonb_build_array(
                    jsonb_build_object('at', now() - interval '1 minute', 'exit_code', 1),
                    jsonb_build_object('at', now() + interval '1 minute', 'exit_code', 0))
           FROM turn WHERE f.operator_turn_id = turn.id",
    )
    .bind(f.requests[0])
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn our_model_judged_it_used(f: &Fixture) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.supplied_item_verdicts
             (supplied_item_id, verdict, rationale, model, input_text)
         SELECT i.id, 'used', '', 'local/small-1', '' FROM memory.supplied_items i
          WHERE i.lesson_id = $1",
    )
    .bind(f.lessons[0])
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn one_given_and_one_held_back(f: &Fixture) -> anyhow::Result<Window> {
    let (given, held) = (f.lessons[0], f.lessons[1]);
    first_turn_ran_a_check_and_was_corrected(f).await?;
    asked_about(
        f,
        json!({
            "keep": [given], "hold": [held], "comes_up_at": 0.35,
            "chances": [[given, 0.9], [held, 0.1]],
            "situations": [[given, 0.8], [held, 0.6]],
        }),
    )
    .await?;
    f.handle
        .lessons()
        .record_supplied_lessons(
            f.requests[0],
            f.session,
            &[lesson(given, "tether", None)],
            Default::default(),
        )
        .await?;
    our_model_judged_it_used(f).await?;
    Ok(Window {
        start: Utc::now() - Duration::hours(1),
        end: Utc::now() + Duration::hours(1),
    })
}

async fn after_the_window(f: &Fixture, update: &'static str) -> anyhow::Result<()> {
    sqlx::query(update)
        .bind(f.lessons[0])
        .bind(Utc::now() + Duration::hours(2))
        .execute(f.handle.pool())
        .await?;
    Ok(())
}

async fn given_lesson(f: &Fixture, window: &Window) -> anyhow::Result<Opportunity> {
    let (_, opportunities) = records(f.handle.pool(), window).await?;
    opportunities
        .into_iter()
        .find(|read| read.lesson_id == f.lessons[0])
        .ok_or_else(|| anyhow::anyhow!("the given lesson was not read"))
}

#[tokio::test]
async fn records_after_the_window_leave_the_outcome_unknown() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let window = one_given_and_one_held_back(&f).await?;
    after_the_window(
        &f,
        "UPDATE memory.supplied_item_verdicts v
            SET hand_verdict = 'ignored', hand_checked_at = $2
           FROM memory.supplied_items i
          WHERE i.id = v.supplied_item_id AND i.lesson_id = $1",
    )
    .await?;
    let checked_later = given_lesson(&f, &window).await?;
    assert_eq!(checked_later.use_verdict.as_deref(), Some("used"));
    assert!(checked_later.use_verdict_is_ours);

    after_the_window(
        &f,
        "WITH given AS (
             SELECT i.id, q.operator_turn_id
               FROM memory.supplied_items i JOIN requests.requests q ON q.id = i.request_id
              WHERE i.lesson_id = $1),
         judged AS (
             UPDATE memory.supplied_item_verdicts v SET judged_at = $2
               FROM given WHERE v.supplied_item_id = given.id),
         facts AS (
             UPDATE memory.turn_facts f SET built_at = $2
               FROM given WHERE f.operator_turn_id = given.operator_turn_id)
         UPDATE memory.operator_turns t SET closed_at = $2, outcome_projected_at = $2
           FROM given WHERE t.id = given.operator_turn_id",
    )
    .await?;
    let read = given_lesson(&f, &window).await?;
    assert!(read.given_in_time && read.turn_id.is_some(), "{read:?}");
    assert_eq!((&read.use_verdict, &read.reaction), (&None, &None));
    assert!(
        !read.use_verdict_is_ours && !read.reaction_is_ours,
        "{read:?}"
    );
    assert_eq!(
        (read.check_after_last_change, read.checks_failed),
        (None, None)
    );
    assert_eq!(read.output_tokens, None);

    after_the_window(
        &f,
        "UPDATE memory.supplied_items SET supplied_at = $2 WHERE lesson_id = $1",
    )
    .await?;
    assert!(!given_lesson(&f, &window).await?.given_in_time);
    Ok(())
}

#[tokio::test]
async fn comparisons_read_what_was_given_held_back_and_absent() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let (given, held) = (f.lessons[0], f.lessons[1]);
    let window = one_given_and_one_held_back(&f).await?;
    asked_about(
        &f,
        json!({
            "keep": [], "hold": [], "not_yet": [held], "comes_up_at": 0.35,
            "chances": [[held, 0.7], [given, 0.7]],
            "situations": [[held, 0.1]],
        }),
    )
    .await?;

    let (asked, opportunities) = records(f.handle.pool(), &window).await?;

    assert_eq!(
        asked,
        Asked {
            lessons: 4,
            situation_came_up: 2,
            situation_absent: 1,
            situation_not_recorded: 1,
        }
    );
    let [first, second] = opportunities.as_slice() else {
        anyhow::bail!("two situations came up: {opportunities:?}");
    };
    assert_eq!((first.lesson_id, first.decision.as_str()), (given, "keep"));
    assert_eq!((second.lesson_id, second.decision.as_str()), (held, "hold"));
    assert_eq!((first.given_in_time, second.given_in_time), (true, false));
    assert_eq!(first.use_verdict.as_deref(), Some("used"));
    assert!(first.use_verdict_is_ours && !second.use_verdict_is_ours);
    assert_ne!(first.revision, second.revision);
    for read in [first, second] {
        assert!(
            read.revision.is_some() && read.project.is_some(),
            "{read:?}"
        );
        assert!(
            read.turn_id.is_some() && read.opened_by_operator,
            "{read:?}"
        );
        assert!(!read.already_there && !read.reaction_is_ours, "{read:?}");
        assert_eq!(read.model.as_deref(), Some("model-a"));
        assert_eq!(read.reaction.as_deref(), Some("corrected"));
        assert_eq!(read.check_after_last_change, Some(0));
        assert_eq!(read.output_tokens, Some(120));
    }
    let report = comparisons(f.handle.pool(), &window).await?;
    assert_eq!(report["state"], "read");
    assert_eq!(report["tasks"]["only_one_side"], 2);
    f._db.cleanup().await
}

#[test]
fn unavailable_because_covers_limits_and_missing_objects_only() {
    for code in ["57014", "55P03", "42P01", "42703"] {
        assert!(unavailable_because(code).is_some(), "{code}");
    }
    for code in ["42601", "25006", "08006"] {
        assert_eq!(unavailable_because(code), None, "{code}");
    }
}
