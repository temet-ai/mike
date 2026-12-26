use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::{POINT, composers};
use crate::analysis::judge::evidence::NOT_READ;
use crate::analysis::judge::jev::questions::{
    CHECK_HAPPENED, CHECKED, DELIVERY, FINDS_FAULT, REACTION, SHIPMENT_HAPPENED, SHIPPED, Shape,
};
use crate::analysis::judge::jev::{Seen, compose, effects};
use crate::llm::decisions::Answer;
use crate::llm::decisions::learning::replay::Composer;
use crate::llm::decisions::point::Asked;
use crate::steerer::correction_classifier::link::{ANSWERS_TURN, SURE_AT};
use crate::steerer::correction_classifier::questions::{CORRECTS, KIND};
use crate::steerer::correction_classifier::{self, Reading};

type Answers = BTreeMap<String, Answer>;

const A_HAIR: f64 = 0.01;

fn noul(share: f64) -> Answer {
    Answer::Noul {
        noul: share,
        confidence: None,
    }
}

fn choice(options: &[(&str, f64)]) -> Answer {
    let (chosen, _) = options
        .iter()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .copied()
        .unwrap_or_default();
    Answer::Choice {
        choice: chosen.to_owned(),
        probabilities: options
            .iter()
            .map(|(option, share)| ((*option).to_owned(), *share))
            .collect(),
        confidence: None,
    }
}

fn with(mut answers: Answers, key: &str, answer: Answer) -> Answers {
    answers.insert(key.to_owned(), answer);
    answers
}

fn read(point: &str, axis: &str, answers: &Answers) -> Option<String> {
    let composer = composers()
        .into_iter()
        .find(|composer| composer.point == point && composer.axis == axis)?;
    (composer.effective)(answers, &Value::Null)
}

fn a_judged_turn() -> Answers {
    [
        (REACTION, choice(&[("accepted", 0.9), ("corrected", 0.05)])),
        (DELIVERY, choice(&[("delivered", 0.9)])),
        (FINDS_FAULT, noul(0.05)),
        (SHIPPED, noul(0.95)),
        (CHECKED, noul(0.95)),
        (SHIPMENT_HAPPENED, noul(0.95)),
        (CHECK_HAPPENED, noul(0.95)),
    ]
    .into_iter()
    .map(|(key, answer)| (key.to_owned(), answer))
    .collect()
}

fn recorded(answers: &Answers) -> BTreeMap<String, Option<String>> {
    let asked = Asked::answered(answers.clone());
    let seen = Seen {
        receipts: &NOT_READ.receipts,
        is_answered: true,
    };
    compose(&asked, Shape::TwoAxis { has_next: true }, &seen)
        .map(|composed| effects::of(&composed, &asked, 5))
        .unwrap_or_default()
        .into_iter()
        .map(|effect| {
            let said = effect.effective.map(|said| match said {
                Value::String(text) => text,
                other => other.to_string(),
            });
            (effect.question_key, said)
        })
        .collect()
}

#[test]
fn every_answer_is_read_as_the_live_judge_records_that_it_acted_on_it() {
    let mut turns = vec![a_judged_turn()];
    for key in [
        FINDS_FAULT,
        SHIPPED,
        CHECKED,
        SHIPMENT_HAPPENED,
        CHECK_HAPPENED,
    ] {
        turns.extend(
            [0.1, 0.39, 0.45, 0.55, 0.65, 0.75].map(|p| with(a_judged_turn(), key, noul(p))),
        );
    }
    for delivery in ["partial", "question", "none"] {
        turns.push(with(a_judged_turn(), DELIVERY, choice(&[(delivery, 0.4)])));
    }
    for corrected in [0.39, 0.45, 0.8] {
        let shares = [("redirected", 1.0 - corrected), ("corrected", corrected)];
        turns.push(with(a_judged_turn(), REACTION, choice(&shares)));
    }
    for turn in &turns {
        let recorded = recorded(turn);
        assert_eq!(recorded.len(), turn.len());
        for (axis, said) in recorded {
            assert_eq!(read(POINT, &axis, turn), said, "{axis} of {turn:?}");
        }
    }
}

#[test]
fn a_yes_and_a_no_count_from_the_cut_off_that_is_written_down() {
    let judged = |axis: &'static str, yes: f64, no: f64| (POINT, axis, yes, no);
    let classified = (correction_classifier::POINT, CORRECTS, 0.5, 0.8);
    for (point, axis, yes_from, no_from) in [
        judged(FINDS_FAULT, 0.4, 0.6),
        judged(SHIPPED, 0.5, 0.5),
        judged(CHECKED, 0.6, 0.4),
        judged(SHIPMENT_HAPPENED, 0.7, 0.3),
        judged(CHECK_HAPPENED, 0.7, 0.3),
        classified,
    ] {
        let says = |yes: f64| read(point, axis, &with(a_judged_turn(), axis, noul(yes)));
        let (yes, no) = (Some("true".to_owned()), Some("false".to_owned()));
        assert_eq!(says(yes_from + A_HAIR), yes, "{axis}");
        assert_ne!(says(yes_from - A_HAIR), yes, "{axis}");
        assert_eq!(says(1.0 - no_from - A_HAIR), no, "{axis}");
        assert_ne!(says(1.0 - no_from + A_HAIR), no, "{axis}");
    }
}

#[test]
fn a_correction_counts_from_its_share_even_when_another_reaction_is_likelier() {
    let says = |shares: &[(&str, f64)]| {
        read(
            POINT,
            REACTION,
            &with(a_judged_turn(), REACTION, choice(shares)),
        )
    };
    let split = |accepted: f64| says(&[("corrected", 1.0 - accepted), ("accepted", accepted)]);
    assert_eq!(split(0.6 - A_HAIR).as_deref(), Some("corrected"));
    assert_eq!(split(0.6 + A_HAIR).as_deref(), Some("accepted"));
    let torn = [("accepted", 0.3), ("redirected", 0.35), ("corrected", 0.05)];
    assert_eq!(says(&torn).as_deref(), Some("redirected"));
}

#[test]
fn a_stage_correction_counts_from_the_share_that_makes_a_lesson_of_it() {
    let says = |kind: &str, share: f64| {
        let answers = with(Answers::new(), KIND, choice(&[(kind, share)]));
        read(correction_classifier::POINT, KIND, &answers)
    };
    assert_eq!(
        says("stage_correction", 0.61).as_deref(),
        Some("stage_correction")
    );
    assert_eq!(says("stage_correction", 0.59), None);
    assert_eq!(says("progress", 0.35).as_deref(), Some("progress"));
}

#[test]
fn the_classifier_records_for_each_question_what_it_acted_on() {
    let answers = with(
        with(Answers::new(), CORRECTS, noul(0.35)),
        KIND,
        choice(&[("frustration", 0.5)]),
    );
    let asked = Asked::answered(answers.clone());
    let effects = Reading::of(&asked).effects(&asked, 12);
    let destinations: BTreeSet<_> = effects.iter().map(|e| e.destination.as_deref()).collect();
    assert_eq!(destinations, BTreeSet::from([Some("request:12")]));
    let keys: BTreeSet<&str> = effects.iter().map(|e| e.question_key.as_str()).collect();
    assert_eq!(keys, BTreeSet::from([CORRECTS, KIND]));
    for effect in &effects {
        let said = effect.effective.as_ref().and_then(Value::as_str);
        let point = correction_classifier::POINT;
        assert_eq!(said, read(point, &effect.question_key, &answers).as_deref());
    }
    assert!(
        effects
            .iter()
            .any(|e| e.question_key == CORRECTS && e.effective.is_none())
    );
}

#[test]
fn a_link_is_read_from_its_cut_off_on() {
    let at = |share: f64| {
        let said = with(Answers::new(), ANSWERS_TURN, choice(&[("neither", share)]));
        read(correction_classifier::POINT, ANSWERS_TURN, &said)
    };
    assert_eq!(at(SURE_AT).as_deref(), Some("neither"));
    assert_eq!(at(SURE_AT - A_HAIR), None);
}

#[test]
fn an_answer_that_is_not_there_is_not_read() {
    for composer in composers() {
        assert_eq!((composer.effective)(&Answers::new(), &Value::Null), None);
    }
}

fn read_in(composed: &Value, axis: &str, answers: &Answers) -> Option<String> {
    let ask = json!({"composed": composed});
    let of = |c: &Composer| c.point == POINT && c.axis == axis;
    let composer = composers().into_iter().find(of)?;
    (composer.effective)(answers, &ask)
}

#[test]
fn a_sure_acceptance_is_still_a_correction_when_the_message_finds_fault() {
    let sure = with(a_judged_turn(), REACTION, choice(&[("accepted", 0.99)]));
    let says = |fault: f64| {
        let answers = with(sure.clone(), FINDS_FAULT, noul(fault));
        read(POINT, REACTION, &answers)
    };
    assert_eq!(says(0.8).as_deref(), Some("corrected"));
    assert_eq!(says(0.1).as_deref(), Some("accepted"));
}

#[test]
fn an_answer_taken_from_the_classifier_counts_as_if_the_judge_had_given_it() {
    let mut own = with(a_judged_turn(), REACTION, choice(&[("accepted", 0.99)]));
    own.remove(FINDS_FAULT);
    let taken = |fault: f64| json!({"read_with": {"answers": {FINDS_FAULT: noul(fault)}, "corrected": null}});
    let says = |fault: f64| read_in(&taken(fault), REACTION, &own);
    assert_eq!(says(0.8).as_deref(), Some("corrected"));
    assert_eq!(says(0.1).as_deref(), Some("accepted"));
    assert_eq!(read_in(&json!({}), REACTION, &own), None, "nobody kept it");
}

#[test]
fn a_turn_whose_correction_another_model_decided_stays_what_that_model_made_of_it() {
    let shares = [("accepted", 0.1), ("corrected", 0.9)];
    let sure = with(a_judged_turn(), REACTION, choice(&shares));
    let live = |share: Value| json!({"live": {"corrected_by": "small-1"}, "read_with": {"answers": {}, "corrected": share}});
    for (share, reaction, fault) in [
        (json!(0.1), Some("accepted"), Some("false")),
        (json!(0.8), Some("corrected"), Some("true")),
        (Value::Null, None, None),
    ] {
        let answers = with(sure.clone(), FINDS_FAULT, noul(0.9));
        let said = |axis: &str| read_in(&live(share.clone()), axis, &answers);
        assert_eq!(said(REACTION).as_deref(), reaction, "{share}");
        assert_eq!(said(FINDS_FAULT).as_deref(), fault, "{share}");
    }
}

#[test]
fn only_what_another_model_decided_is_marked_as_decided_by_it() {
    let seen = Seen {
        receipts: &NOT_READ.receipts,
        is_answered: true,
    };
    let asked = Asked::answered(a_judged_turn());
    let marked: BTreeSet<String> = compose(&asked, Shape::TwoAxis { has_next: true }, &seen)
        .map(|composed| effects::decided_by_another_model(effects::of(&composed, &asked, 5)))
        .unwrap_or_default()
        .into_iter()
        .filter(|effect| effect.overridden_by.as_deref() == Some(effects::ANOTHER_MODEL))
        .map(|effect| effect.question_key)
        .collect();
    let both = [REACTION, FINDS_FAULT].map(str::to_owned);
    assert_eq!(marked, BTreeSet::from(both));
}
