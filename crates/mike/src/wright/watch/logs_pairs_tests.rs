use chrono::Utc;

use super::*;
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::{trace, typed_stub};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::acquire_ephemeral_db;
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

type Decided = (String, String, String);

async fn decided(persist: &PersistHandle, key: &str) -> anyhow::Result<Vec<Decided>> {
    trace::settled(persist).await;
    Ok(sqlx::query_as(
        "SELECT method, answer, action FROM decisions.decided_items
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
async fn an_open_pair_is_noted_with_the_answer_that_keeps_it_apart() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let overlay = typed_stub::overlay(NOBODY);
    let decider = Decider::with_mode(&persist, &overlay, POINT, DecisionMode::On);
    let lines = [
        text("the leg of east is down"),
        text("the leg of west is down"),
    ];
    let found = groups(&lines);
    assert_eq!(open_pairs(&found).len(), 1);
    note_open(&decider, &found).await;
    let key = pair_key(&lines[0].target, &lines[0].message, &lines[1].message);
    let by_the_rule = ["rule", "false", "none"].map(str::to_owned).into();
    assert_eq!(decided(&persist, &key).await?, [by_the_rule]);
    persist.pool().close().await;
    db.cleanup().await
}
