use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::decisions::failure_text::{cleaned, first_error};
use super::gate_blame::{Blame, Change, Evidence, Suspect, distinctive_words};
use super::learned::outcome::{self, acting_on, came_to};
use super::learned::{self, learning};
use crate::llm::decisions::Question;
use crate::llm::decisions::point::{Asked, Decider, choice};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::text::tail_chars;
use crate::llm::decisions::trace::{NotAsked, Trace};

pub const POINT: &str = "gate_blame";
pub const QUESTION_SET: &str = "gate_blame_v2";
pub const WHOSE: &str = "whose";
pub const NONE: &str = "none";
pub const NOBODYS: [(&str, &str); 4] = [
    (
        "older",
        "A commit that is not listed here caused it, one before these or one no seat of this run made.",
    ),
    (
        "failed_before",
        "The same failure was there before these commits.",
    ),
    (
        "machine",
        "The machine caused it, not a commit: a lock, the network, a full disk, a missing tool or a timeout.",
    ),
    (NONE, "None of these commits caused the failure."),
];
pub const NAMED_FROM: f64 = 0.5;
const SHARED_NAMES: usize = 8;
const MAX_CANDIDATES: usize = 12;
const MAX_FILES: usize = 8;
const OUTPUT_CHARS: usize = 3000;

pub struct Candidate<'a> {
    pub commit: &'a str,
    pub seat: &'a str,
    pub change: &'a Change,
    pub lexical: Option<&'a Evidence>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Range {
    pub passed: Option<String>,
    pub failed: String,
    pub since: usize,
    pub by_others: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Pick {
    Candidate { index: usize, probability: f64 },
    Nobody { probability: f64 },
}

fn key(position: usize) -> String {
    format!("c{}", position + 1)
}

fn short(commit: &str) -> &str {
    commit.get(..10).unwrap_or(commit)
}

fn files_of(change: &Change) -> Vec<&str> {
    change
        .files
        .iter()
        .take(MAX_FILES)
        .map(String::as_str)
        .collect()
}

fn meaning(candidate: &Candidate<'_>) -> String {
    format!(
        "Commit {} by seat {}, which changed {}.",
        short(candidate.commit),
        candidate.seat,
        files_of(candidate.change).join(", ")
    )
}

pub fn questions(candidates: &[Candidate<'_>]) -> BTreeMap<String, Question> {
    let mut options: Vec<(String, String)> = candidates
        .iter()
        .enumerate()
        .map(|(at, candidate)| (key(at), meaning(candidate)))
        .collect();
    options.extend(NOBODYS.map(|(key, means)| (key.to_owned(), means.to_owned())));
    let listed: Vec<(&str, &str)> = options
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    BTreeMap::from([(
        WHOSE.to_owned(),
        choice(
            "A gate command failed. Which of these commits, made since the gate last passed, caused the failure shown in the output?",
            &listed,
        ),
    )])
}

fn shared_names(output: &str, change: &Change) -> Vec<String> {
    let mut shared: Vec<String> = distinctive_words(output)
        .filter(|word| change.words.contains(*word) || change.defines.contains(*word))
        .map(str::to_owned)
        .collect();
    shared.sort();
    shared.dedup();
    shared.truncate(SHARED_NAMES);
    shared
}

pub fn state(output: &str, candidates: &[Candidate<'_>], range: &Range) -> Value {
    let output = cleaned(output);
    let output = output.as_str();
    let listed: Vec<Value> = candidates
        .iter()
        .enumerate()
        .map(|(at, candidate)| {
            json!({
                "id": key(at),
                "commit": short(candidate.commit),
                "seat": candidate.seat,
                "files": files_of(candidate.change),
                "name_match": candidate.lexical.map(Evidence::reason),
                "names_shared_with_the_output": shared_names(output, candidate.change),
            })
        })
        .collect();
    json!({
        "failing_output_tail": tail_chars(output, OUTPUT_CHARS),
        "first_error": first_error(output),
        "last_green_commit": range.passed.as_deref().map(short),
        "commits_of_this_run_not_listed": range.since.saturating_sub(candidates.len()),
        "commits_by_others_in_between": range.by_others,
        "commits_oldest_first": listed,
    })
}

pub fn compose(asked: &Asked, candidates: usize) -> Option<Pick> {
    if asked.failed() {
        return None;
    }
    let (picked, probability) = asked.choice(WHOSE)?;
    if NOBODYS.iter().any(|(key, _)| *key == picked) {
        return Some(Pick::Nobody { probability });
    }
    let position = (0..candidates).find(|at| key(*at) == picked)?;
    if probability < NAMED_FROM {
        return Some(Pick::Nobody { probability });
    }
    Some(Pick::Candidate {
        index: position,
        probability,
    })
}

pub fn place_of(failed: &str, at: DateTime<Utc>) -> String {
    format!("gate:{failed}/{}", at.timestamp_millis())
}

pub fn answer_key(asked: &Asked, candidates: usize) -> Option<String> {
    match compose(asked, candidates)? {
        Pick::Candidate { index, .. } => Some(key(index)),
        Pick::Nobody { .. } => {
            let (picked, _) = asked.choice(WHOSE)?;
            let is_nobody = NOBODYS.iter().any(|(key, _)| *key == picked);
            Some(if is_nobody { picked } else { NONE }.to_owned())
        }
    }
}

pub fn blame_of(pick: &Pick, candidates: &[Candidate<'_>], since: usize) -> Blame {
    match pick {
        Pick::Nobody { .. } => Blame::NoMatch { since },
        Pick::Candidate { index, probability } => {
            let chosen = &candidates[*index];
            Blame::Suspects(vec![Suspect {
                commit: chosen.commit.to_owned(),
                seat: chosen.seat.to_owned(),
                since,
                evidence: Evidence::Judged {
                    percent: (probability * 100.0).round() as u32,
                },
            }])
        }
    }
}

pub fn candidates_of<'a>(
    commits: &'a [(String, String)],
    changes: &'a [Change],
    lexical: &'a [(usize, Evidence)],
) -> Vec<Candidate<'a>> {
    let first = commits.len().saturating_sub(MAX_CANDIDATES);
    (first..commits.len())
        .map(|index| Candidate {
            commit: &commits[index].0,
            seat: &commits[index].1,
            change: &changes[index],
            lexical: lexical
                .iter()
                .find(|(at, _)| *at == index)
                .map(|(_, found)| found),
        })
        .collect()
}

fn subject_of(range: &Range) -> DecisionSubject {
    DecisionSubject {
        commit_sha: Some(range.failed.clone()),
        trace: Trace {
            subject_key: Some(format!("gate:{}", range.failed)),
            ..Trace::default()
        },
        ..DecisionSubject::default()
    }
}

pub async fn judged(
    decider: &Decider,
    candidates: &[Candidate<'_>],
    output: &str,
    range: &Range,
) -> Option<Blame> {
    let facts = state(output, candidates, range);
    if range.passed.is_none() {
        decider.not_asked(
            QUESTION_SET,
            &facts,
            &subject_of(range),
            NotAsked::EvidenceMissing("no_green_commit_to_start_from"),
        );
        return None;
    }
    let known = BTreeMap::from([(WHOSE.to_owned(), learned::gate_blame::features(&facts))]);
    let asked = decider
        .ask(
            QUESTION_SET,
            learning(facts, known),
            questions(candidates),
            subject_of(range),
            json!({"named_from": NAMED_FROM}),
        )
        .await;
    let pick = compose(&asked, candidates.len());
    let score = match &pick {
        Some(Pick::Candidate { probability, .. } | Pick::Nobody { probability }) => *probability,
        None => 1.0,
    };
    let applied = match (&pick, decider.applies()) {
        (Some(_), true) => "chosen",
        _ => "none",
    };
    let picked = match &pick {
        Some(Pick::Candidate { index, .. }) => candidates.get(*index),
        _ => None,
    };
    let verdict = json!({
        "score": score,
        "picked_seat": picked.map(|c| c.seat),
        "picked_commit": picked.map(|c| c.commit),
    });
    let place = (outcome::GATE, place_of(&range.failed, Utc::now()));
    let effect = acting_on(
        answer_key(&asked, candidates.len()),
        came_to(WHOSE, place, applied),
    );
    decider
        .mark_items(&asked, asked.composed(verdict), applied, &[effect])
        .await;
    pick.filter(|_| decider.applies())
        .map(|pick| blame_of(&pick, candidates, range.since))
}

#[cfg(test)]
#[path = "gate_blame_jev_tests.rs"]
mod tests;
