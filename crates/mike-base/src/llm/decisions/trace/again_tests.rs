use std::collections::BTreeMap;
use std::time::Duration;

use anyhow::Context as _;
use serde_json::{Value, json};
use uuid::Uuid;

use super::fixtures::{Stage, asks, stage, yes};
use super::{ByRule, ItemEffect};
use crate::llm::decisions::Answer;
use crate::llm::decisions::point::Asked;
use crate::llm::decisions::record::DecisionSubject;

const DAY: Duration = Duration::from_secs(24 * 3600);

fn turn() -> DecisionSubject {
    DecisionSubject {
        operator_turn_id: Some(1 + i64::from(Uuid::new_v4().as_fields().0)),
        ..DecisionSubject::default()
    }
}

fn numbered(facts: &Value) -> Value {
    let mut state = facts.clone();
    state["_learning"] = json!({ "q": { "chars": 12.0 } });
    state
}

async fn decision(stage: &Stage, asked: &Asked) -> anyhow::Result<Uuid> {
    super::settled(&stage.persist).await;
    Ok(
        sqlx::query_scalar("SELECT opportunity_id FROM decisions.attempts WHERE id = $1")
            .bind(asked.attempt_id.context("an attempt")?)
            .fetch_one(stage.persist.pool())
            .await?,
    )
}

type Shown = (String, Option<String>, Option<String>, Option<String>);

async fn shown(stage: &Stage, decision: Uuid) -> anyhow::Result<Vec<Shown>> {
    super::settled(&stage.persist).await;
    Ok(sqlx::query_as(
        "SELECT question_key, answer, method, action FROM decisions.decided_items
          WHERE opportunity_id = $1 ORDER BY question_key",
    )
    .bind(decision)
    .fetch_all(stage.persist.pool())
    .await?)
}

fn row(key: &str, answer: &str, method: &str, action: &str) -> Shown {
    let some = |text: &str| Some(text.to_owned());
    (key.to_owned(), some(answer), some(method), some(action))
}

#[tokio::test]
async fn an_answer_read_again_without_its_numbers_belongs_to_the_decision_it_came_from()
-> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    let decider = stage.decider("again_same");
    let (facts, about) = (json!({ "task": Uuid::new_v4().to_string() }), turn());
    stage.answers(200, json!({ "q": yes(0.8) })).await;
    let first = decider
        .ask(
            "again_v1",
            numbered(&facts),
            asks(&["q"]),
            about.clone(),
            json!({}),
        )
        .await;
    decider.mark(&first, json!({}), "labelled").await;
    let asked_about = decision(&stage, &first).await?;

    let again = decider
        .reuse("again_v1", &facts, &asks(&["q"]), &about, DAY)
        .await
        .context("the answer is used again")?;
    assert_eq!(decision(&stage, &again).await?, asked_about);
    let own = [row("q", "true", "local_model", "labelled")];
    assert_eq!(shown(&stage, asked_about).await?, own);
    let read = ItemEffect::new("q", "another_point", "read");
    decider.mark_items(&again, json!({}), "sent", &[read]).await;
    assert_eq!(shown(&stage, asked_about).await?, own);

    let elsewhere = decider
        .reuse("again_v1", &facts, &asks(&["q"]), &turn(), DAY)
        .await
        .context("another turn with the same facts")?;
    let other = decision(&stage, &elsewhere).await?;
    assert_ne!(other, asked_about);
    let answers: Vec<_> = shown(&stage, other).await?;
    assert_eq!(answers[0].1.as_deref(), Some("true"));
    Ok(())
}

#[tokio::test]
async fn each_item_shows_the_answer_of_the_attempt_that_gave_it_one() -> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    let decider = stage.decider("again_parts");
    let (facts, about) = (json!({ "task": Uuid::new_v4().to_string() }), turn());
    let checked = Answer::Noul {
        noul: 1.0,
        confidence: None,
    };
    let by_rule = decider.settled_by_rule(
        "again_v1",
        &facts,
        &asks(&["checked"]),
        &about,
        ByRule {
            rule: "receipt",
            answers: BTreeMap::from([("checked".to_owned(), checked)]),
        },
    );
    decider.mark(&by_rule, json!({}), "sent").await;
    stage.answers(200, json!({ "delivery": yes(0.3) })).await;
    let by_model = decider
        .ask("again_v1", facts, asks(&["delivery"]), about, json!({}))
        .await;
    decider.mark(&by_model, json!({}), "labelled").await;
    let one = decision(&stage, &by_rule).await?;
    assert_eq!(decision(&stage, &by_model).await?, one);
    assert_eq!(
        shown(&stage, one).await?,
        [
            row("checked", "true", "rule", "sent"),
            row("delivery", "false", "local_model", "labelled"),
        ]
    );
    Ok(())
}

#[tokio::test]
async fn an_answer_a_fitted_model_saw_other_numbers_for_is_asked_again() -> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    let decider = stage.decider("again_numbers");
    let (facts, about) = (json!({ "task": Uuid::new_v4().to_string() }), turn());
    let mut newer = numbered(&facts);
    newer["_learning"]["q"]["chars"] = json!(13.0);
    stage.answers(200, json!({ "q": yes(0.8) })).await;
    let first = decider
        .ask(
            "again_v1",
            numbered(&facts),
            asks(&["q"]),
            about.clone(),
            json!({}),
        )
        .await;
    super::settled(&stage.persist).await;
    let questions = asks(&["q"]);
    let again = |state: Value| {
        let (decider, questions, about) = (&decider, &questions, &about);
        async move {
            decider
                .reuse("again_v1", &state, questions, about, DAY)
                .await
                .is_some()
        }
    };
    assert!(again(newer.clone()).await, "no fitted model read them");

    sqlx::query(
        "INSERT INTO decisions.attempt_answers
                (attempt_id, item_id, opportunity_id, method, decides, artifact_id, answer,
                 probability, set_aside_by)
         SELECT t.id, i.id, i.opportunity_id, 'learned', false, 7, 'false', 0.6, 'not_sure_enough'
           FROM decisions.attempts t
           JOIN decisions.items i ON i.opportunity_id = t.opportunity_id
          WHERE t.id = $1",
    )
    .bind(first.attempt_id)
    .execute(stage.persist.pool())
    .await?;
    assert!(!again(newer).await, "it was unsure about other numbers");
    assert!(again(numbered(&facts)).await);
    assert!(again(facts).await);
    Ok(())
}
