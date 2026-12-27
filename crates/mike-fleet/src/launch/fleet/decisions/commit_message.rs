use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::config::{Mode, Point};
use super::{FleetDecisions, text};
use crate::launch::fleet::commit_note::parse_numstat;
use crate::launch::fleet::gate_blame::Change;
use crate::launch::fleet::hunks;
use crate::launch::fleet::learned::outcome::{self, acting_on, came_to, overruled};
use crate::launch::fleet::learned::{self, learning};
use crate::llm::decisions::Question;
use crate::llm::decisions::point::{Asked, Decider, noul};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{ItemEffect, NotAsked};

pub const QUESTION_SET: &str = "fleet_commit_message_v3";
pub const DIFF_CHARS: usize = 6_000;
pub const LEAST_COVERED: f64 = 0.5;
const SYMBOLS: usize = 24;
const INTENT_BYTES: usize = 600;
pub const DESCRIBES_BELOW: f64 = 0.4;
pub const UNMENTIONED_ABOVE: f64 = 0.6;

pub const DESCRIBES: &str = "message_describes_diff";
pub const UNMENTIONED: &str = "diff_has_unmentioned_work";

pub struct Landed<'a> {
    pub repo: &'a str,
    pub sha: &'a str,
    pub message: &'a str,
    pub seat: &'a str,
    pub session_db_id: Option<i64>,
    pub fleet_id: Option<i64>,
    pub task: Option<String>,
}

pub struct Diff {
    pub numstat: String,
    pub text: String,
}

pub fn questions() -> BTreeMap<String, Question> {
    BTreeMap::from([
        (
            DESCRIBES.to_owned(),
            noul(
                "Does `commit_message` name the main change that the diff makes?",
                "Yes, the message says what this commit does, in its own words.",
                "No, the message is about something the diff does not do, or says nothing about the change.",
            ),
        ),
        (
            UNMENTIONED.to_owned(),
            noul(
                "Is there a second, unrelated change in the diff that `commit_message` says nothing about? Tests, docs, generated files and small edits that belong to the named change do not count.",
                "Yes: another feature or fix is in the diff, and the message does not mention it.",
                "No: the diff is the change the message names, with what belongs to it.",
            ),
        ),
    ])
}

pub fn state(landed: &Landed<'_>, diff: &Diff) -> Value {
    let files: Vec<Value> = parse_numstat(&diff.numstat)
        .into_iter()
        .map(|file| {
            json!({
                "added": file.added,
                "deleted": file.deleted,
                "is_generated": hunks::is_generated(&file.path),
                "path": file.path,
            })
        })
        .collect();
    let patch = [diff.text.clone()];
    let shown = hunks::shown(&patch, &hunks::words(landed.message), DIFF_CHARS);
    let mut symbols: Vec<String> = Change::from_diff("", &diff.text)
        .defines
        .into_iter()
        .collect();
    symbols.sort();
    symbols.truncate(SYMBOLS);
    json!({
        "commit_message": landed.message.trim(),
        "task": landed.task.as_deref().map(|task| text::head(task, INTENT_BYTES)),
        "files": files,
        "names_the_diff_defines": symbols,
        "hunks": shown.text,
        "files_not_shown": shown.left_out,
        "share_of_the_change_shown": (shown.covered * 100.0).round() / 100.0,
    })
}

pub fn shown_of(state: &Value) -> f64 {
    state
        .get("share_of_the_change_shown")
        .and_then(Value::as_f64)
        .unwrap_or(0.0)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    pub warnings: Vec<String>,
    pub score: f64,
}

pub fn compose(asked: &Asked, covered: f64) -> Verdict {
    if asked.failed() {
        return Verdict {
            warnings: Vec::new(),
            score: 1.0,
        };
    }
    let describes = asked.noul(DESCRIBES).unwrap_or(1.0);
    let unmentioned = asked.noul(UNMENTIONED).unwrap_or(0.0);
    let mut warnings = Vec::new();
    if describes < DESCRIBES_BELOW && covered >= LEAST_COVERED {
        warnings.push(format!(
            "the commit message does not seem to describe the change it contains (match {:.0}%); say what the diff does",
            describes * 100.0
        ));
    }
    if unmentioned > UNMENTIONED_ABOVE {
        warnings.push(format!(
            "the diff holds work the commit message does not mention ({:.0}% sure); name it in the message or commit it separately",
            unmentioned * 100.0
        ));
    }
    let score = if warnings.is_empty() {
        describes.min(1.0 - unmentioned)
    } else {
        1.0 - describes.min(1.0 - unmentioned)
    };
    Verdict { warnings, score }
}

pub fn applied_of(asked: &Asked, verdict: &Verdict, covered: f64) -> &'static str {
    if asked.failed() {
        "none"
    } else if !verdict.warnings.is_empty() {
        "warned"
    } else if covered < LEAST_COVERED {
        "too_little_shown"
    } else {
        "passed"
    }
}

pub async fn for_report(
    decisions: Option<&FleetDecisions>,
    (def, seated, fleet_id): (
        &super::super::definition::FleetDefinition,
        &super::super::seated::Seated,
        i64,
    ),
    (request, report): (
        &super::super::commit::CommitRequest,
        &super::super::commit::CommitReport,
    ),
) -> Vec<String> {
    let Some(sha) = report.sha.as_deref().filter(|_| report.refused.is_none()) else {
        return Vec::new();
    };
    let mode = def.session_decision_mode(Point::CommitMessage, seated, request.session);
    let session_db_id = match decisions {
        Some(d) => d
            .persist()
            .resolve_session_db_id(&request.session.to_string())
            .await
            .ok()
            .flatten(),
        None => None,
    };
    let task = def
        .tasks
        .get(&report.task)
        .map(|task| format!("{}: {}", task.name, task.brief));
    let landed = Landed {
        task,
        repo: &def.repo,
        sha,
        message: &request.message,
        seat: &report.seat,
        session_db_id,
        fleet_id: Some(fleet_id),
    };
    warnings(decisions, mode, &landed).await
}

pub async fn read_diff(landed: &Landed<'_>) -> Option<Diff> {
    let parent = format!("{}^", landed.sha);
    let numstat = super::super::watch::git(
        landed.repo,
        &["diff", "--numstat", &parent, landed.sha],
        None,
    )
    .await?;
    let diff = super::super::watch::git(landed.repo, &["diff", &parent, landed.sha], None).await?;
    Some(Diff {
        numstat: String::from_utf8_lossy(&numstat).into_owned(),
        text: String::from_utf8_lossy(&diff).into_owned(),
    })
}

pub async fn warnings(
    decisions: Option<&FleetDecisions>,
    mode: Mode,
    landed: &Landed<'_>,
) -> Vec<String> {
    let Some(decider) = decisions.and_then(|d| d.decider(Point::CommitMessage, mode)) else {
        return Vec::new();
    };
    let Some(diff) = read_diff(landed).await else {
        decider.not_asked(
            QUESTION_SET,
            &json!({"commit_message": landed.message.trim()}),
            &subject_of(landed),
            NotAsked::EvidenceMissing("the_diff_could_not_be_read"),
        );
        return Vec::new();
    };
    ask(&decider, landed, state(landed, &diff)).await
}

fn subject_of(landed: &Landed<'_>) -> DecisionSubject {
    DecisionSubject {
        session_id: landed.session_db_id,
        seat: Some(landed.seat.to_owned()),
        commit_sha: Some(landed.sha.to_owned()),
        fleet_run_id: landed.fleet_id,
        ..DecisionSubject::default()
    }
}

pub fn acted_on(asked: &Asked, question: &str, covered: f64) -> Option<bool> {
    let p = asked.noul(question)?;
    if question == UNMENTIONED {
        return Some(p > UNMENTIONED_ABOVE);
    }
    (covered >= LEAST_COVERED).then_some(p >= DESCRIBES_BELOW)
}

fn effects(landed: &Landed<'_>, asked: &Asked, covered: f64) -> Vec<ItemEffect> {
    [(DESCRIBES, false), (UNMENTIONED, true)]
        .into_iter()
        .map(|(question, warns_on)| {
            let said = acted_on(asked, question, covered).filter(|_| !asked.failed());
            let action = match said {
                Some(said) if said == warns_on => "warned",
                Some(_) => "passed",
                None => "none",
            };
            let place = (outcome::COMMIT, format!("commit:{}", landed.sha));
            let little_shown = question == DESCRIBES
                && covered < LEAST_COVERED
                && asked.noul(DESCRIBES).is_some_and(|p| p < DESCRIBES_BELOW);
            overruled(
                little_shown.then_some("too_little_of_the_diff_was_shown"),
                acting_on(
                    said.map(|said| said.to_string()),
                    came_to(question, place, action),
                ),
            )
        })
        .collect()
}

async fn ask(decider: &Decider, landed: &Landed<'_>, state: Value) -> Vec<String> {
    let covered = shown_of(&state);
    let known = learned::commit_message::by_question(&state, [DESCRIBES, UNMENTIONED]);
    let mut subject = subject_of(landed);
    if covered < 1.0 {
        subject.trace.cut.push("hunks".to_owned());
    }
    let thresholds =
        json!({"describes_below": DESCRIBES_BELOW, "unmentioned_above": UNMENTIONED_ABOVE});
    let asked = decider
        .ask(
            QUESTION_SET,
            learning(state, known),
            questions(),
            subject,
            thresholds,
        )
        .await;
    let verdict = compose(&asked, covered);
    if !decider.applies() {
        decider
            .mark(
                &asked,
                asked.composed(json!({"score": verdict.score})),
                "none",
            )
            .await;
        return Vec::new();
    }
    let applied = applied_of(&asked, &verdict, covered);
    decider
        .mark_items(
            &asked,
            asked.composed(json!({"score": verdict.score})),
            applied,
            &effects(landed, &asked, covered),
        )
        .await;
    verdict.warnings
}

#[cfg(test)]
#[path = "commit_message_tests.rs"]
mod tests;
