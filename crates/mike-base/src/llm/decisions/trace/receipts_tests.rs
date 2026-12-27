mod fallback;

use anyhow::Context as _;
use chrono::Utc;
use serde_json::{Value, json};
use uuid::Uuid;

use super::fixtures::{ATTEMPT, Stage, asks, stage, yes};
use super::{Delivery, ItemEffect, confirm, confirm_sent_lessons, settled};
use crate::llm::decisions::point::Asked;
use crate::llm::decisions::record::DecisionSubject;

pub(super) struct Lesson {
    pub id: i64,
    pub session: i64,
    request: i64,
}

pub(super) async fn lesson(stage: &Stage) -> anyhow::Result<Lesson> {
    let session = stage.session().await?;
    let pool = stage.persist.pool();
    let (project, uuid): (i64, Uuid) =
        sqlx::query_as("SELECT project_id, session_uuid FROM sessions.sessions WHERE id = $1")
            .bind(session)
            .fetch_one(pool)
            .await?;
    crate::store::persistence::test_support::seed_session_turns(
        pool,
        &uuid.to_string(),
        project,
        1,
    )
    .await?;
    let request = sqlx::query_scalar("SELECT max(id) FROM requests.requests WHERE session_id = $1")
        .bind(session)
        .fetch_one(pool)
        .await?;
    let id = sqlx::query_scalar(
        "INSERT INTO memory.lessons (kind_id, text, project_id)
         SELECT id, 'a lesson', $1 FROM memory.lesson_kinds ORDER BY id LIMIT 1 RETURNING id",
    )
    .bind(project)
    .fetch_one(pool)
    .await?;
    Ok(Lesson {
        id,
        session,
        request,
    })
}

async fn sent(stage: &Stage, lesson: &Lesson, request: i64) -> anyhow::Result<Asked> {
    let key = format!("lesson_{}", lesson.id);
    stage.answers(200, json!({ key.clone(): yes(0.9) })).await;
    let decider = stage.decider("lesson_supply");
    let subject = DecisionSubject {
        session_id: Some(lesson.session),
        request_id: Some(request),
        ..DecisionSubject::default()
    };
    let asked = decider
        .ask(
            "capture_v1",
            json!({ "task": Uuid::new_v4().to_string() }),
            asks(&[&key]),
            subject,
            json!({}),
        )
        .await;
    let effect = ItemEffect {
        chance: Some(0.05),
        ..ItemEffect::new(key, "lesson_supply", "sent")
    };
    decider
        .mark_items(&asked, json!({}), "sent", &[effect])
        .await;
    Ok(asked)
}

pub(super) async fn supply(
    stage: &Stage,
    lesson: &Lesson,
    attempt: Option<Uuid>,
    chance: f64,
) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.supplied_items
                (session_id, request_id, item_kind, lesson_id, route, item_text, chance, decision_attempt)
         VALUES ($1, $2, 'lesson', $3, 'tether', 'text', $4, $5) RETURNING id",
    )
    .bind(lesson.session)
    .bind(lesson.request)
    .bind(lesson.id)
    .bind(chance)
    .bind(attempt)
    .fetch_one(stage.persist.pool())
    .await?)
}

async fn effect(stage: &Stage, asked: &Asked) -> anyhow::Result<Value> {
    let id = asked.attempt_id.context("an attempt")?;
    let row = stage.row(ATTEMPT, id).await?;
    let effects = row["effects"].as_object().context("effects")?;
    Ok(effects.values().next().context("one effect")?.clone())
}

#[tokio::test]
async fn a_sent_lesson_arrived_only_when_a_supply_names_its_decision_and_its_chance()
-> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    let one = lesson(&stage).await?;
    let (first, second) = (sent(&stage, &one, 0).await?, sent(&stage, &one, 0).await?);
    settled(&stage.persist).await;
    supply(&stage, &one, None, 0.05).await?;
    supply(&stage, &one, first.attempt_id, 1.0).await?;
    confirm_sent_lessons(&stage.persist).await?;
    assert_eq!(effect(&stage, &first).await?["status"], json!("intended"));
    assert_eq!(effect(&stage, &second).await?["status"], json!("intended"));

    let item = supply(&stage, &one, second.attempt_id, 0.05).await?;
    confirm_sent_lessons(&stage.persist).await?;
    supply(&stage, &one, second.attempt_id, 0.05).await?;
    confirm_sent_lessons(&stage.persist).await?;
    confirm_sent_lessons(&stage.persist).await?;
    assert_eq!(effect(&stage, &first).await?["status"], json!("intended"));
    let arrived = effect(&stage, &second).await?;
    assert_eq!(arrived["status"], json!("delivered"));
    assert_eq!(arrived["receipt"], json!(format!("supplied_item:{item}")));
    assert_eq!(arrived["deliveries"], json!(2));
    Ok(())
}

#[tokio::test]
async fn sweeps_never_credit_one_supply_to_a_second_decision_of_the_same_request()
-> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    let one = lesson(&stage).await?;
    let earlier = sent(&stage, &one, one.request).await?;
    let newest = sent(&stage, &one, one.request).await?;
    settled(&stage.persist).await;
    supply(&stage, &one, None, 0.05).await?;
    supply(&stage, &one, newest.attempt_id, 0.05).await?;
    for _ in 0..3 {
        confirm_sent_lessons(&stage.persist).await?;
    }
    assert_eq!(effect(&stage, &earlier).await?["status"], json!("intended"));
    let arrived = effect(&stage, &newest).await?;
    assert_eq!(
        (&arrived["status"], &arrived["deliveries"]),
        (&json!("delivered"), &json!(1))
    );
    Ok(())
}

#[tokio::test]
async fn a_delivery_is_counted_again_and_never_taken_back_by_a_later_failure() -> anyhow::Result<()>
{
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    stage.answers(200, json!({ "q": yes(0.9) })).await;
    let decider = stage.decider("capture_receipt");
    let state = json!({ "task": Uuid::new_v4().to_string() });
    let asked = decider
        .ask(
            "capture_v1",
            state,
            asks(&["q"]),
            DecisionSubject::default(),
            json!({}),
        )
        .await;
    let place = format!("message:{}", Uuid::new_v4());
    let intended = ItemEffect {
        destination: Some(place.clone()),
        ..ItemEffect::new("q", "mailbox", "woken")
    };
    decider
        .mark_items(&asked, json!({}), "woken", &[intended])
        .await;
    settled(&stage.persist).await;
    let failed = Delivery::failed("mailbox", place.clone(), "the seat had ended", Utc::now());
    assert_eq!(
        confirm(&stage.persist, std::slice::from_ref(&failed)).await?,
        1
    );
    let row = effect(&stage, &asked).await?;
    assert_eq!(
        (&row["status"], &row["failure"]),
        (&json!("not_delivered"), &json!("the seat had ended"))
    );
    let arrived = Delivery::arrived("mailbox", place, "read:1", Utc::now());
    let again = Delivery {
        receipt: Some("read:2".to_owned()),
        ..arrived.clone()
    };
    confirm(&stage.persist, &[arrived.clone(), again]).await?;
    confirm(&stage.persist, &[arrived]).await?;
    confirm(&stage.persist, &[failed]).await?;
    let row = effect(&stage, &asked).await?;
    assert_eq!(
        (&row["status"], &row["deliveries"], &row["failure"]),
        (&json!("delivered"), &json!(2), &Value::Null)
    );
    Ok(())
}

#[tokio::test]
async fn a_receipt_for_a_place_leaves_an_answer_nothing_was_done_with_alone() -> anyhow::Result<()>
{
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    stage.answers(200, json!({ "q": yes(0.9) })).await;
    let decider = stage.decider("capture_receipt");
    let place = format!("note:{}", Uuid::new_v4());
    let state = json!({ "task": Uuid::new_v4().to_string() });
    let done = async |action: &'static str| {
        let subject = DecisionSubject::default();
        let asked = decider
            .ask(
                "capture_v1",
                state.clone(),
                asks(&["q"]),
                subject,
                json!({}),
            )
            .await;
        let effect = ItemEffect {
            destination: Some(place.clone()),
            ..ItemEffect::new("q", "leaf_judge", action)
        };
        decider
            .mark_items(&asked, json!({}), action, &[effect])
            .await;
        asked
    };
    let nothing = done("none").await;
    let passed = done("passed").await;
    settled(&stage.persist).await;
    let failed = Delivery::failed("leaf_judge", place.clone(), "no report", Utc::now());
    assert_eq!(confirm(&stage.persist, &[failed]).await?, 1);
    let arrived = Delivery::arrived("leaf_judge", place, "report:1", Utc::now());
    assert_eq!(confirm(&stage.persist, &[arrived]).await?, 1);
    let of_nothing = effect(&stage, &nothing).await?;
    assert_eq!(
        (&of_nothing["status"], &of_nothing["receipt"]),
        (&json!("no_action"), &Value::Null)
    );
    let of_passed = effect(&stage, &passed).await?;
    assert_eq!(of_passed["status"], json!("delivered"));
    Ok(())
}
