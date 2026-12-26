use std::collections::BTreeMap;
use std::time::Duration;

use anyhow::Context as _;
use serde_json::{Value, json};
use uuid::Uuid;

use super::fixtures::{ATTEMPT, Stage, asks, stage, yes};
use super::{ByFit, ByRule, ItemEffect, ItemTrace, LeftOut, NotAsked, Trace};
use crate::llm::decisions::Answer;
use crate::llm::decisions::learning::features::features_of;
use crate::llm::decisions::point::Asked;
use crate::llm::decisions::record::{DecisionMode, DecisionSubject};

const DAY: Duration = Duration::from_secs(24 * 3600);

fn in_session(session_id: i64) -> DecisionSubject {
    DecisionSubject {
        session_id: Some(session_id),
        ..DecisionSubject::default()
    }
}

fn facts() -> Value {
    json!({ "task": format!("task {}", Uuid::new_v4()) })
}

async fn attempt(stage: &Stage, asked: &Asked) -> anyhow::Result<Value> {
    let id = asked.attempt_id.context("every answer has an attempt")?;
    stage.row(ATTEMPT, id).await
}

#[tokio::test]
async fn ask_about_two_things_keeps_an_answer_and_an_effect_for_each() -> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    let session = stage.session().await?;
    let decider = stage.decider("lesson_supply");
    stage
        .answers(200, json!({ "lesson_11": yes(0.9), "lesson_12": yes(0.2) }))
        .await;
    let mut state = facts();
    state["_learning"] = json!({ "lesson_11": { "match": 0.4 } });
    let mut subject = in_session(session);
    subject.trace.left_out = vec![LeftOut {
        question_key: "lesson_13".to_owned(),
        item: ItemTrace::of("supplied/lesson:13"),
        by: "match_floor",
        score: Some(0.1),
    }];
    let asked = decider
        .ask(
            "capture_v1",
            state,
            asks(&["lesson_11", "lesson_12"]),
            subject,
            json!({"floor": 0.5}),
        )
        .await;
    let record_id = asked.record_id.context("the call is recorded")?;
    decider
        .mark(
            &asked,
            asked.composed(json!({ "keep": [11], "hold": [12] })),
            "held",
        )
        .await;

    let row = attempt(&stage, &asked).await?;
    assert_eq!(row["record_id"], json!(record_id));
    assert_eq!(row["outcome"], json!("answered"));
    assert_eq!(row["session_kind"], json!("interactive"));
    assert_eq!(row["group_key"], json!(format!("session:{session}")));
    assert_eq!(
        row["state"],
        Value::Null,
        "decisions.records holds the facts"
    );
    assert_eq!(row["features"], json!({ "lesson_11": { "match": 0.4 } }));
    assert_eq!(row["answers"]["lesson_11"]["answer"], json!("true"));
    assert_eq!(row["answers"]["lesson_12"]["answer"], json!("false"));
    assert_eq!(row["effects"]["lesson_11"]["action"], json!("sent"));
    assert_eq!(row["effects"]["lesson_12"]["action"], json!("held"));
    assert_eq!(row["effects"]["lesson_12"]["status"], json!("intended"));
    assert_eq!(
        row["items"]["lesson_13"]["left_out_by"],
        json!("match_floor")
    );
    assert_ne!(
        row["items"]["lesson_11"]["item_key"],
        row["items"]["lesson_12"]["item_key"]
    );
    let sent: Value =
        sqlx::query_scalar("SELECT state || request_body FROM decisions.records WHERE id = $1")
            .bind(record_id)
            .fetch_one(stage.persist.pool())
            .await?;
    assert!(!sent.to_string().contains("_learning"), "{sent}");
    Ok(())
}

#[tokio::test]
async fn asking_again_about_the_same_facts_is_a_second_attempt_and_not_a_second_decision()
-> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    let decider = stage.decider("capture_retry");
    let (state, turn) = (facts(), 1 + i64::from(Uuid::new_v4().as_fields().0));
    let subject = DecisionSubject {
        operator_turn_id: Some(turn),
        ..DecisionSubject::default()
    };
    let ask = || {
        decider.ask(
            "capture_v1",
            state.clone(),
            asks(&["fault"]),
            subject.clone(),
            json!({}),
        )
    };
    stage.answers(500, json!({})).await;
    let failed = ask().await;
    stage.answers(200, json!({ "fault": yes(0.8) })).await;
    let answered = ask().await;
    decider.mark(&failed, json!({}), "none").await;
    decider
        .mark(&answered, json!({ "verdict": "fault" }), "labelled")
        .await;

    let (first, second) = (
        attempt(&stage, &failed).await?,
        attempt(&stage, &answered).await?,
    );
    assert_eq!(first["opportunity_id"], second["opportunity_id"]);
    assert_eq!(first["outcome"], json!("http_error"));
    assert_eq!(first["effects"]["fault"]["status"], json!("no_action"));
    assert_eq!(second["effects"]["fault"]["effective"], json!("fault"));
    let shown: Vec<(String, Option<Uuid>, Option<String>)> = sqlx::query_as(
        "SELECT answer, attempt_id, action FROM decisions.decided_items WHERE item_key = $1",
    )
    .bind(format!("turn:{turn}"))
    .fetch_all(stage.persist.pool())
    .await?;
    assert_eq!(
        shown,
        [(
            "true".to_owned(),
            answered.attempt_id,
            Some("labelled".to_owned())
        )]
    );
    Ok(())
}

#[tokio::test]
async fn an_answer_nobody_waits_for_any_more_is_kept_as_cancelled() -> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    let decider = stage.decider("capture_cancelled");
    let state = facts();
    let subject = DecisionSubject {
        trace: Trace {
            subject_key: Some(format!("test:{}", Uuid::new_v4())),
            ..Trace::default()
        },
        ..DecisionSubject::default()
    };
    let key = subject.trace.subject_key.clone();
    stage.never_answers().await;
    let never = tokio::time::timeout(
        Duration::ZERO,
        decider.ask(
            "capture_v1",
            state.clone(),
            asks(&["q"]),
            subject.clone(),
            json!({}),
        ),
    )
    .await;
    assert!(never.is_err());
    stage.answers(200, json!({ "q": yes(0.7) })).await;
    let (_, unrecorded) = decider
        .ask_unrecorded(
            "capture_v1",
            state.clone(),
            asks(&["q"]),
            subject,
            json!({}),
        )
        .await;
    drop(unrecorded);
    super::settled(&stage.persist).await;
    let kept: Vec<(String, Option<i64>, bool)> = sqlx::query_as(
        "SELECT t.outcome, t.record_id, s.state = $2
           FROM decisions.attempts t
           JOIN decisions.opportunities o ON o.id = t.opportunity_id
           JOIN decisions.snapshots s ON s.opportunity_id = o.id
          WHERE o.subject_key = $1 ORDER BY t.asked_at",
    )
    .bind(key)
    .bind(state)
    .fetch_all(stage.persist.pool())
    .await?;
    assert_eq!(
        kept,
        [
            ("cancelled".to_owned(), None, true),
            ("answered".to_owned(), None, true)
        ]
    );
    Ok(())
}

#[tokio::test]
async fn an_answer_in_shadow_or_from_another_model_is_never_used_again_as_the_one_in_force()
-> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    let (on, shadow) = (
        stage.decider("capture_reuse"),
        stage.decider_in("capture_reuse", DecisionMode::Shadow),
    );
    let (state, questions, subject) = (facts(), asks(&["q"]), DecisionSubject::default());
    let again = |decider| {
        let (state, questions, subject) = (state.clone(), questions.clone(), subject.clone());
        async move {
            let decider: crate::llm::decisions::point::Decider = decider;
            decider
                .reuse("capture_v1", &state, &questions, &subject, DAY)
                .await
        }
    };
    stage.answers(200, json!({ "q": yes(0.7) })).await;
    shadow
        .ask(
            "capture_v1",
            state.clone(),
            questions.clone(),
            subject.clone(),
            json!({}),
        )
        .await;
    super::settled(&stage.persist).await;
    assert!(again(on.clone()).await.is_none());
    assert!(again(shadow.clone()).await.is_some());

    let first = on
        .ask(
            "capture_v1",
            state.clone(),
            questions.clone(),
            subject.clone(),
            json!({}),
        )
        .await;
    super::settled(&stage.persist).await;
    let used = again(on.clone())
        .await
        .context("the answer in force is used again")?;
    assert_eq!(used.reused_record_id, first.record_id);
    assert_eq!(used.answers, first.answers);
    on.mark(&used, json!({ "verdict": 1 }), "chosen").await;
    let row = attempt(&stage, &used).await?;
    assert_eq!(row["origin"], json!("reused"));
    assert_eq!(row["reused_record_id"], json!(first.record_id));
    assert_eq!(row["effects"]["q"]["action"], json!("chosen"));

    let mut overlay = crate::llm::decisions::typed_stub::overlay(&stage.server.uri());
    overlay.decisions_local_model = "another-model".to_owned();
    let other = crate::llm::decisions::point::Decider::with_mode(
        &stage.persist,
        &overlay,
        "capture_reuse",
        DecisionMode::On,
    );
    assert!(again(other).await.is_none());
    Ok(())
}

#[tokio::test]
async fn decisions_without_a_model_say_what_settled_them() -> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    let decider = stage.decider("capture_without");
    let answers = BTreeMap::from([(
        "q".to_owned(),
        Answer::Noul {
            noul: 1.0,
            confidence: None,
        },
    )]);
    let (questions, subject) = (asks(&["q"]), DecisionSubject::default());
    let by_rule = decider.settled_by_rule(
        "capture_v1",
        &facts(),
        &questions,
        &subject,
        ByRule {
            rule: "named_parent",
            answers: answers.clone(),
        },
    );
    let row = attempt(&stage, &by_rule).await?;
    assert_eq!(row["eligibility"], json!("settled_by_rule"));
    assert_eq!(row["answers"]["q"]["method"], json!("rule"));

    let by_fit = decider.settled_by_fit(
        "capture_v1",
        &facts(),
        &questions,
        &subject,
        ByFit {
            artifact_id: Some(7),
            digest: "d1".to_owned(),
            answers,
        },
    );
    let effect = ItemEffect {
        chance: Some(0.05),
        overridden_by: Some("let_through".to_owned()),
        ..ItemEffect::new("q", "lesson_supply", "sent")
    };
    decider
        .mark_items(&by_fit, json!({}), "sent", &[effect])
        .await;
    let row = attempt(&stage, &by_fit).await?;
    assert_eq!(row["eligibility"], json!("eligible"));
    assert_eq!(row["answers"]["q"]["digest"], json!("d1"));
    assert_eq!(row["effects"]["q"]["chance"], json!(0.05));

    let nothing = facts();
    decider.not_asked(
        "capture_v1",
        &nothing,
        &subject,
        NotAsked::NoCandidates("no thread is open"),
    );
    super::passed_over(&stage.persist, "capture_without", "one_owner", 3);
    super::passed_over(&stage.persist, "capture_without", "one_owner", 4);
    super::settled(&stage.persist).await;
    let (reason, times): (String, i64) = sqlx::query_as(
        "SELECT o.reason, (SELECT sum(p.times)::bigint FROM decisions.passed_over p
                            WHERE p.point = o.point AND p.reason = 'one_owner')
           FROM decisions.opportunities o
           JOIN decisions.snapshots s ON s.opportunity_id = o.id
          WHERE o.point = 'capture_without' AND s.state = $1 AND o.eligibility = 'no_candidates'",
    )
    .bind(nothing)
    .fetch_one(stage.persist.pool())
    .await?;
    assert_eq!((reason.as_str(), times), ("no thread is open", 7));
    Ok(())
}

#[tokio::test]
async fn a_default_answer_leaves_the_decision_open_to_a_fitted_model() -> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    let state = facts();
    let subject = DecisionSubject::default();
    let by_default = |mode: DecisionMode, key: &str| {
        let answer = Answer::Noul {
            noul: 0.0,
            confidence: None,
        };
        let by = ByRule {
            rule: "kept_apart",
            answers: [(key.to_owned(), answer)].into(),
        };
        let decider = stage.decider_in("log_group", mode);
        let questions = asks(&[key]);
        let here = decider.answer_here("capture_v1", (&state, &questions), || by);
        decider.record_here("capture_v1", (&state, &questions), &subject, &here)
    };
    by_default(DecisionMode::Shadow, "same");
    let asked = by_default(DecisionMode::On, "other");
    super::settled(&stage.persist).await;

    let kept: Vec<(String, Option<Value>, Value, String, String)> = sqlx::query_as(
        "SELECT d.question_key, d.question, d.state, d.eligibility, o.mode
           FROM decisions.decided_items d
           JOIN decisions.opportunities o ON o.id = d.opportunity_id
           JOIN decisions.attempts t ON t.opportunity_id = o.id
          WHERE t.id = $1
          ORDER BY d.question_key",
    )
    .bind(asked.attempt_id)
    .fetch_all(stage.persist.pool())
    .await?;
    assert_eq!(kept.len(), 2);
    for ((key, question, seen, eligibility, mode), expected) in kept.iter().zip(["other", "same"]) {
        assert_eq!(key, expected);
        assert!(
            question.is_some(),
            "{key} has its question without a record"
        );
        assert_eq!(seen, &state);
        assert_eq!((eligibility.as_str(), mode.as_str()), ("eligible", "on"));
    }
    Ok(())
}

#[tokio::test]
async fn numbers_nobody_gave_are_the_ones_a_fit_reads_and_given_ones_stay() -> anyhow::Result<()> {
    let Some(stage) = stage().await? else {
        return Ok(());
    };
    stage
        .answers(200, json!({ "q": yes(0.8), "r": yes(0.8) }))
        .await;
    let decider = stage.decider("numbers");
    let (plain, questions) = (facts(), asks(&["q", "r"]));
    let subject = DecisionSubject::default();
    let by = ByRule {
        rule: "seen_before",
        answers: BTreeMap::new(),
    };
    decider.settled_by_rule("capture_v1", &plain, &questions, &subject, by);
    let ask = |state: Value| {
        decider.ask(
            "capture_v1",
            state,
            questions.clone(),
            subject.clone(),
            json!({}),
        )
    };
    let row = attempt(&stage, &ask(plain.clone()).await).await?;
    for key in ["q", "r"] {
        let read = features_of(key, &plain).to_string();
        let read: Value = serde_json::from_str(&read)?;
        assert_eq!(row["features"][key], read, "{key}");
    }

    let given = json!({ "q": { "chars": 12.0 } });
    let mut numbered = plain;
    numbered["_learning"] = given.clone();
    let row = attempt(&stage, &ask(numbered).await).await?;
    assert_eq!(
        row["features"], given,
        "a fit reads no numbers for `r` here"
    );
    Ok(())
}
