use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use sqlx::types::Json;

use super::*;
use crate::launch::fleet::decisions::test_support::shared_db;
use crate::launch::fleet::decisions::{effort as steps, stop as stops, triage as triages};
use crate::launch::fleet::gate_blame::Change;
use crate::launch::fleet::gate_blame_jev::Candidate;
use crate::launch::fleet::leaves::judge::{CriterionText, ReportFacts};
use crate::launch::fleet::leaves::solver::Dossier;
use crate::llm::decisions::Question;
use crate::llm::decisions::learning::axis_of;
use crate::store::persistence::fleet::effort::Unlabelled;

type Cutoffs = BTreeMap<String, f64>;
type Questions = BTreeMap<String, Question>;

const A_HAIR: f64 = 0.01;
const LEAST_PICKED: f64 = 0.35;

struct Asking {
    point: &'static str,
    questions: Questions,
    ask: Value,
}

#[derive(sqlx::FromRow)]
struct Row {
    point: String,
    axis: String,
    cutoffs: Option<Json<Cutoffs>>,
    min_confidence: Option<f64>,
    error_costs: Json<Cutoffs>,
}

fn step() -> Unlabelled {
    Unlabelled {
        request_id: 7,
        seat: "worker-T1".to_owned(),
        trigger: String::new(),
        text: String::new(),
        tools: String::new(),
        response: String::new(),
        seconds: None,
        own_check_running: false,
    }
}

fn blamed() -> Questions {
    let change = Change::default();
    let candidate = |commit, seat| Candidate {
        commit,
        seat,
        change: &change,
        lexical: None,
    };
    gate_blame_jev::questions(&[candidate("abc", "worker-T1"), candidate("def", "worker-T2")])
}

fn remedies() -> Questions {
    solver_jev::questions(&Dossier {
        problem_id: "p-1".to_owned(),
        trigger: "floor_failed".to_owned(),
        detail: String::new(),
        plan_version: None,
        tasks: Vec::new(),
        earlier_decisions: Vec::new(),
        lessons: Vec::new(),
        allowed_decisions: crate::launch::fleet::problems::DecisionKind::names(),
        turns: 0,
        minutes: 0,
        decisions_before_the_operator: 3,
    })
}

fn report(unestablished: &[&str]) -> ReportFacts {
    ReportFacts {
        commit: "abc".to_owned(),
        criteria: vec!["C1".to_owned()],
        exercised_command: "make run".to_owned(),
        exercised_exit: Some(0),
        exercised_output_ref: String::new(),
        exercised_output: String::new(),
        check_tests: Vec::new(),
        cited_receipts: Vec::new(),
        tests_changed: Vec::new(),
        unestablished: unestablished.iter().map(|one| (*one).to_owned()).collect(),
    }
}

fn judged(text: &str, report: &ReportFacts) -> Asking {
    let criteria = [CriterionText {
        id: "C1".to_owned(),
        text: text.to_owned(),
        check: "A person reads it.".to_owned(),
    }];
    Asking {
        point: judge_jev::POINT,
        questions: judge_jev::questions(&criteria, report),
        ask: json!({"state": {"criteria": criteria, "report": report}}),
    }
}

fn plain(point: &'static str, questions: Questions, state: Value) -> Asking {
    Asking {
        point,
        questions,
        ask: json!({ "state": state }),
    }
}

fn all_that_is_asked() -> Vec<Asking> {
    let in_parts = judged(
        "The command does all of it: reads the file; writes the file; closes the file",
        &report(&["The file was not closed."]),
    );
    let only_parts = in_parts
        .questions
        .into_iter()
        .filter(|(key, _)| !key.starts_with("criterion_"))
        .collect();
    let commits = json!({"commits_oldest_first": [{}, {}]});
    vec![
        judged("it builds", &report(&[])),
        plain(judge_jev::POINT, only_parts, json!({})),
        plain("fleet_stop_check", stops::questions(true), json!({})),
        plain("fleet_wake_check", wake::questions(), json!({})),
        plain("fleet_triage", triages::questions(), json!({"history": {}})),
        plain(
            "fleet_commit_message",
            commit_message::questions(),
            json!({"share_of_the_change_shown": 1.0}),
        ),
        plain("fleet_effort", steps::questions(&[step()]), json!({})),
        plain(gate_blame_jev::POINT, blamed(), commits),
        plain(solver_jev::POINT, remedies(), json!({})),
        plain(
            operator_route::POINT,
            operator_route::questions(),
            json!({}),
        ),
        plain(code_finding::POINT, code_finding::questions(), json!({})),
    ]
}

fn options_of(question: &Question) -> Vec<String> {
    match question {
        Question::Choice { criteria, .. } => criteria.keys().cloned().collect(),
        _ => vec!["true".to_owned(), "false".to_owned()],
    }
}

fn answer(question: &Question, text: &str, chance: f64) -> Answer {
    let Question::Choice { criteria, .. } = question else {
        return Answer::Noul {
            noul: if text == "true" { chance } else { 1.0 - chance },
            confidence: Some(chance),
        };
    };
    let others = criteria.len().saturating_sub(1).max(1) as f64;
    let share = |option: &String| {
        let share = if option == text {
            chance
        } else {
            (1.0 - chance) / others
        };
        (option.clone(), share)
    };
    Answer::Choice {
        choice: text.to_owned(),
        probabilities: criteria.keys().map(share).collect(),
        confidence: Some(chance),
    }
}

fn one_answer<'a>(point: &str, text: &'a str) -> &'a str {
    match (point, text) {
        ("fleet_wake_check", "unrelated") => super::super::wake::HELD,
        _ => text,
    }
}

fn differences(asking: &Asking, key: &str, cutoffs: &Cutoffs) -> Vec<String> {
    let axis = axis_of(key);
    let named = format!("{} {axis}", asking.point);
    let question = &asking.questions[key];
    let Some(composer) = composers()
        .into_iter()
        .find(|composer| composer.point == asking.point && composer.axis == axis)
    else {
        return vec![format!("{named}: no composer reads it")];
    };
    let read = |text: &str, chance: f64| {
        let answers = BTreeMap::from([(key.to_owned(), answer(question, text, chance))]);
        (composer.effective)(&answers, &asking.ask)
    };
    let mut found = Vec::new();
    for text in options_of(question) {
        let Some(cut) = cutoffs.get(&text).or_else(|| cutoffs.get("*")) else {
            found.push(format!("{named}: no cut-off for {text}"));
            continue;
        };
        let is_choice = matches!(question, Question::Choice { .. });
        let above = (cut + A_HAIR).max(if is_choice { LEAST_PICKED } else { 0.0 });
        let said = read(&text, above);
        let meant = one_answer(asking.point, &text);
        if said.as_deref() != Some(meant) {
            found.push(format!("{named}: {text} at {above:.2} is read as {said:?}"));
        }
        if *cut > 0.0 && read(&text, cut - A_HAIR).as_deref() == Some(meant) {
            found.push(format!("{named}: {text} still counts below {cut}"));
        }
    }
    found
}

fn least_that_the_costs_ask(row: &Row) -> f64 {
    let dearest = row.error_costs.0.values().copied().fold(1.0, f64::max);
    let cut_offs = row.cutoffs.iter().flat_map(|cutoffs| cutoffs.0.values());
    cut_offs.copied().fold(dearest / (dearest + 1.0), f64::max)
}

#[tokio::test]
async fn every_question_a_fleet_point_asks_has_the_cut_off_its_caller_acts_on() -> anyhow::Result<()>
{
    let Some(handle) = shared_db().await? else {
        return Ok(());
    };
    let asked = all_that_is_asked();
    let points: Vec<String> = asked.iter().map(|one| one.point.to_owned()).collect();
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT point, axis, cutoffs, min_confidence, error_costs
           FROM decisions.learning_policies WHERE point = ANY ($1)",
    )
    .bind(points)
    .fetch_all(handle.pool())
    .await?;
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();
    for asking in &asked {
        for key in asking.questions.keys() {
            let axis = axis_of(key);
            let row = rows
                .iter()
                .find(|row| row.point == asking.point && row.axis == axis);
            match row.and_then(|row| row.cutoffs.as_ref()) {
                Some(cutoffs) => found.extend(differences(asking, key, &cutoffs.0)),
                None => found.push(format!("{} {axis}: no cut-offs", asking.point)),
            }
            seen.insert((asking.point.to_owned(), axis));
        }
    }
    for row in &rows {
        let named = (row.point.clone(), row.axis.clone());
        if !seen.contains(&named) {
            found.push(format!("{named:?} has a policy and is never asked"));
        }
        let least = least_that_the_costs_ask(row) - 1e-9;
        if row.min_confidence.is_none_or(|sure| sure < least) {
            found.push(format!("{named:?} has to be at least {least:.2} sure"));
        }
    }
    assert!(found.is_empty(), "{found:#?}");
    let read: BTreeSet<_> = composers()
        .iter()
        .map(|composer| (composer.point.to_owned(), composer.axis.to_owned()))
        .collect();
    assert_eq!(read, seen);
    Ok(())
}
