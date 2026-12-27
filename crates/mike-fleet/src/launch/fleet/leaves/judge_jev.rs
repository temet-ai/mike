use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::clauses::{a_clause_is_missing, clause_questions, every_clause_shown};
use super::judge::{CriterionText, JudgeAnswer, JudgeInput, JudgeVerdict, Judged, ReportFacts};
use super::judge_trace::{effects, traced};
use super::named_check::{Runs, named_commands, runs};
use super::proofs::{self, Standing};
use crate::launch::fleet::hunks::{self, words};
use crate::launch::fleet::learned::outcome::{done, yes};
use crate::launch::fleet::learned::{leaf, learning};
use crate::llm::decisions::Question;
use crate::llm::decisions::point::{Asked, Decider, noul};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::ByRule;

pub const POINT: &str = "leaf_judge";
pub const QUESTION_SET: &str = "leaf_judge_v7";
pub const PASS_AT: f64 = 0.75;
pub const FAIL_AT: f64 = 0.25;
pub const LEANS_MET_AT: f64 = 0.5;
pub const RUNS_CHECK_AT: f64 = 0.75;
pub const CAVEAT_AT: f64 = 0.5;
pub const QUESTIONS_PER_CALL: usize = 24;
const DIFF_CHARS: usize = 6_000;
const FILES_NAMED: usize = 12;

#[derive(Debug, Clone, PartialEq)]
pub enum Composed {
    Pass { weakest: f64 },
    Fail { unmet: Vec<(String, f64)> },
    Check,
}

fn key(place: usize) -> String {
    format!("criterion_{place}")
}

pub(super) fn runs_check_key(place: usize) -> String {
    format!("runs_check_{place}")
}

fn caveat_key(place: usize) -> String {
    format!("caveat_{place}")
}

pub(super) fn placed(criteria: &[CriterionText]) -> impl Iterator<Item = (usize, &CriterionText)> {
    criteria.iter().enumerate().map(|(at, c)| (at + 1, c))
}

pub(super) fn runs_the_named_check(criterion: &CriterionText, report: &ReportFacts) -> bool {
    let named = named_commands(&criterion.check);
    !named.is_empty()
        && named.iter().all(|command| {
            matches!(
                runs(&report.exercised_command, command),
                Runs::Exactly | Runs::Within
            )
        })
}

pub fn imitates_the_named_check(criterion: &CriterionText, report: &ReportFacts) -> bool {
    named_commands(&criterion.check)
        .iter()
        .any(|command| runs(&report.exercised_command, command) == Runs::Imitated)
}

fn met_question(criterion: &CriterionText) -> Question {
    noul(
        &format!(
            "A fleet worker reported its task done. Does the evidence (the report, the exercised command with its exit code and the end of its output in `report.exercised_output`, the test cases in the files that check runs in `report.check_tests`, the changed tests and the diff; a fleet_check receipt the report cites is in `report.cited_receipts` with its command, exit code and output tail, and is evidence that the check ran and what it printed, so weigh it as you weigh the diff) show that this task's part of criterion {} is met, judged by task_brief, while the parts given to the tasks in shared_with are theirs to show: {}",
            criterion.id, criterion.text
        ),
        "The evidence shows the criterion is met.",
        "The evidence does not show the criterion is met, or shows it is not.",
    )
}

fn runs_check_question(criterion: &CriterionText) -> Question {
    noul(
        &format!(
            "Does `report.exercised_command` run the check that criterion {} names in its `check` field, the same command or one that covers it: {}",
            criterion.id, criterion.check
        ),
        "The exercised command is that check, or runs it with the same test files or targets.",
        "The exercised command is some other command, or the criterion names no check it runs.",
    )
}

fn caveat_question(criterion: &CriterionText) -> Question {
    noul(
        &format!(
            "Does an item in `report.unestablished` say that something criterion {} requires is not shown? The criterion: {}",
            criterion.id, criterion.text
        ),
        "An unestablished item names a part of this criterion that the evidence does not show.",
        "Every unestablished item is a caveat this criterion does not require, such as an estimate its check allows or a live observation it does not ask for.",
    )
}

pub fn questions(criteria: &[CriterionText], report: &ReportFacts) -> BTreeMap<String, Question> {
    let mut out = BTreeMap::new();
    for (place, criterion) in placed(criteria) {
        out.insert(key(place), met_question(criterion));
        if !runs_the_named_check(criterion, report) {
            out.insert(runs_check_key(place), runs_check_question(criterion));
        }
        out.extend(clause_questions(place, criterion));
        if !report.unestablished.is_empty() {
            out.insert(caveat_key(place), caveat_question(criterion));
        }
    }
    out
}

pub fn in_calls(questions: BTreeMap<String, Question>) -> Vec<BTreeMap<String, Question>> {
    let mut calls = Vec::new();
    let mut left = questions.into_iter().peekable();
    while left.peek().is_some() {
        calls.push(left.by_ref().take(QUESTIONS_PER_CALL).collect());
    }
    calls
}

fn wanted(criteria: &[CriterionText]) -> std::collections::BTreeSet<String> {
    criteria
        .iter()
        .flat_map(|c| words(&format!("{} {}", c.text, c.check)))
        .collect()
}

pub fn state(input: &JudgeInput) -> Value {
    let focused = hunks::shown(&input.diffs, &wanted(&input.criteria), DIFF_CHARS);
    let diff = if focused.text.is_empty() {
        super::task_diff::excerpt(&input.diffs)
    } else {
        focused.text
    };
    let not_shown: Vec<&String> = focused.left_out.iter().take(FILES_NAMED).collect();
    json!({
        "task": input.task,
        "criteria": input.criteria,
        "report": input.report,
        "revision_proofs": input.proofs,
        "exercised_command_on_this_commit": input.exercised,
        "diff": diff,
        "files_not_shown": not_shown,
        "open_obligations": input.open_obligations,
        "task_brief": input.task_brief,
        "shared_with": input.shared_with,
    })
}

fn caveat_blocks(asked: &Asked, place: usize, report: &ReportFacts) -> bool {
    !report.unestablished.is_empty()
        && asked
            .noul(&caveat_key(place))
            .is_none_or(|p| p >= CAVEAT_AT)
}

fn shown_met(
    asked: &Asked,
    (place, criterion): (usize, &CriterionText),
    report: &ReportFacts,
    met: f64,
) -> bool {
    if every_clause_shown(asked, place, criterion) {
        return true;
    }
    let runs_check = runs_the_named_check(criterion, report)
        || asked
            .noul(&runs_check_key(place))
            .is_some_and(|p| p >= RUNS_CHECK_AT);
    !a_clause_is_missing(asked, place, criterion)
        && (met >= PASS_AT || (met >= LEANS_MET_AT && runs_check))
}

pub fn criterion_answer(
    asked: &Asked,
    at: (usize, &CriterionText),
    report: &ReportFacts,
) -> Option<bool> {
    let met = asked.noul(&key(at.0))?;
    if met <= FAIL_AT && !every_clause_shown(asked, at.0, at.1) {
        return Some(false);
    }
    let is_shown = report.exercised_exit == Some(0)
        && !imitates_the_named_check(at.1, report)
        && shown_met(asked, at, report, met)
        && !caveat_blocks(asked, at.0, report);
    is_shown.then_some(true)
}

pub fn decide(asked: &Asked, criteria: &[CriterionText], report: &ReportFacts) -> Composed {
    if asked.failed() || criteria.is_empty() {
        return Composed::Check;
    }
    let mut unmet = Vec::new();
    let mut weakest = Some(1.0_f64);
    for at in placed(criteria) {
        let Some(p) = asked.noul(&key(at.0)) else {
            return Composed::Check;
        };
        match criterion_answer(asked, at, report) {
            Some(true) => weakest = weakest.map(|least| least.min(p)),
            Some(false) => unmet.push((at.1.id.clone(), p)),
            None => weakest = None,
        }
    }
    match weakest {
        _ if !unmet.is_empty() => Composed::Fail { unmet },
        Some(weakest) => Composed::Pass { weakest },
        None => Composed::Check,
    }
}

pub fn questions_about(
    place: usize,
    criteria: &[CriterionText],
    report: &ReportFacts,
) -> BTreeMap<String, Question> {
    let own = [key(place), runs_check_key(place), caveat_key(place)];
    let clause = format!("clause_{place}_");
    questions(criteria, report)
        .into_iter()
        .filter(|(question, _)| own.contains(question) || question.starts_with(&clause))
        .collect()
}

fn exercise_is_contradicted(input: &JudgeInput) -> bool {
    matches!(input.exercised, Some(Standing::Failed | Standing::Stale))
}

pub fn proof_holds(input: &JudgeInput) -> bool {
    proofs::complete(&input.proofs) && !exercise_is_contradicted(input)
}

pub fn compose(asked: &Asked, input: &JudgeInput) -> Composed {
    match decide(asked, &input.criteria, &input.report) {
        Composed::Pass { .. } if !proof_holds(input) => Composed::Check,
        decided => decided,
    }
}

fn evidence_read(input: &JudgeInput) -> Vec<String> {
    let mut read = vec![
        format!(
            "report: exercised `{}` (exit {:?}), changed tests {:?}",
            input.report.exercised_command, input.report.exercised_exit, input.report.tests_changed
        ),
        format!(
            "the diffs of the task's {} commit(s) up to {}",
            input.diffs.len(),
            input.floor.sha()
        ),
    ];
    read.extend(input.proofs.iter().filter_map(|proof| {
        let receipt = proof.receipt?;
        Some(format!("receipt {receipt}: `{}`", proof.command))
    }));
    read
}

pub fn refuted(input: &JudgeInput) -> Option<JudgeAnswer> {
    let failed = proofs::failed(&input.proofs);
    if failed.is_empty() {
        return None;
    }
    let mut criteria: Vec<String> = failed.iter().map(|p| p.criterion.clone()).collect();
    criteria.dedup();
    let sha = input.floor.sha().to_owned();
    Some(JudgeAnswer {
        verdict: JudgeVerdict::Fail,
        criteria,
        needed: Some(proofs::needed(&failed, &sha)),
        evidence_read: evidence_read(input),
        observation: "A check that a criterion names failed on the reported commit.".to_owned(),
        checks: Vec::new(),
        sha,
    })
}

pub fn answer_of(composed: &Composed, input: &JudgeInput) -> Option<JudgeAnswer> {
    let (verdict, criteria, needed, observation) = match composed {
        Composed::Check => return None,
        Composed::Pass { weakest } => (
            JudgeVerdict::Pass,
            input.criteria.iter().map(|c| c.id.clone()).collect(),
            None,
            format!(
                "The decision model found every criterion shown met by the report and the diff; the least certain answer was {:.0}% yes.",
                weakest * 100.0
            ),
        ),
        Composed::Fail { unmet } => (
            JudgeVerdict::Fail,
            unmet.iter().map(|(id, _)| id.clone()).collect(),
            Some(unmet_text(unmet, input)),
            format!(
                "The decision model found {} criterion(s) not shown met by the report and the diff.",
                unmet.len()
            ),
        ),
    };
    Some(JudgeAnswer {
        verdict,
        criteria,
        sha: input.floor.sha().to_owned(),
        evidence_read: evidence_read(input),
        needed,
        observation,
        checks: Vec::new(),
    })
}

fn unmet_text(unmet: &[(String, f64)], input: &JudgeInput) -> String {
    unmet
        .iter()
        .map(|(id, p)| {
            let text = input
                .criteria
                .iter()
                .find(|c| &c.id == id)
                .map_or("", |c| c.text.as_str());
            format!(
                "Criterion {id} ({text}) is not shown met by the report and the diff ({:.0}% yes); show it with a check that exercises it.",
                p * 100.0
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn joined(parts: &[Asked]) -> Asked {
    let mut whole = Asked::default();
    for part in parts {
        whole.record_id = whole.record_id.or(part.record_id);
        whole.expected += part.expected;
        whole.error = whole.error.or_else(|| part.error.clone());
        whole.this_item_only |= part.this_item_only;
        whole
            .answers
            .extend(part.answers.iter().map(|(k, a)| (k.clone(), a.clone())));
    }
    whole
}

pub async fn keep_what_the_receipts_said(
    decider: &Decider,
    input: &JudgeInput,
    mut subject: DecisionSubject,
) {
    let refuted: Vec<(String, f64)> = proofs::failed(&input.proofs)
        .iter()
        .map(|proof| (proof.criterion.clone(), 0.0))
        .collect();
    subject.trace = traced(input, &subject, 0);
    let answers = placed(&input.criteria)
        .filter(|(_, criterion)| refuted.iter().any(|(id, _)| *id == criterion.id))
        .map(|(place, _)| (key(place), yes(false)))
        .collect();
    let asked = decider.settled_by_rule(
        QUESTION_SET,
        &state(input),
        &questions(&input.criteria, &input.report),
        &subject,
        ByRule {
            rule: "the_named_check_failed",
            answers,
        },
    );
    let composed = Composed::Fail { unmet: refuted };
    let effects = effects(
        (&asked, &asked),
        &composed,
        (input, &subject),
        decider.applies(),
    );
    let verdict = asked.composed(json!({"verdict": "fail", "task": input.task}));
    decider
        .mark_items(&asked, verdict, done(decider, "chosen"), &effects)
        .await;
}

async fn ask(decider: &Decider, input: &JudgeInput, subject: &DecisionSubject) -> Vec<Asked> {
    let facts = state(input);
    let mut parts = Vec::new();
    let calls = in_calls(questions(&input.criteria, &input.report));
    for (at, call) in calls.into_iter().enumerate() {
        let subject = DecisionSubject {
            trace: traced(input, subject, at),
            ..subject.clone()
        };
        let known = leaf::by_question(&facts, call.keys());
        let part = decider
            .ask(
                QUESTION_SET,
                learning(facts.clone(), known),
                call,
                subject,
                json!({"pass_at": PASS_AT, "fail_at": FAIL_AT}),
            )
            .await;
        let is_over = part.failed();
        parts.push(part);
        if is_over {
            break;
        }
    }
    parts
}

fn whole_or_failed(parts: &[Asked], input: &JudgeInput) -> Asked {
    let mut whole = joined(parts);
    whole.expected = questions(&input.criteria, &input.report).len();
    whole
}

pub async fn jev_judge(
    decider: &Decider,
    input: &JudgeInput,
    subject: DecisionSubject,
) -> Option<Judged> {
    if !input.floor.reaches_judge() {
        return None;
    }
    let parts = ask(decider, input, &subject).await;
    let asked = whole_or_failed(&parts, input);
    let composed = compose(&asked, input);
    let answer = answer_of(&composed, input).filter(|_| decider.applies());
    let score = match &composed {
        Composed::Pass { weakest } => *weakest,
        Composed::Fail { unmet } => unmet.iter().map(|(_, p)| 1.0 - p).fold(1.0, f64::min),
        Composed::Check => 0.0,
    };
    let applied = if answer.is_some() { "chosen" } else { "none" };
    let verdict = match &composed {
        Composed::Pass { .. } => Some("pass"),
        Composed::Fail { .. } => Some("fail"),
        Composed::Check => None,
    };
    for part in &parts {
        let mut said = json!({"score": score, "verdict": verdict, "task": input.task});
        if part.record_id != asked.record_id {
            said["part_of"] = json!(asked.record_id);
        }
        let effects = effects(
            (part, &asked),
            &composed,
            (input, &subject),
            answer.is_some(),
        );
        decider
            .mark_items(part, part.composed(said), applied, &effects)
            .await;
    }
    answer.map(|answer| Judged {
        answer,
        checked: Vec::new(),
    })
}

#[cfg(test)]
#[path = "judge_jev_imitation_tests.rs"]
mod imitation_tests;
#[cfg(test)]
#[path = "judge_jev_tests.rs"]
mod tests;
