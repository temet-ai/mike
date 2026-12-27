use super::super::cuts_tests_support::Verdict as Said;
use super::super::cuts_tests_support::example;
use super::super::standing::Learnt;
use super::super::test_data::at;
use super::*;
use crate::lesson_cache::ModelKind;
use crate::lesson_cache::selection_model::{ActiveSelection, Cut, Cuts, Priors, SelectionModel};

const MADE: i64 = 1_000;

fn case(session: i64, said: Said, matched: f64, hours: i64) -> Example {
    let mut row = example(session * 10 + said as i64, said, 1.0);
    (row.session_id, row.family_id, row.request_id) = (session, session, session);
    (row.supplied_at, row.available_at) = (at(hours), at(hours + 1));
    row.inputs.words_match = matched;
    row.inputs.chars = 100;
    row
}

fn sessions(range: std::ops::Range<i64>, beside_matches: f64, hours: i64) -> Vec<Example> {
    range
        .flat_map(|session| {
            [
                case(session, Said::Used, 1.0, hours),
                case(session, Said::NotApplicable, beside_matches, hours),
            ]
        })
        .collect()
}

fn candidate(learnt_from: &[Example]) -> Standing {
    let cut = Cut {
        hold_below: Some(0.5),
        keep: None,
    };
    let mut model = SelectionModel::share_of_each_lesson(None, Priors::EVEN);
    model.kind = ModelKind::AllInputs;
    for (weight, name) in model.applicable.iter_mut().zip(&model.features) {
        *weight = match name.as_str() {
            "one" => -3.0,
            "words_match" => 6.0,
            _ => 0.0,
        };
    }
    model.cuts = Cuts {
        warm: cut,
        cold: cut,
    };
    Standing {
        fit: ActiveSelection {
            fit_id: 7,
            learnt_until: at(MADE),
            model,
        },
        learnt_from: learnt_from.iter().map(Learnt::of).collect(),
    }
}

fn verdict(newer: Vec<Example>, now: i64) -> Verdict {
    verdict_when(Verdict::Holds, newer, now)
}

fn verdict_when(timing: Verdict, newer: Vec<Example>, now: i64) -> Verdict {
    let before = sessions(0..100, 0.0, 10);
    let candidate = candidate(&before);
    let all: Vec<Example> = before.into_iter().chain(newer).collect();
    confirm(&candidate, &all).verdict(timing, at(now))
}

#[test]
fn a_candidate_is_confirmed_only_by_sessions_that_came_after_it() {
    let soon = MADE + 100;
    let nothing_new = verdict(Vec::new(), soon);
    assert!(matches!(nothing_new, Verdict::Waits(why) if why.starts_with("0 of 30")));
    let of_known_sessions = verdict(sessions(0..60, 0.0, MADE + 5), soon);
    assert!(matches!(of_known_sessions, Verdict::Waits(why) if why.starts_with("0 of 30")));
    let nearly = verdict(sessions(200..229, 0.0, MADE + 5), soon);
    assert!(matches!(nearly, Verdict::Waits(why) if why.starts_with("29 of 30")));
    assert_eq!(
        verdict(sessions(200..230, 0.0, MADE + 5), soon),
        Verdict::Holds
    );
}

#[test]
fn a_candidate_that_gains_nothing_on_new_sessions_or_waits_too_long_fails() {
    let no_gain = verdict(sessions(200..240, 1.0, MADE + 5), MADE + 100);
    assert!(matches!(no_gain, Verdict::Fails(why) if why.contains("sessions after it was made")));
    let harmful: Vec<Example> = (200..240)
        .flat_map(|session| {
            [
                case(session, Said::Used, 0.0, MADE + 5),
                case(session, Said::NotApplicable, 1.0, MADE + 5),
            ]
        })
        .collect();
    let harm = verdict(harmful, MADE + 100);
    assert!(matches!(harm, Verdict::Fails(why) if why.contains("holds back")));
    let days = 24 * 61;
    let too_late = verdict(sessions(200..210, 0.0, MADE + 5), MADE + days);
    assert!(matches!(too_late, Verdict::Fails(why) if why.contains("10 of 30")));
}

#[test]
fn a_candidate_whose_cases_were_withdrawn_fails() {
    let before = sessions(0..100, 0.0, 10);
    let candidate = candidate(&before);
    let left = &before[2..];
    let verdict = confirm(&candidate, left).verdict(Verdict::Holds, at(MADE + 1));
    assert!(matches!(verdict, Verdict::Fails(why) if why.contains("withdrawn")));
}

#[test]
fn a_gain_on_new_sessions_is_not_looked_at_before_the_timing_is_known() {
    let gain = || sessions(200..260, 0.0, MADE + 5);
    let no_gain = || sessions(200..260, 1.0, MADE + 5);
    let untimed = || Verdict::Waits("timed on 9 of 100".to_owned());
    let soon = MADE + 100;
    let waiting = verdict_when(untimed(), gain(), soon);
    assert_eq!(waiting, verdict_when(untimed(), no_gain(), soon));
    assert!(matches!(waiting, Verdict::Waits(why) if why.contains("9 of 100; 60 of 30")));
    let slow = Verdict::Fails("it takes 9000 microseconds".to_owned());
    assert_eq!(verdict_when(slow.clone(), gain(), soon), slow);
    let never_timed = verdict_when(untimed(), gain(), MADE + 24 * 61);
    assert!(matches!(never_timed, Verdict::Fails(why) if why.contains("within 60 days")));
}

#[test]
fn a_candidate_is_never_confirmed_or_refused_by_rows_that_only_train() {
    let only_training = |mut rows: Vec<Example>| {
        rows.iter_mut().for_each(|row| row.only_trains = true);
        rows
    };
    let soon = MADE + 100;
    let gains = verdict(only_training(sessions(200..260, 0.0, MADE + 5)), soon);
    assert!(matches!(gains, Verdict::Waits(why) if why.starts_with("0 of 30")));
    let harms = verdict(only_training(sessions(200..260, 1.0, MADE + 5)), soon);
    assert!(matches!(harms, Verdict::Waits(why) if why.starts_with("0 of 30")));
}
