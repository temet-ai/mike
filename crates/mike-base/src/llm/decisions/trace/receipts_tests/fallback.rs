use std::time::Duration;

use anyhow::Context as _;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Lesson, lesson};
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::{DecisionMode, DecisionSubject};
use crate::llm::decisions::trace::fixtures::{ATTEMPT, Stage, asks, stage, stage_of_its_own};
use crate::llm::decisions::trace::receipts::CONFIRM_FALLBACK_LESSONS;
use crate::llm::decisions::trace::{ItemTrace, Trace, confirm_sent_lessons, settled};
use crate::llm::decisions::typed_stub;

const NOTHING_THAT_MATTERS: &str = "UPDATE decisions.attempts SET took_ms = 387 WHERE id = $1";

const NO_PROOF: &[(&str, &str)] = &[
    (
        "the supply predates the attempt",
        "UPDATE memory.supplied_items SET supplied_at = now() - interval '1 day' WHERE decision_attempt = $1",
    ),
    (
        "the question set is not the one with the missing effect",
        "UPDATE decisions.opportunities SET variant = 'another_version'
          WHERE id = (SELECT opportunity_id FROM decisions.attempts WHERE id = $1)",
    ),
    (
        "the lesson was offered and never arrived",
        "DELETE FROM memory.supplied_items WHERE decision_attempt = $1",
    ),
    (
        "the supply names another decision",
        "UPDATE memory.supplied_items SET decision_attempt = gen_random_uuid() WHERE decision_attempt = $1",
    ),
    (
        "which decision sent it is not known",
        "UPDATE memory.supplied_items SET decision_known = false WHERE decision_attempt = $1",
    ),
    (
        "another revision was sent",
        "UPDATE memory.supplied_items SET lesson_revision = 2 WHERE decision_attempt = $1",
    ),
    (
        "another route",
        "UPDATE memory.supplied_items SET route = 'proxy' WHERE decision_attempt = $1",
    ),
    (
        "chosen by its situation",
        "UPDATE memory.supplied_items SET chosen_by = 'situation' WHERE decision_attempt = $1",
    ),
    (
        "given after a tool step",
        "UPDATE memory.supplied_items SET given_at = 'step' WHERE decision_attempt = $1",
    ),
    (
        "drawn by chance",
        "UPDATE memory.supplied_items SET chance = 0.99 WHERE decision_attempt = $1",
    ),
    (
        "supplied more than seven days ago",
        "UPDATE memory.supplied_items SET supplied_at = now() - interval '8 days' WHERE decision_attempt = $1",
    ),
    (
        "supplied twice on one request",
        "INSERT INTO memory.supplied_items
                (session_id, request_id, item_kind, lesson_id, route, item_text, chance, chosen_by,
                 given_at, decision_known, lesson_revision, decision_attempt)
         SELECT session_id, request_id, item_kind, lesson_id, route, item_text, chance, chosen_by,
                given_at, decision_known, lesson_revision, decision_attempt
           FROM memory.supplied_items WHERE decision_attempt = $1",
    ),
    (
        "no request is known for the decision",
        "WITH another AS (
             INSERT INTO decisions.attempts
                    (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, asked_at)
             SELECT gen_random_uuid(), opportunity_id, role, origin, outcome, answerer, answerer_revision, asked_at
               FROM decisions.attempts WHERE id = $1 RETURNING id
         )
         UPDATE decisions.attempt_requests SET attempt_id = another.id FROM another WHERE attempt_id = $1",
    ),
    (
        "the decision was made for another request",
        "UPDATE decisions.attempt_requests a
            SET request_id = (SELECT max(r.id) FROM requests.requests r WHERE r.id <> a.request_id)
          WHERE a.attempt_id = $1",
    ),
    (
        "the request was not found by its prompt",
        "UPDATE decisions.attempt_requests SET how = 'request' WHERE attempt_id = $1",
    ),
    (
        "the decision was answered",
        "UPDATE decisions.attempts SET outcome = 'answered' WHERE id = $1",
    ),
    (
        "the call failed in another way",
        "UPDATE decisions.attempts SET outcome = 'http_error' WHERE id = $1",
    ),
    (
        "the attempt was only a comparison",
        "UPDATE decisions.attempts SET role = 'comparison' WHERE id = $1",
    ),
    (
        "an earlier answer was read again",
        "UPDATE decisions.attempts SET origin = 'reused' WHERE id = $1",
    ),
];

const NOT_THIS_FAULT: &[(&str, &str)] = &[
    (
        "nothing acts in shadow",
        "UPDATE decisions.opportunities SET mode = 'shadow'
          WHERE id = (SELECT opportunity_id FROM decisions.attempts WHERE id = $1)",
    ),
    (
        "rebuilt from an old record",
        "UPDATE decisions.opportunities SET origin = 'backfill'
          WHERE id = (SELECT opportunity_id FROM decisions.attempts WHERE id = $1)",
    ),
    (
        "the decider was not to be asked",
        "UPDATE decisions.opportunities SET eligibility = 'settled_by_rule', reason = 'a rule'
          WHERE id = (SELECT opportunity_id FROM decisions.attempts WHERE id = $1)",
    ),
    (
        "another decision point",
        "UPDATE decisions.opportunities SET point = 'capture_receipt'
          WHERE id = (SELECT opportunity_id FROM decisions.attempts WHERE id = $1)",
    ),
    (
        "another session",
        "UPDATE decisions.opportunities SET session_id = NULL
          WHERE id = (SELECT opportunity_id FROM decisions.attempts WHERE id = $1)",
    ),
    (
        "asked about another thing",
        "UPDATE decisions.items SET item_key = 'prompt:another/' || split_part(item_key, '/', 2)
          WHERE opportunity_id = (SELECT opportunity_id FROM decisions.attempts WHERE id = $1)",
    ),
    (
        "asked under another question",
        "UPDATE decisions.items SET question_key = 'step_' || split_part(question_key, '_', 2)
          WHERE opportunity_id = (SELECT opportunity_id FROM decisions.attempts WHERE id = $1)",
    ),
    (
        "left out of the call",
        "UPDATE decisions.items SET left_out_by = 'no_room'
          WHERE opportunity_id = (SELECT opportunity_id FROM decisions.attempts WHERE id = $1)",
    ),
    (
        "a situational lesson waits for an answer",
        "INSERT INTO decisions.items
                (opportunity_id, question_key, axis, item_key, position, target_type)
         SELECT i.opportunity_id, 'situation_' || split_part(i.question_key, '_', 2), 'situation_*',
                i.item_key, i.position, i.target_type
           FROM decisions.items i JOIN decisions.attempts t ON t.opportunity_id = i.opportunity_id
          WHERE t.id = $1",
    ),
    (
        "a draw decided about the lesson",
        "INSERT INTO decisions.lesson_draws (attempt_id, lesson_id, session_id, stage, chance, drawn)
         SELECT decision_attempt, lesson_id, session_id, 'model', 0.05, true
           FROM memory.supplied_items WHERE decision_attempt = $1",
    ),
    (
        "the decision names this lesson as held",
        "INSERT INTO decisions.effects (attempt_id, item_id, opportunity_id, consumer, action, decided_at)
         SELECT t.id, i.id, i.opportunity_id, 'lesson_supply', 'held', now()
           FROM decisions.attempts t
           JOIN memory.supplied_items s ON s.decision_attempt = t.id
           JOIN decisions.items i
             ON i.opportunity_id = t.opportunity_id AND i.question_key = 'lesson_' || s.lesson_id
          WHERE t.id = $1",
    ),
    (
        "the decision names this lesson as a fallback already",
        "INSERT INTO decisions.effects
                (attempt_id, item_id, opportunity_id, consumer, action, overridden_by, decided_at)
         SELECT t.id, i.id, i.opportunity_id, 'lesson_supply', 'sent', 'fallback', now()
           FROM decisions.attempts t
           JOIN memory.supplied_items s ON s.decision_attempt = t.id
           JOIN decisions.items i
             ON i.opportunity_id = t.opportunity_id AND i.question_key = 'lesson_' || s.lesson_id
          WHERE t.id = $1",
    ),
    (
        "the decision names another lesson of the call",
        "INSERT INTO decisions.effects (attempt_id, item_id, opportunity_id, consumer, action, decided_at)
         SELECT t.id, i.id, i.opportunity_id, 'lesson_supply', 'no_answer', now()
           FROM decisions.attempts t
           JOIN memory.supplied_items s ON s.decision_attempt = t.id
           JOIN decisions.items i
             ON i.opportunity_id = t.opportunity_id AND i.question_key <> 'lesson_' || s.lesson_id
          WHERE t.id = $1",
    ),
    (
        "nothing at all was stored about what was done",
        "WITH another AS (
             INSERT INTO decisions.attempts
                    (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, asked_at)
             SELECT gen_random_uuid(), opportunity_id, role, origin, outcome, answerer, answerer_revision, asked_at
               FROM decisions.attempts WHERE id = $1 RETURNING id
         )
         UPDATE decisions.effects SET attempt_id = another.id FROM another WHERE attempt_id = $1",
    ),
    (
        "the call came to a score",
        "UPDATE decisions.effects SET effective = '{\"score\": 0.4}' WHERE attempt_id = $1",
    ),
    (
        "the call is said to have sent something",
        "UPDATE decisions.effects SET action = 'sent', status = 'intended' WHERE attempt_id = $1",
    ),
    (
        "decided more than seven days ago",
        "UPDATE decisions.effects SET decided_at = now() - interval '8 days' WHERE attempt_id = $1",
    ),
];

async fn another_lesson(stage: &Stage, one: &Lesson, text: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.lessons (kind_id, text, project_id)
         SELECT kind_id, $2, project_id FROM memory.lessons WHERE id = $1 RETURNING id",
    )
    .bind(one.id)
    .bind(text)
    .fetch_one(stage.persist.pool())
    .await?)
}

async fn ran_out_of_time(stage: &Stage, one: &Lesson, lessons: &[i64]) -> anyhow::Result<Uuid> {
    stage.never_answers().await;
    let mut overlay = typed_stub::overlay(&stage.server.uri());
    typed_stub::answer_within(&mut overlay, Duration::from_millis(1));
    let decider = Decider::with_mode(&stage.persist, &overlay, "lesson_supply", DecisionMode::On);
    let prompt = format!("prompt:{}", Uuid::new_v4());
    let keys: Vec<String> = lessons.iter().map(|id| format!("lesson_{id}")).collect();
    let items = lessons
        .iter()
        .map(|id| {
            let item = ItemTrace {
                revision: Some("1".to_owned()),
                ..ItemTrace::of(format!("{prompt}/lesson:{id}"))
            };
            (format!("lesson_{id}"), item)
        })
        .collect();
    let subject = DecisionSubject {
        session_id: Some(one.session),
        trace: Trace {
            subject_key: Some(prompt),
            items,
            ..Trace::default()
        },
        ..DecisionSubject::default()
    };
    let (asked, pending) = decider
        .ask_unrecorded(
            "lesson_supply_v5",
            json!({ "task": Uuid::new_v4().to_string() }),
            asks(&keys.iter().map(String::as_str).collect::<Vec<_>>()),
            subject,
            json!({}),
        )
        .await;
    let composed = asked.composed(json!({ "score": 0.0 }));
    pending
        .context("a call to record")?
        .record(composed, "none")
        .await;
    settled(&stage.persist).await;
    let attempt = asked.attempt_id.context("an attempt")?;
    sqlx::query(
        "INSERT INTO decisions.attempt_requests (attempt_id, request_id, how) VALUES ($1, $2, 'prompt')",
    )
    .bind(attempt)
    .bind(one.request)
    .execute(stage.persist.pool())
    .await?;
    Ok(attempt)
}

async fn arrived(
    stage: &Stage,
    one: &Lesson,
    attempt: Uuid,
    lesson_id: i64,
) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.supplied_items
                (session_id, request_id, item_kind, lesson_id, route, item_text, chance, chosen_by,
                 given_at, decision_known, lesson_revision, decision_attempt)
         VALUES ($1, $2, 'lesson', $3, 'tether', 'text', 1, 'text', 'prompt', true, 1, $4)
         RETURNING id",
    )
    .bind(one.session)
    .bind(one.request)
    .bind(lesson_id)
    .bind(attempt)
    .fetch_one(stage.persist.pool())
    .await?)
}

fn take_effects(row: &mut Value) -> Value {
    row.as_object_mut()
        .and_then(|row| row.remove("effects"))
        .unwrap_or_default()
}

async fn receipts_after(stage: &Stage, attempt: Uuid, change: &'static str) -> anyhow::Result<i64> {
    let mut tx = stage.persist.pool().begin().await?;
    let changed = sqlx::query(change)
        .bind(attempt)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    anyhow::ensure!(changed > 0, "the case changed nothing");
    sqlx::query(CONFIRM_FALLBACK_LESSONS)
        .execute(&mut *tx)
        .await?;
    let receipts = sqlx::query_scalar(
        "SELECT count(*) FROM decisions.effects WHERE attempt_id = $1 AND status = 'delivered'",
    )
    .bind(attempt)
    .fetch_one(&mut *tx)
    .await?;
    tx.rollback().await?;
    Ok(receipts)
}

#[tokio::test]
async fn a_fallback_that_arrived_gets_one_receipt_and_no_answer() -> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    let one = lesson(&stage).await?;
    let second = another_lesson(&stage, &one, "a second lesson").await?;
    let only_offered = another_lesson(&stage, &one, "a third lesson").await?;
    let attempt = ran_out_of_time(&stage, &one, &[one.id, second, only_offered]).await?;
    let mut before = stage.row(ATTEMPT, attempt).await?;
    let effects_before = take_effects(&mut before);
    assert_eq!(
        (&before["outcome"], &before["answers"]),
        (&json!("timeout"), &Value::Null)
    );
    let mut supplied = Vec::new();
    for id in [one.id, second] {
        supplied.push((id, arrived(&stage, &one, attempt, id).await?));
    }

    let (first, at_once) = tokio::join!(
        confirm_sent_lessons(&stage.persist),
        confirm_sent_lessons(&stage.persist)
    );
    first?;
    at_once?;
    confirm_sent_lessons(&stage.persist).await?;

    let mut after = stage.row(ATTEMPT, attempt).await?;
    let effects = take_effects(&mut after);
    assert_eq!(after, before);
    assert_eq!(effects["the call"], effects_before["the call"]);
    assert_eq!(effects[format!("lesson_{only_offered}")], Value::Null);
    for (id, item) in supplied {
        let effect = &effects[format!("lesson_{id}")];
        let place = json!(format!("supplied_item:{item}"));
        assert_eq!(
            (&effect["receipt"], &effect["destination"]),
            (&place, &place)
        );
        assert_eq!(
            (
                &effect["action"],
                &effect["overridden_by"],
                &effect["status"]
            ),
            (&json!("sent"), &json!("fallback"), &json!("delivered"))
        );
        assert_eq!(
            (
                &effect["deliveries"],
                &effect["effective"],
                &effect["chance"]
            ),
            (&json!(1), &Value::Null, &Value::Null)
        );
    }
    let (stored, labels): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM decisions.effects WHERE attempt_id = $1),
                (SELECT count(*) FROM decisions.evidence v
                   JOIN decisions.items i ON i.id = v.item_id
                   JOIN decisions.attempts t ON t.opportunity_id = i.opportunity_id
                  WHERE t.id = $1)",
    )
    .bind(attempt)
    .fetch_one(stage.persist.pool())
    .await?;
    assert_eq!((stored, labels), (3, 0));
    Ok(())
}

#[tokio::test]
async fn a_supply_without_the_whole_proof_gets_no_receipt() -> anyhow::Result<()> {
    let Some(stage) = stage_of_its_own().await? else {
        return Ok(());
    };
    let one = lesson(&stage).await?;
    lesson(&stage).await?;
    let second = another_lesson(&stage, &one, "a second lesson").await?;
    let attempt = ran_out_of_time(&stage, &one, &[one.id, second]).await?;
    arrived(&stage, &one, attempt, one.id).await?;
    let proven = receipts_after(&stage, attempt, NOTHING_THAT_MATTERS).await?;
    assert_eq!(proven, 1);
    for (case, change) in NO_PROOF.iter().chain(NOT_THIS_FAULT) {
        let receipts = receipts_after(&stage, attempt, change)
            .await
            .with_context(|| (*case).to_owned())?;
        assert_eq!(receipts, 0, "{case}");
    }
    Ok(())
}
