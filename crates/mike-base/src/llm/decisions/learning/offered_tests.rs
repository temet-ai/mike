use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::answer::fits_the_question;
use super::case::{Evidence, cases_of};
use super::made_up_cases::ranked;
use super::model::{Kind, Model};
use super::offered::Offered;
use super::policy::Policy;
use super::reading::Reader;
use super::study::{Decision, Setting, Study, study};
use crate::llm::decisions::Question;

fn studied(rows: &[Evidence]) -> anyhow::Result<Study> {
    let policy = Policy::default();
    let setting = Setting {
        policy: &policy,
        reader: Reader::OneAnswer,
        in_force: None,
        looks: 0,
    };
    study(&cases_of(rows, &BTreeSet::new()), &setting)
        .ok_or_else(|| anyhow::anyhow!("there is nothing to study"))
}

fn as_live(question: &Question) -> Offered {
    let options = |criteria: &BTreeMap<String, String>| json!({"type": "choice", "options": criteria.keys().collect::<Vec<_>>()});
    Offered::read(Some(&match question {
        Question::Noul { .. } => json!({"type": "yes_no", "options": null}),
        Question::Choice { criteria, .. } => options(criteria),
        Question::Score { .. } => json!({"type": "score", "options": 3}),
    }))
}

fn told(answers: &[&str]) -> super::model::Told {
    super::model::Told {
        answer: answers[0].to_owned(),
        confidence: 0.9,
        chances: answers.iter().map(|one| ((*one).to_owned(), 0.1)).collect(),
    }
}

#[test]
fn offered_options_let_through_exactly_what_live_lets_through() -> anyhow::Result<()> {
    let questions: Vec<Question> = [
        json!({"type": "noul", "instructions": "", "criteria": {"true": "it is", "false": "not"}}),
        json!({"type": "choice", "instructions": "", "criteria": {"a": "one", "b": "two"}}),
        json!({"type": "choice", "instructions": "", "criteria": {"a": "one", "b": "two", "c": "three"}}),
        json!({"type": "score", "instructions": "", "criteria": ["low", "high"]}),
    ]
    .into_iter()
    .map(serde_json::from_value)
    .collect::<Result<_, _>>()?;
    let mut blank: Model = studied(&ranked(600))?
        .model
        .ok_or_else(|| anyhow::anyhow!("no model"))?;
    for question in &questions {
        for kind in [Kind::YesNo, Kind::Fixed, Kind::Ranked] {
            blank.kind = kind;
            for answers in [
                &["a", "b"][..],
                &["0", "1"],
                &["false", "true"],
                &["a", "z"],
            ] {
                let told = told(answers);
                assert_eq!(
                    as_live(question).lets_live_answer(kind, &told),
                    fits_the_question(&blank, question, &told),
                    "{question:?} {kind:?} {answers:?}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn study_choice_whose_options_nobody_kept_never_goes_in_force() -> anyhow::Result<()> {
    let with = |offered: fn(&Value) -> Option<Value>| {
        let mut rows = ranked(600);
        for row in &mut rows {
            row.offered = row.offered.as_ref().and_then(offered);
        }
        studied(&rows)
    };

    let known = with(|offered| Some(offered.clone()))?;
    assert_eq!(known.decision, Decision::Better, "{}", known.reason);
    assert_eq!(known.metrics["test_cases_whose_options_are_not_known"], 0);

    let unknown = with(|_| None)?;
    assert_eq!(unknown.decision, Decision::Kept, "{}", unknown.reason);
    assert_eq!(unknown.metrics["compared"]["wins"], 0);
    assert_ne!(unknown.metrics["test_cases_whose_options_are_not_known"], 0);

    let others = with(|_| Some(json!({"type": "choice", "options": ["m0", "another"]})))?;
    assert_eq!(others.decision, Decision::Kept, "{}", others.reason);
    assert_eq!(others.metrics["compared"]["wins"], 0);
    Ok(())
}

#[test]
fn offered_that_cannot_be_read_is_not_known() {
    for offered in [
        json!({"type": "choice", "options": null}),
        json!({"type": "choice", "options": ["a", 3]}),
        json!({"type": "essay"}),
        json!({}),
    ] {
        assert_eq!(
            Offered::read(Some(&offered)),
            Offered::NotKnown,
            "{offered}"
        );
    }
}
