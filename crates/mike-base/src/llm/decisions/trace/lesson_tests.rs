use anyhow::Context as _;
use serde_json::json;
use uuid::Uuid;

use super::fixtures::{Stage, asks, stage, yes};
use super::receipts_tests::{Lesson, lesson, supply};
use super::{ItemEffect, observe_lessons, settled};
use crate::llm::decisions::record::DecisionSubject;

async fn sent(stage: &Stage, one: &Lesson) -> anyhow::Result<Uuid> {
    let keys = ["lesson", "situation"].map(|kind| format!("{kind}_{}", one.id));
    let answers = json!({ keys[0].clone(): yes(0.9), keys[1].clone(): yes(0.8) });
    stage.answers(200, answers).await;
    let decider = stage.decider("lesson_supply");
    let subject = DecisionSubject {
        session_id: Some(one.session),
        ..DecisionSubject::default()
    };
    let state = json!({ "task": Uuid::new_v4().to_string() });
    let asked = decider
        .ask(
            "capture_v1",
            state,
            asks(&[&keys[0], &keys[1]]),
            subject,
            json!({}),
        )
        .await;
    let effect = ItemEffect::new(keys[0].clone(), "lesson_supply", "sent");
    decider
        .mark_items(&asked, json!({}), "sent", &[effect])
        .await;
    settled(&stage.persist).await;
    asked.attempt_id.context("an attempt")
}

struct Read {
    applicable: Option<bool>,
    followed: Option<bool>,
    both_ways: bool,
    revision: i32,
}

async fn receipt(stage: &Stage, item: i64, read: Read) -> anyhow::Result<()> {
    let settled = read.applicable.is_some();
    sqlx::query(
        "INSERT INTO decisions.lesson_receipts
                (supplied_item_id, revision, verdict, unsettled, available_at, writer, source,
                 source_key, exposed_at, applicable, followed, both_ways)
         VALUES ($1, $2, CASE WHEN $6 THEN 'used' END, CASE WHEN NOT $6 THEN 'conflict' END,
                 now(), 'session', 'lesson_action_v1', 'tool:1', now(), $3, $4, $5)
         ON CONFLICT (supplied_item_id) DO UPDATE
            SET revision = excluded.revision, verdict = excluded.verdict,
                unsettled = excluded.unsettled, available_at = excluded.available_at,
                applicable = excluded.applicable, followed = excluded.followed,
                both_ways = excluded.both_ways",
    )
    .bind(item)
    .bind(read.revision)
    .bind(read.applicable)
    .bind(read.followed)
    .bind(read.both_ways)
    .bind(settled)
    .execute(stage.persist.pool())
    .await?;
    Ok(())
}

type Seen = (String, String, Option<String>, bool, i32);

async fn seen(stage: &Stage, attempt: Uuid) -> anyhow::Result<Vec<Seen>> {
    observe_lessons(&stage.persist).await?;
    Ok(sqlx::query_as(
        "SELECT DISTINCT ON (e.axis) e.axis, e.state, e.value, e.partial, e.observation
           FROM decisions.evidence e
           JOIN decisions.items i ON i.id = e.item_id AND i.axis = 'lesson_*'
           JOIN decisions.attempts t ON t.opportunity_id = i.opportunity_id
          WHERE t.id = $1 AND NOT e.withdrawn
          ORDER BY e.axis, e.observation DESC",
    )
    .bind(attempt)
    .fetch_all(stage.persist.pool())
    .await?)
}

fn row(axis: &str, value: Option<&str>, partial: bool, observation: i32) -> Seen {
    let state = if value.is_some() {
        "settled"
    } else {
        "unknown"
    };
    (
        axis.to_owned(),
        state.to_owned(),
        value.map(str::to_owned),
        partial,
        observation,
    )
}

#[tokio::test]
async fn a_lessons_receipt_reaches_its_own_decision_and_keeps_its_questions_apart()
-> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    let one = lesson(&stage).await?;
    let (earlier, attempt) = (sent(&stage, &one).await?, sent(&stage, &one).await?);
    let unknown = supply(&stage, &one, None, 1.0).await?;
    let item = supply(&stage, &one, Some(attempt), 1.0).await?;
    for item in [unknown, item] {
        let read = Read {
            applicable: Some(true),
            followed: Some(true),
            both_ways: false,
            revision: 1,
        };
        receipt(&stage, item, read).await?;
    }
    assert!(seen(&stage, earlier).await?.is_empty(), "not its supply");
    let first = [
        row("applicable", Some("true"), true, 1),
        row("followed", Some("true"), true, 1),
    ];
    assert_eq!(seen(&stage, attempt).await?, first);
    assert_eq!(seen(&stage, attempt).await?, first, "a sweep adds nothing");

    let read = Read {
        applicable: None,
        followed: None,
        both_ways: true,
        revision: 2,
    };
    receipt(&stage, item, read).await?;
    let taken_back = seen(&stage, attempt).await?;
    assert_eq!(taken_back[0], row("applicable", None, false, 2));
    assert_eq!(taken_back[1], row("followed", None, false, 2));

    sqlx::query("DELETE FROM memory.supplied_items WHERE id = $1")
        .bind(item)
        .execute(stage.persist.pool())
        .await?;
    observe_lessons(&stage.persist).await?;
    let still_counts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM (
            SELECT DISTINCT ON (axis) withdrawn FROM decisions.evidence
             WHERE source = 'lesson_receipt' AND detail ->> 'attempt' = $1::text
             ORDER BY axis, observation DESC) e
          WHERE NOT withdrawn",
    )
    .bind(attempt)
    .fetch_one(stage.persist.pool())
    .await?;
    assert_eq!(still_counts, 0);
    Ok(())
}
