use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::{Value, json};

use super::beside::{Beside, put_in_their_calls};
use super::case::{Cases, cases_of};
use super::made_up_cases::yes_no;
use super::policy::Policy;
use super::reading::{Effective, Reader};
use super::study::{Decision, Setting, Study, study};
use crate::llm::decisions::Answer;

const AGREES: &str = "agrees";
const FINDS_FAULT: &str = "finds_fault";
const OVERRULED_FROM: f64 = 0.4;

fn fault_goes_first(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let said = |key: &str| answers.get(key).and_then(Answer::noul);
    let fault = ask["composed"]["fault_said_elsewhere"]
        .as_f64()
        .or_else(|| said(FINDS_FAULT))?;
    Some((fault < OVERRULED_FROM && said(AGREES)? >= 0.5).to_string())
}

fn noul(share: f64) -> Value {
    json!({"type": "noul", "noul": share})
}

fn call(agrees: f64, fault: f64) -> Option<Beside> {
    let question =
        json!({"type": "noul", "instructions": "?", "criteria": {"true": "", "false": ""}});
    Beside::read(
        json!({AGREES: noul(agrees), FINDS_FAULT: noul(fault)}),
        json!({
            "state": {}, "question_key": AGREES,
            "questions": {AGREES: question.clone(), FINDS_FAULT: question},
        }),
    )
}

fn cases_with(fault: f64) -> (Cases, HashMap<i64, Beside>) {
    let mut rows = yes_no(900, 0.6);
    let mut calls = HashMap::new();
    for row in &mut rows {
        let agrees = if row.incumbent.as_deref() == Some("true") {
            0.9
        } else {
            0.1
        };
        if fault >= OVERRULED_FROM {
            row.incumbent = Some("false".to_owned());
        }
        calls.extend(call(agrees, fault).map(|call| (row.id, call)));
    }
    (cases_of(&rows, &BTreeSet::new()), calls)
}

fn studied(cases: &Cases, reader: Reader) -> anyhow::Result<Study> {
    let policy = Policy::default();
    let setting = Setting {
        policy: &policy,
        reader,
        in_force: None,
        looks: 0,
    };
    study(cases, &setting).ok_or_else(|| anyhow::anyhow!("there is nothing to study"))
}

fn in_their_calls(fault: f64, effective: Effective) -> anyhow::Result<(usize, Study)> {
    let (mut cases, calls) = cases_with(fault);
    let known = put_in_their_calls(&mut cases.usable, calls, effective);
    Ok((known, studied(&cases, Reader::InItsCall(effective))?))
}

#[test]
fn a_right_answer_that_another_one_overrules_is_no_gain() -> anyhow::Result<()> {
    let (cases, _) = cases_with(0.8);
    let on_its_own = studied(&cases, Reader::OneAnswer)?;
    assert_ne!(
        on_its_own.metrics["compared"]["wins"], 0,
        "it looks like a gain"
    );

    let (known, in_its_call) = in_their_calls(0.8, fault_goes_first)?;

    assert_eq!(known, 900);
    assert_eq!(in_its_call.decision, Decision::Kept);
    let compared = &in_its_call.metrics["compared"];
    assert_eq!(
        (&compared["wins"], &compared["losses"]),
        (&json!(0), &json!(0))
    );
    assert_ne!(compared["pairs"], 0);
    Ok(())
}

#[test]
fn an_answer_that_reaches_the_caller_is_compared_as_before() -> anyhow::Result<()> {
    let (cases, _) = cases_with(0.1);
    let on_its_own = studied(&cases, Reader::OneAnswer)?;
    let (_, in_its_call) = in_their_calls(0.1, fault_goes_first)?;

    assert_eq!(
        in_its_call.decision,
        Decision::Better,
        "{}",
        in_its_call.reason
    );
    assert_eq!(
        in_its_call.metrics["compared"],
        on_its_own.metrics["compared"]
    );
    Ok(())
}

#[test]
fn a_call_that_does_not_explain_what_mike_did_counts_as_unchanged() -> anyhow::Result<()> {
    let always_yes: Effective = |_, _| Some("true".to_owned());
    let says_nothing: Effective = |_, _| None;
    let (known, study) = in_their_calls(0.8, always_yes)?;
    assert_eq!((known, &study.metrics["compared"]["wins"]), (0, &json!(0)));
    let (known, study) = in_their_calls(0.1, says_nothing)?;
    assert_eq!((known, &study.metrics["compared"]["wins"]), (0, &json!(0)));
    assert_eq!(study.decision, Decision::Kept);
    Ok(())
}

#[test]
fn what_the_caller_took_from_another_call_is_read_too() -> anyhow::Result<()> {
    let mut ask = json!({
        "state": {}, "questions": {AGREES: {
            "type": "noul", "instructions": "?", "criteria": {"true": "", "false": ""},
        }},
    });
    let answers = json!({AGREES: noul(0.9)});
    let alone =
        Beside::read(answers.clone(), ask.clone()).ok_or_else(|| anyhow::anyhow!("no call"))?;
    assert_eq!(alone.as_it_was(fault_goes_first), None);
    ask["composed"] = json!({"fault_said_elsewhere": 0.1});
    let known = Beside::read(answers, ask).ok_or_else(|| anyhow::anyhow!("no call"))?;
    assert_eq!(known.as_it_was(fault_goes_first), Some("true".to_owned()));
    Ok(())
}
