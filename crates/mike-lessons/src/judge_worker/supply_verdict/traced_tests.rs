use std::collections::BTreeMap;

use super::super::jev::{ACTED, Answers, CORRECTS, SITUATION, verdict_of};
use super::{answers_shown_by, effective, rule_named, said};
use crate::llm::decisions::Answer;

#[test]
fn answers_shown_by_a_receipt_compose_to_its_own_verdict() {
    for verdict in ["used", "ignored", "not_applicable"] {
        let shown = answers_shown_by(verdict);
        let of = |question: &str| shown.get(question).and_then(|answer| answer.noul());
        let answers = Answers {
            acted: of(ACTED).unwrap_or(0.5),
            situation: of(SITUATION).unwrap_or(0.5),
            corrects: None,
        };
        assert_eq!(verdict_of(answers).map(|(name, _)| name), Some(verdict));
    }
    assert!(answers_shown_by("came_back").is_empty());
}

#[test]
fn rule_named_knows_only_what_code_decided() {
    assert_eq!(rule_named("lesson_receipt"), Some("lesson_receipt"));
    assert_eq!(rule_named("claude/sonnet"), None);
}

fn answers(situation: f64, acted: f64) -> BTreeMap<String, Answer> {
    [(SITUATION, situation), (ACTED, acted)]
        .into_iter()
        .map(|(question, noul)| {
            let answer = Answer::Noul {
                noul,
                confidence: None,
            };
            (question.to_owned(), answer)
        })
        .collect()
}

#[test]
fn effective_answers_are_the_ones_the_verdict_acts_on() {
    for (situation, acted) in [(0.49, 0.9), (0.5, 0.7), (0.5, 0.3), (0.9, 0.5)] {
        let given = answers(situation, acted);
        let verdict = verdict_of(Answers {
            acted,
            situation,
            corrects: None,
        })
        .map(|(name, _)| name);
        let met = effective(SITUATION, &given);
        assert_eq!(met, Some(verdict != Some("not_applicable")));
        let expected = match verdict {
            Some("used") => Some(true),
            Some("ignored") => Some(false),
            _ => None,
        };
        assert_eq!(effective(ACTED, &given), expected, "{situation} {acted}");
    }
    assert_eq!(effective(CORRECTS, &answers(0.9, 0.9)), None);
    assert_eq!(effective(SITUATION, &BTreeMap::new()), None);
}

#[test]
fn effects_say_what_was_acted_on_in_the_words_of_each_question() {
    let mut given = answers(0.9, 0.1);
    given.insert(
        CORRECTS.to_owned(),
        Answer::Noul {
            noul: 0.8,
            confidence: None,
        },
    );
    let says = |verdict: Option<&str>, question: &str| {
        said(verdict, question, &given).and_then(|answer| answer.as_bool())
    };
    assert_eq!(says(Some("corrected_anyway"), SITUATION), Some(true));
    assert_eq!(says(Some("corrected_anyway"), ACTED), Some(false));
    assert_eq!(says(Some("corrected_anyway"), CORRECTS), Some(true));
    assert_eq!(says(None, SITUATION), None, "no verdict was acted on");
}

#[test]
fn a_correction_is_acted_on_from_the_chance_its_cut_off_names() {
    let read = |corrects: f64| {
        let mut given = answers(0.9, 0.9);
        let noul = Answer::Noul {
            noul: corrects,
            confidence: None,
        };
        given.insert(CORRECTS.to_owned(), noul);
        let verdict = verdict_of(Answers {
            acted: 0.9,
            situation: 0.9,
            corrects: Some(corrects),
        });
        (effective(CORRECTS, &given), verdict.map(|(name, _)| name))
    };
    assert_eq!(read(0.71), (Some(true), Some("came_back")));
    assert_eq!(read(0.69), (None, None));
    assert_eq!(read(0.31), (None, None));
    assert_eq!(read(0.29), (Some(false), Some("used")));
}
