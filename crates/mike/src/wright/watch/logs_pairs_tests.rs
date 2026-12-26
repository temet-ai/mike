use chrono::Utc;

use super::*;
use crate::llm::decisions::learning::cutoffs::Cutoffs;
use crate::llm::decisions::learning::model::{Input, Kind, Model};
use crate::llm::decisions::learning::run_store::Asked as AskedQuestion;
use crate::llm::decisions::learning::{put_in_force_by_hand, served};
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::{trace, typed_stub};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_fitted_model};
use crate::wright::watch::logs::LogLine;
use crate::wright::watch::logs_template::POINT;

const NOBODY: &str = "http://127.0.0.1:1";

fn text(message: &str) -> LogLine {
    LogLine {
        at: Utc::now(),
        level: "WARN".to_owned(),
        target: "proxy_forward::route".to_owned(),
        message: message.to_owned(),
        raw: message.to_owned(),
        origin: None,
    }
}

fn groups(lines: &[LogLine]) -> Groups<'_> {
    super::super::logs_identity::grouped(lines.iter())
}

fn answered(chance: f64) -> BTreeMap<String, Answer> {
    let answer = Answer::Noul {
        noul: chance,
        confidence: None,
    };
    BTreeMap::from([(SAME.to_owned(), answer)])
}

#[test]
fn pair_key_does_not_depend_on_the_order() {
    assert_eq!(pair_key("t", "a", "b"), pair_key("t", "b", "a"));
    assert_ne!(pair_key("t", "a", "b"), pair_key("u", "a", "b"));
}

#[test]
fn may_be_one_needs_like_words_and_the_same_failure() {
    let (a, b) = ("the leg of east is down", "the leg of west is down");
    assert!(may_be_one(a, b));
    assert!(!may_be_one(a, "pool timed out"));
    assert!(!may_be_one(
        "leg failed error=refused",
        "leg failed error=reset"
    ));
}

#[test]
fn numbers_say_where_two_texts_differ() {
    let found = numbers("the leg of east is down", "the leg of west is down");
    assert_eq!(found["words_in_place"], 5.0 / 6.0);
    assert_eq!(found["same_start"], 0.5);
    assert_eq!(found["same_end"], 2.0 / 6.0);
    assert_eq!(found["length_ratio"], 1.0);
}

#[test]
fn effective_joins_only_when_it_is_sure() {
    let effective = |chance| effective(&answered(chance), &Value::Null);
    assert_eq!(effective(0.81).as_deref(), Some("true"));
    assert_eq!(effective(0.79).as_deref(), Some("false"));
}

#[test]
fn join_makes_one_group_of_both() {
    let lines = [
        text("the leg of east is down"),
        text("the leg of west is down"),
    ];
    let mut found = groups(&lines);
    let pairs = open_pairs(&found);
    assert_eq!(pairs.len(), 1);
    join(&mut found, &pairs[0].0, &pairs[0].1);
    let names: Vec<(&str, usize)> = found
        .iter()
        .map(|(key, lines)| (key.1.as_str(), lines.len()))
        .collect();
    assert_eq!(names, [("the leg of … is down", 2)]);
}

fn one_event_when_most_words_stay() -> Model {
    Model {
        kind: Kind::YesNo,
        inputs: vec![Input {
            name: "words_in_place".to_owned(),
            always: true,
            low: 0.0,
            high: 1.0,
            spread: 1.0,
        }],
        answers: Vec::new(),
        weights: vec![vec![40.0]],
        base: vec![-20.0],
        temperature: 1.0,
        decides_from: 0.6,
        cutoffs: Cutoffs::of(&[("true", JOINS_FROM), ("false", 1.0 - JOINS_FROM)]),
    }
}

async fn put_in_force(persist: &PersistHandle, artifact: Option<i64>) -> anyhow::Result<()> {
    let asked = AskedQuestion {
        point: POINT.to_owned(),
        variant: TEMPLATE_VERSION.to_owned(),
        axis: SAME.to_owned(),
        newest_example: 0,
    };
    anyhow::ensure!(put_in_force_by_hand(persist, &asked, artifact, "a test").await?);
    served::reload(persist).await?;
    Ok(())
}

async fn kept(persist: &PersistHandle) -> anyhow::Result<i64> {
    let model = one_event_when_most_words_stay();
    seed_fitted_model(persist.pool(), (POINT, TEMPLATE_VERSION, SAME), &model).await
}

type Decided = (String, String, String, Option<i64>);

async fn decided(persist: &PersistHandle, key: &str) -> anyhow::Result<Vec<Decided>> {
    trace::settled(persist).await;
    Ok(sqlx::query_as(
        "SELECT method, answer, action, artifact_id FROM decisions.decided_items
          WHERE point = $1 AND item_key = $2 AND mode = 'on'
            AND eligibility = 'eligible' AND state ->> 'line_a' IS NOT NULL AND features ? $3
            AND decisions.acted_on(question, effective) = answer",
    )
    .bind(POINT)
    .bind(key)
    .bind(SAME)
    .fetch_all(persist.pool())
    .await?)
}

#[tokio::test]
async fn joined_follows_a_fitted_model_only_while_it_is_in_force_and_the_point_is_on()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let overlay = typed_stub::overlay(NOBODY);
    let with = |mode| Decider::with_mode(&persist, &overlay, POINT, mode);
    let (on, shadow) = (with(DecisionMode::On), with(DecisionMode::Shadow));
    let lines = [
        text("the leg of east is down"),
        text("the leg of west is down"),
    ];
    let groups_left =
        async |decider: &Decider| joined(decider, groups(&lines), Uuid::new_v4()).await.len();
    let key = pair_key(&lines[0].target, &lines[0].message, &lines[1].message);

    assert_eq!(groups_left(&on).await, 2, "no model, so they stay apart");
    let by_the_rule = (
        "rule".to_owned(),
        "false".to_owned(),
        "none".to_owned(),
        None,
    );
    assert_eq!(decided(&persist, &key).await?, [by_the_rule]);

    let artifact = kept(&persist).await?;
    put_in_force(&persist, Some(artifact)).await?;
    assert_eq!(groups_left(&shadow).await, 2);
    assert_eq!(groups_left(&on).await, 1);
    let by_the_fit = (
        "learned".to_owned(),
        "true".to_owned(),
        JOIN.to_owned(),
        Some(artifact),
    );
    assert_eq!(decided(&persist, &key).await?, [by_the_fit]);

    put_in_force(&persist, None).await?;
    assert_eq!(groups_left(&on).await, 2);
    persist.pool().close().await;
    db.cleanup().await
}

type Use = (String, Option<String>);

async fn uses(persist: &PersistHandle) -> anyhow::Result<Vec<Use>> {
    trace::settled(persist).await;
    Ok(sqlx::query_as(
        "SELECT status, receipt FROM decisions.effects WHERE consumer = $1 ORDER BY id",
    )
    .bind(CONSUMER)
    .fetch_all(persist.pool())
    .await?)
}

#[tokio::test]
async fn confirm_joined_names_the_run_whose_groups_were_joined_and_no_other() -> anyhow::Result<()>
{
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let overlay = typed_stub::overlay(NOBODY);
    let on = Decider::with_mode(&persist, &overlay, POINT, DecisionMode::On);
    let lines = [
        text("the leg of east is down"),
        text("the leg of west is down"),
    ];
    joined(&on, groups(&lines), Uuid::new_v4()).await;
    let artifact = kept(&persist).await?;
    put_in_force(&persist, Some(artifact)).await?;
    let (recorded, not_recorded) = (Uuid::new_v4(), Uuid::new_v4());
    joined(&on, groups(&lines), recorded).await;
    joined(&on, groups(&lines), not_recorded).await;

    assert_eq!(confirm_joined(&persist, recorded, 7).await?, 1);
    let status =
        |status: &str, receipt: Option<&str>| (status.to_owned(), receipt.map(str::to_owned));
    assert_eq!(
        uses(&persist).await?,
        [
            status("no_action", None),
            status("delivered", Some("check_run:7")),
            status("intended", None),
        ]
    );
    put_in_force(&persist, None).await?;
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn joined_says_which_pair_it_could_not_join_because_one_of_them_was_gone()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let overlay = typed_stub::overlay(NOBODY);
    let on = Decider::with_mode(&persist, &overlay, POINT, DecisionMode::On);
    let lines = ["east", "north", "west"].map(|leg| text(&format!("the leg of {leg} is down")));
    let artifact = kept(&persist).await?;
    put_in_force(&persist, Some(artifact)).await?;
    assert_eq!(joined(&on, groups(&lines), Uuid::new_v4()).await.len(), 2);
    trace::settled(&persist).await;
    let held: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT action, overridden_by FROM decisions.effects WHERE consumer = $1 ORDER BY id",
    )
    .bind(CONSUMER)
    .fetch_all(persist.pool())
    .await?;
    let gone = || {
        (
            NOTHING_DONE.to_owned(),
            Some(JOINED_WITH_ANOTHER.to_owned()),
        )
    };
    assert_eq!(held, [(JOIN.to_owned(), None), gone(), gone()]);
    put_in_force(&persist, None).await?;
    persist.pool().close().await;
    db.cleanup().await
}
