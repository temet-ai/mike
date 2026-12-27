use std::collections::BTreeMap;

use serde_json::Value;

use super::example::yes_or_no;
use super::{effort, gate_blame, leaf_checks, stop};
use crate::change_record::code_scan::judge::{self as code_finding, DEFERS, SPECIFIC};
use crate::launch::fleet::decisions::commit_message::{self, DESCRIBES, UNMENTIONED};
use crate::launch::fleet::decisions::effort::LABEL_AT;
use crate::launch::fleet::decisions::stop::{CLAIMS_DONE, UNANSWERED, WAITING};
use crate::launch::fleet::decisions::triage::{NEXT_STEP, compose as compose_triage};
use crate::launch::fleet::decisions::triage_history::History;
use crate::launch::fleet::decisions::wake;
use crate::launch::fleet::gate_blame_jev;
use crate::launch::fleet::leaves::{judge_jev, judge_trace, solver_jev};
use crate::launch::fleet::operator_route::{self, NEEDS, routes_to_coordinator};
use crate::llm::decisions::Answer;
use crate::llm::decisions::learning::replay::Composer;
use crate::llm::decisions::point::Asked;

type Answers = BTreeMap<String, Answer>;

pub fn stored(answers: &Value) -> Asked {
    Asked::answered(serde_json::from_value(answers.clone()).unwrap_or_default())
}

fn triage(answers: &Answers, ask: &Value) -> Option<String> {
    let history = History::from_state(&ask["state"]["history"]);
    let (found, _) = compose_triage(&Asked::answered(answers.clone()), &history)?;
    Some(found.action.key().to_owned())
}

fn waiting(answers: &Answers, _: &Value) -> Option<String> {
    stop::effective(&Asked::answered(answers.clone()), WAITING)
}

fn unanswered(answers: &Answers, _: &Value) -> Option<String> {
    stop::effective(&Asked::answered(answers.clone()), UNANSWERED)
}

fn needs_operator(answers: &Answers, _: &Value) -> Option<String> {
    let needs = operator_route::compose(&Asked::answered(answers.clone()))?;
    Some(yes_or_no(!routes_to_coordinator(Some(needs))))
}

fn step(answers: &Answers, _: &Value) -> Option<String> {
    let (key, _) = answers.first_key_value()?;
    let asked = Asked::answered(answers.clone());
    let (label, p) = asked.choice(key)?;
    (p >= LABEL_AT).then(|| label.to_owned())
}

fn criterion(answers: &Answers, ask: &Value) -> Option<String> {
    let place = answers
        .keys()
        .find_map(|key| key.strip_prefix("criterion_")?.parse().ok())?;
    let asked = Asked::answered(answers.clone());
    leaf_checks::effective(&asked, &ask["state"], place).map(yes_or_no)
}

fn claims_done(answers: &Answers, _: &Value) -> Option<String> {
    stop::effective(&Asked::answered(answers.clone()), CLAIMS_DONE)
}

fn wakes(answers: &Answers, _: &Value) -> Option<String> {
    super::wake::in_effect(&Asked::answered(answers.clone()))
}

fn describes(answers: &Answers, ask: &Value) -> Option<String> {
    let shown = ask["state"]["share_of_the_change_shown"].as_f64()?;
    let asked = Asked::answered(answers.clone());
    commit_message::acted_on(&asked, DESCRIBES, shown).map(yes_or_no)
}

fn unmentioned(answers: &Answers, _: &Value) -> Option<String> {
    let asked = Asked::answered(answers.clone());
    commit_message::acted_on(&asked, UNMENTIONED, 1.0).map(yes_or_no)
}

fn whose(answers: &Answers, ask: &Value) -> Option<String> {
    let commits = gate_blame::listed(&ask["state"]).len();
    gate_blame_jev::answer_key(&Asked::answered(answers.clone()), commits)
}

fn remedy(answers: &Answers, _: &Value) -> Option<String> {
    solver_jev::reached(&Asked::answered(answers.clone())).map(str::to_owned)
}

fn part(answers: &Answers, kind: &str) -> Option<String> {
    let question = answers.keys().find(|key| key.starts_with(kind))?;
    judge_trace::part_answer(&Asked::answered(answers.clone()), question).map(yes_or_no)
}

fn clause(answers: &Answers, _: &Value) -> Option<String> {
    part(answers, "clause_")
}

fn runs_check(answers: &Answers, _: &Value) -> Option<String> {
    part(answers, "runs_check_")
}

fn caveat(answers: &Answers, _: &Value) -> Option<String> {
    part(answers, "caveat_")
}

fn specific(answers: &Answers, _: &Value) -> Option<String> {
    code_finding::acted_on(&Asked::answered(answers.clone()), SPECIFIC).map(yes_or_no)
}

fn defers(answers: &Answers, _: &Value) -> Option<String> {
    code_finding::acted_on(&Asked::answered(answers.clone()), DEFERS).map(yes_or_no)
}

const fn composer(
    point: &'static str,
    axis: &'static str,
    effective: fn(&Answers, &Value) -> Option<String>,
) -> Composer {
    Composer {
        point,
        axis,
        version: 1,
        effective,
    }
}

pub fn composers() -> Vec<Composer> {
    vec![
        composer("fleet_triage", NEXT_STEP, triage),
        Composer {
            version: 2,
            ..composer(judge_jev::POINT, leaf_checks::AXIS, criterion)
        },
        composer("fleet_stop_check", WAITING, waiting),
        composer("fleet_stop_check", UNANSWERED, unanswered),
        composer("fleet_effort", effort::AXIS, step),
        composer(operator_route::POINT, NEEDS, needs_operator),
        composer("fleet_stop_check", CLAIMS_DONE, claims_done),
        composer("fleet_wake_check", wake::WAKE_QUESTION, wakes),
        composer("fleet_commit_message", DESCRIBES, describes),
        composer("fleet_commit_message", UNMENTIONED, unmentioned),
        composer(gate_blame_jev::POINT, gate_blame_jev::WHOSE, whose),
        composer(solver_jev::POINT, solver_jev::ACTION, remedy),
        composer(judge_jev::POINT, "clause_*_*", clause),
        composer(judge_jev::POINT, "runs_check_*", runs_check),
        composer(judge_jev::POINT, "caveat_*", caveat),
        composer(code_finding::POINT, SPECIFIC, specific),
        composer(code_finding::POINT, DEFERS, defers),
    ]
}

#[cfg(test)]
#[path = "cutoffs_tests.rs"]
mod cutoffs_tests;

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn effective(point: &str, axis: &str, answers: Value, ask: &Value) -> Option<String> {
        let answers = serde_json::from_value(answers).unwrap_or_default();
        let composer = composers()
            .into_iter()
            .find(|composer| composer.point == point && composer.axis == axis)?;
        (composer.effective)(&answers, ask)
    }

    fn choice(key: &str, picked: &str, shares: Value) -> Value {
        json!({key: {"type": "choice", "choice": picked, "probabilities": shares}})
    }

    #[test]
    fn a_retry_that_already_failed_becomes_the_next_likeliest_step() {
        let answers = choice(
            NEXT_STEP,
            "retry",
            json!({"retry": 0.7, "fix_env": 0.2, "fix_code": 0.1}),
        );
        let first = json!({"state": {"history": {}}});
        let of = |ask: &Value| effective("fleet_triage", NEXT_STEP, answers.clone(), ask);
        assert_eq!(of(&first).as_deref(), Some("retry"));
        let again =
            json!({"state": {"history": {"it_failed_the_same_way_on_these_same_files": 1}}});
        assert_eq!(of(&again).as_deref(), Some("fix_env"));
    }

    #[test]
    fn each_yes_or_no_uses_the_threshold_of_its_live_caller() {
        let noul = |key: &str, p: f64| json!({key: {"type": "noul", "noul": p}});
        let none = json!({});
        let waits = |p| effective("fleet_stop_check", WAITING, noul(WAITING, p), &none);
        assert_eq!(waits(0.55).as_deref(), Some("false"));
        assert_eq!(waits(0.65).as_deref(), Some("true"));
        let needs = |p| effective("needs_operator", NEEDS, noul(NEEDS, p), &none);
        assert_eq!(needs(0.35).as_deref(), Some("true"));
        assert_eq!(needs(0.25).as_deref(), Some("false"));
    }

    #[test]
    fn a_step_the_model_is_unsure_of_has_no_answer() {
        let of = |p: f64| {
            let answers = choice("step_7", "work", json!({"work": p}));
            effective("fleet_effort", effort::AXIS, answers, &json!({}))
        };
        assert_eq!(of(0.7).as_deref(), Some("work"));
        assert_eq!(of(0.5), None);
    }

    #[test]
    fn a_criterion_between_the_thresholds_is_left_to_the_model_judge() {
        let ask = json!({"state": {
            "criteria": [
                {"id": "C1", "text": "it builds", "check": "read it"},
                {"id": "C2", "text": "it runs", "check": "make run"},
            ],
            "report": {
                "commit": "abc", "criteria": ["C1", "C2"], "exercised_command": "make run",
                "exercised_exit": 0, "exercised_output_ref": "", "tests_changed": [],
                "unestablished": [],
            },
        }});
        let of = |p: f64| {
            let answers = json!({"criterion_2": {"type": "noul", "noul": p}});
            effective("leaf_judge", leaf_checks::AXIS, answers, &ask)
        };
        assert_eq!(of(0.6).as_deref(), Some("true"));
        assert_eq!(of(0.4), None);
        assert_eq!(of(0.1).as_deref(), Some("false"));
    }

    #[test]
    fn a_suspect_or_a_remedy_the_model_is_unsure_of_is_not_acted_on() {
        let ask = json!({"state": {"commits_oldest_first": [{}, {}]}});
        let whose = |picked: &str, p: f64| {
            let answers = choice(gate_blame_jev::WHOSE, picked, json!({picked: p}));
            effective("gate_blame", gate_blame_jev::WHOSE, answers, &ask)
        };
        assert_eq!(whose("c2", 0.6).as_deref(), Some("c2"));
        assert_eq!(whose("c2", 0.4).as_deref(), Some("none"));
        assert_eq!(whose("machine", 0.4).as_deref(), Some("machine"));
        let remedy = |picked: &str, p: f64| {
            let answers = choice(solver_jev::ACTION, picked, json!({picked: p}));
            effective("problem_solver", solver_jev::ACTION, answers, &json!({}))
        };
        assert_eq!(remedy("new_task", 0.6).as_deref(), Some("new_task"));
        assert_eq!(remedy("new_task", 0.4), None);
        assert_eq!(remedy("escalate", 0.4).as_deref(), Some("escalate"));
        assert_eq!(
            remedy("needs_authority", 0.4).as_deref(),
            Some("needs_authority")
        );
    }

    #[test]
    fn a_message_is_held_and_a_commit_judged_only_as_the_live_code_does() {
        let mail = |picked: &str, p: f64| {
            let answers = choice(wake::WAKE_QUESTION, picked, json!({picked: p}));
            effective("fleet_wake_check", wake::WAKE_QUESTION, answers, &json!({}))
        };
        assert_eq!(mail("not_yet", 0.7).as_deref(), Some("not_yet"));
        assert_eq!(mail("not_yet", 0.5).as_deref(), Some("wake"));
        let message = |p: f64, shown: f64| {
            let ask = json!({"state": {"share_of_the_change_shown": shown}});
            let answers = json!({DESCRIBES: {"type": "noul", "noul": p}});
            effective("fleet_commit_message", DESCRIBES, answers, &ask)
        };
        assert_eq!(message(0.3, 1.0).as_deref(), Some("false"));
        assert_eq!(message(0.45, 1.0).as_deref(), Some("true"));
        assert_eq!(message(0.3, 0.2), None);
    }
}
