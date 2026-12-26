use serde::Serialize;
use uuid::Uuid;

use super::Route;
use crate::change_record::answers::CheckAfterLastChange;
use crate::launch::fleet::leaves::check_output::NoOutput;
use crate::launch::fleet::report::{CommitFacts, REPORT_KIND, ReportRequest};
use crate::launch::fleet::ruling_proof::RulingProof;

const ENTRY_CHARS: usize = 200;
const UNESTABLISHED_SHOWN: usize = 5;
const REFUSED_SHOWN: usize = 4;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReportAnswer {
    note: Uuid,
    status: &'static str,
    task: String,
    slice: String,
    criteria: Vec<String>,
    commit: Option<String>,
    check: String,
    checked_after_last_change: Option<CheckAfterLastChange>,
    brief_version: Option<i64>,
    refused: Vec<String>,
    refused_total: usize,
    warnings: Vec<String>,
    unestablished: Vec<String>,
    unestablished_total: usize,
    shortened: bool,
    earlier_commands: Option<usize>,
    told_acceptance: bool,
    full_report: String,
}

pub struct Outcome {
    pub note: Uuid,
    pub route: Route,
    pub declared_floor: bool,
    pub told_acceptance: bool,
    pub no_output: Option<NoOutput>,
}

fn status(outcome: &Outcome) -> &'static str {
    match (
        outcome.route,
        outcome.declared_floor,
        outcome.told_acceptance,
    ) {
        (Route::NoCommit, ..) => "not judged: the task has a floor and the report names no commit",
        (Route::Recorded, ..) => "recorded; without a commit no judge reads it",
        (Route::Judge, true, _) => "waiting for the task's floor, then the judge",
        (Route::Judge, false, _) => "waiting for the judge",
        (Route::Acceptance, true, _) => "waiting for the task's floor, then the acceptance seat",
        (Route::Acceptance, false, true) => "sent to the acceptance seat",
        (Route::Acceptance, false, false) => "recorded; the acceptance seat could not be mailed",
    }
}

fn ruling_line(ruling: &RulingProof) -> String {
    let why = ruling
        .problem
        .as_deref()
        .map(|problem| format!(": {problem}"))
        .unwrap_or_default();
    format!(
        "ruling {} (note {}) is {}{why}",
        ruling.obligation_id, ruling.note, ruling.outcome
    )
}

fn refusals(facts: &CommitFacts, outcome: &Outcome) -> Vec<String> {
    let no_commit = (outcome.route == Route::NoCommit)
        .then(|| "no commit: commit with fleet_commit and report again".to_string());
    let unread = facts
        .proof
        .rulings_unavailable
        .as_deref()
        .map(|problem| format!("the task's rulings could not be read: {problem}"));
    let rulings = facts
        .proof
        .rulings
        .iter()
        .filter(|ruling| ruling.required && !ruling.passed())
        .map(ruling_line);
    no_commit.into_iter().chain(unread).chain(rulings).collect()
}

fn entry(text: &str) -> (String, bool) {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match words.char_indices().nth(ENTRY_CHARS) {
        Some((end, _)) => (words[..end].to_string(), true),
        None => (words, false),
    }
}

fn entries(all: &[String], most: usize) -> (Vec<String>, bool) {
    let (shown, cut): (Vec<String>, Vec<bool>) =
        all.iter().take(most).map(|text| entry(text)).unzip();
    (shown, all.len() > most || cut.contains(&true))
}

fn output_warning(req: &ReportRequest, missing: NoOutput) -> (String, bool) {
    let command = req.exercised.as_ref().map(|e| e.command.as_str());
    let (command, cut) = entry(command.unwrap_or_default());
    let why = missing.why();
    let warning = format!(
        "mike has no output for the exercised command `{command}`: {why}. The report is filed, and whoever judges it sees no output of this command. Run it in Bash exactly as you report it, in the foreground and printing its result, or cite its finished fleet_check as `receipt <id>`, and report again."
    );
    (warning, cut)
}

pub fn answer(
    session: Uuid,
    req: &ReportRequest,
    criteria: Vec<String>,
    facts: CommitFacts,
    outcome: &Outcome,
) -> ReportAnswer {
    let all_refused = refusals(&facts, outcome);
    let all_open = req.unestablished.as_deref().unwrap_or_default();
    let (slice, slice_cut) = entry(&req.slice);
    let (refused, refused_cut) = entries(&all_refused, REFUSED_SHOWN);
    let (unestablished, open_cut) = entries(all_open, UNESTABLISHED_SHOWN);
    let (warnings, warning_cut): (Vec<String>, Vec<bool>) = outcome
        .no_output
        .map(|missing| output_warning(req, missing))
        .into_iter()
        .unzip();
    ReportAnswer {
        note: outcome.note,
        status: status(outcome),
        task: req.task.clone(),
        slice,
        criteria,
        commit: facts.commit,
        check: facts.check,
        checked_after_last_change: facts.checked_after_last_change,
        brief_version: facts.brief_version,
        refused,
        refused_total: all_refused.len(),
        warnings,
        unestablished,
        unestablished_total: all_open.len(),
        shortened: slice_cut || refused_cut || open_cut || warning_cut.contains(&true),
        earlier_commands: facts
            .proof
            .unavailable
            .is_none()
            .then_some(facts.proof.receipts.len()),
        told_acceptance: outcome.told_acceptance,
        full_report: format!(
            "the note holds the whole report, with every earlier command and ruling: list_session_notes (session_id {session}, kind {REPORT_KIND}, limit 1, select [\"/notes/notes/0/body\"])"
        ),
    }
}

#[cfg(test)]
#[path = "report_answer_tests.rs"]
mod tests;
