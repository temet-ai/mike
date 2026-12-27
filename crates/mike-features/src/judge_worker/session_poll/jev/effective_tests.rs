use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::compose::{compose, held_to_the_ledger};
use super::ledger::Ledger;
use super::questions::{OUTCOME, QUALITY};
use super::{effective, effects, state};
use crate::llm::decisions::Answer;
use crate::llm::decisions::point::Asked;

type Answers = BTreeMap<String, Answer>;
type Stored = (Option<String>, Option<String>);

fn picked(option: &str, chance: f64) -> Answer {
    Answer::Choice {
        choice: option.to_owned(),
        probabilities: BTreeMap::from([(option.to_owned(), chance)]),
        confidence: None,
    }
}

fn level(at: f64) -> Answer {
    Answer::Score {
        score: at,
        probabilities: BTreeMap::new(),
        confidence: None,
    }
}

fn both(outcome: Answer, quality: Answer) -> Answers {
    Answers::from([(OUTCOME.to_owned(), outcome), (QUALITY.to_owned(), quality)])
}

fn only(question: &str, answer: Answer) -> Answers {
    Answers::from([(question.to_owned(), answer)])
}

fn asked_about(ledger: Option<&Ledger>) -> Value {
    json!({ "state": state::state(&[], ledger) })
}

fn replayed(answers: &Answers, ask: &Value) -> Stored {
    (
        effective::outcome(answers, ask),
        effective::quality(answers, ask),
    )
}

fn live(answers: &Answers, ledger: Option<&Ledger>) -> Stored {
    let asked = Asked {
        expected: 2,
        ..Asked::answered(answers.clone())
    };
    let decision = compose(&asked).map(|decision| match ledger {
        Some(ledger) => held_to_the_ledger(decision, ledger),
        None => decision,
    });
    let effects = decision.map_or_else(Vec::new, |decision| effects(&decision, Some(7)));
    let of = |question: &str| {
        let effect = effects.iter().find(|one| one.question_key == question)?;
        effect.effective.as_ref().map(|stored| match stored {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        })
    };
    (of(OUTCOME), of(QUALITY))
}

fn ended_on(what: &str) -> Ledger {
    Ledger {
        ended_on: Some(what.to_owned()),
        ..Ledger::default()
    }
}

fn ledgers() -> Vec<Option<Ledger>> {
    vec![
        None,
        Some(Ledger::default()),
        Some(Ledger {
            last_checks_failed: 1,
            ..Ledger::default()
        }),
        Some(ended_on("question")),
        Some(Ledger {
            wait_backing: Some("work_item".to_owned()),
            ..ended_on("promise_or_wait")
        }),
        Some(Ledger {
            open_promises: 1,
            ..Ledger::default()
        }),
        Some(Ledger {
            stopped: true,
            ..Ledger::default()
        }),
    ]
}

#[test]
fn a_replay_reads_every_call_as_the_live_judge_stores_it() {
    let outcomes = ["success", "partial", "failure", "in_progress", "unknown"]
        .into_iter()
        .flat_map(|option| [picked(option, 0.9), picked(option, 0.49)])
        .chain([Answer::Refusal]);
    let qualities = [level(0.0), level(2.0), level(4.0), Answer::Refusal];
    for outcome in outcomes {
        for quality in &qualities {
            let answers = both(outcome.clone(), quality.clone());
            for ledger in ledgers() {
                assert_eq!(
                    replayed(&answers, &asked_about(ledger.as_ref())),
                    live(&answers, ledger.as_ref()),
                    "{answers:?} {ledger:?}"
                );
            }
        }
    }
}

#[test]
fn a_quality_is_dropped_or_capped_by_the_outcome_and_what_was_left_open() {
    let read = |option, ledger: Ledger| {
        let answers = both(picked(option, 0.9), level(4.0));
        replayed(&answers, &asked_about(Some(&ledger)))
    };
    let some = |text: &str| Some(text.to_owned());
    assert_eq!(
        read("success", Ledger::default()),
        (some("success"), some("4"))
    );
    assert_eq!(read("in_progress", Ledger::default()), (None, None));
    let failing = Ledger {
        last_checks_failed: 1,
        ..Ledger::default()
    };
    assert_eq!(read("success", failing), (some("partial"), some("3")));
    assert_eq!(
        read("success", ended_on("question")),
        (some("unknown"), None)
    );
}

#[test]
fn an_incomplete_call_gives_no_answer_to_compare() {
    let ended = asked_about(Some(&Ledger::default()));
    for answers in [
        Answers::new(),
        only(QUALITY, level(4.0)),
        only(OUTCOME, picked("success", 0.9)),
        both(picked("success", 0.9), Answer::Refusal),
        both(Answer::Refusal, level(4.0)),
    ] {
        assert_eq!(replayed(&answers, &ended), (None, None), "{answers:?}");
    }
    let whole = both(picked("success", 0.9), level(4.0));
    for ask in [
        Value::Null,
        json!({}),
        json!({ "state": { "exchanges": [] } }),
        json!({ "state": { "ledger": {} } }),
        json!({ "state": { "ledger": { "left_open": "the last checks failed" } } }),
        json!({ "state": { "ledger": { "left_open": ["a reason nobody knows"] } } }),
    ] {
        assert_eq!(replayed(&whole, &ask), (None, None), "{ask}");
    }
}
