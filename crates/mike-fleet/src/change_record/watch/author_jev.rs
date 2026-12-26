use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::author::{Window, written_texts};
use super::author_features;
use crate::change_record::ShellRun;
use crate::llm::LlmError;
use crate::llm::decisions::point::{Asked, Decider, choice};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{ItemEffect, LEARNING, SourceRef, Trace};
use crate::llm::decisions::{Answer, Question};
use crate::store::persistence::change_record::EditCall;

pub const POINT: &str = "change_author";
pub const QUESTION_SET: &str = "change_author_v6";
pub const WHO: &str = "who";
pub const UNKNOWN: &str = "unknown";
pub const CONSUMER: &str = "change_events";
const PICK_AT: f64 = 0.5;
const COMMAND_CHARS: usize = 300;
const REUSE_FOR: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Copy)]
pub struct Facts<'a> {
    pub path: &'a str,
    pub calls: &'a [EditCall],
    pub runs: &'a [ShellRun],
    pub after: Option<&'a str>,
    pub changed: Window,
}

pub fn key(session: i64) -> String {
    format!("s{session}")
}

fn wrote_into_file(call: &EditCall, after: Option<&str>) -> Option<bool> {
    let after = after?;
    let texts = written_texts(call)?;
    Some(texts.iter().all(|text| after.contains(text)))
}

fn overlaps(started: DateTime<Utc>, ended: Option<DateTime<Utc>>, changed: Window) -> bool {
    started <= changed.to && ended.is_none_or(|ended| ended >= changed.from)
}

pub fn trim_command(command: &str, path: &str) -> String {
    if command.chars().count() <= COMMAND_CHARS {
        return command.to_owned();
    }
    let named: Vec<&str> = command
        .lines()
        .filter(|line| !path.is_empty() && line.contains(path))
        .collect();
    let kept = if named.is_empty() {
        command.to_owned()
    } else {
        named.join("\n")
    };
    let before = kept
        .find(path)
        .filter(|_| !named.is_empty())
        .map_or(0, |at| kept[..at].chars().count());
    kept.chars()
        .skip(before.saturating_sub(COMMAND_CHARS / 3))
        .take(COMMAND_CHARS)
        .collect()
}

fn edits_of(session: i64, file: &Facts<'_>) -> Vec<Value> {
    file.calls
        .iter()
        .filter(|call| call.session_id == session && could_write(call, file))
        .map(|call| {
            json!({
                "tool": call.tool_name,
                "its_text_is_in_the_final_file": wrote_into_file(call, file.after),
            })
        })
        .collect()
}

fn touches(run: &ShellRun, path: &str) -> bool {
    run.names_checkout
        || run
            .command
            .as_deref()
            .is_some_and(|command| command.contains(path))
}

pub fn could_write(call: &EditCall, facts: &Facts<'_>) -> bool {
    call.failed != Some(true) && overlaps(call.ran_from, call.ran_to, facts.changed)
}

pub fn ran_during(run: &ShellRun, facts: &Facts<'_>) -> bool {
    overlaps(run.started, run.finished, facts.changed)
}

pub fn overlapping(candidates: &[i64], facts: &Facts<'_>) -> Vec<i64> {
    let active: BTreeSet<i64> = facts
        .calls
        .iter()
        .filter(|call| could_write(call, facts))
        .map(|call| call.session_id)
        .chain(
            facts
                .runs
                .iter()
                .filter(|run| ran_during(run, facts))
                .map(|run| run.session_id),
        )
        .collect();
    candidates
        .iter()
        .copied()
        .filter(|session| active.contains(session))
        .collect()
}

pub fn has_evidence(candidates: &[i64], facts: &Facts<'_>) -> bool {
    facts
        .calls
        .iter()
        .any(|call| candidates.contains(&call.session_id) && could_write(call, facts))
        || facts.runs.iter().any(|run| {
            candidates.contains(&run.session_id)
                && ran_during(run, facts)
                && touches(run, facts.path)
        })
}

fn commands_of(session: i64, file: &Facts<'_>) -> Vec<String> {
    file.runs
        .iter()
        .filter(|run| run.session_id == session && ran_during(run, file))
        .filter_map(|run| run.command.as_deref())
        .map(|command| trim_command(command, file.path))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Seen {
    Nothing,
    GitRewrote,
    Named,
    Edited,
}

impl Seen {
    fn says(self) -> &'static str {
        match self {
            Self::Nothing => {
                "its commands name neither the file nor a git command that rewrites files"
            }
            Self::GitRewrote => {
                "one of its commands is a git command that rewrites the files of the folder"
            }
            Self::Named => "one of its commands names the file",
            Self::Edited => "an edit tool call of this session wrote the file",
        }
    }
}

const GIT_REWRITES: [&str; 11] = [
    "am",
    "apply",
    "checkout",
    "cherry-pick",
    "merge",
    "pull",
    "rebase",
    "reset",
    "restore",
    "stash",
    "switch",
];

pub fn rewrites_the_folder(command: &str) -> bool {
    command.split(['\n', ';', '|', '&', '(']).any(|part| {
        let mut words = part.split_whitespace().skip_while(|word| {
            let program = word.trim_start_matches(['"', '\'', '`']);
            program != "git" && program != "gh"
        });
        match words.next() {
            Some(program) if program.ends_with("gh") => {
                words.next() == Some("pr") && matches!(words.next(), Some("merge" | "checkout"))
            }
            Some(_) => {
                while let Some(word) = words.next() {
                    let word = word.trim_end_matches([')', '"', '\'', '`']);
                    if word == "-C" || word == "-c" {
                        words.next();
                    } else if !word.starts_with('-') {
                        return GIT_REWRITES.contains(&word);
                    }
                }
                false
            }
            None => false,
        }
    })
}

fn seen_by_code(session: i64, file: &Facts<'_>) -> Seen {
    let edited = file
        .calls
        .iter()
        .any(|call| call.session_id == session && could_write(call, file));
    let name = file.path.rsplit('/').next().unwrap_or(file.path);
    let in_commands = file
        .runs
        .iter()
        .filter(|run| run.session_id == session && ran_during(run, file))
        .filter_map(|run| run.command.as_deref())
        .map(|command| {
            if !name.is_empty() && command.contains(name) {
                Seen::Named
            } else if rewrites_the_folder(command) {
                Seen::GitRewrote
            } else {
                Seen::Nothing
            }
        })
        .max()
        .unwrap_or(Seen::Nothing);
    if edited { Seen::Edited } else { in_commands }
}

fn candidate_facts(session: i64, file: &Facts<'_>) -> Value {
    json!({
        "id": key(session),
        "edits_of_the_file": edits_of(session, file),
        "commands_during_the_change": commands_of(session, file),
        "seen_by_code": seen_by_code(session, file).says(),
    })
}

pub fn state(candidates: &[i64], file: &Facts<'_>) -> Value {
    let sessions: Vec<Value> = candidates
        .iter()
        .map(|session| candidate_facts(*session, file))
        .collect();
    json!({"changed_file": file.path, "candidate_sessions": sessions})
}

pub fn questions(candidates: &[i64], file: &Facts<'_>) -> BTreeMap<String, Question> {
    let mut options: Vec<(String, String)> = candidates
        .iter()
        .map(|session| {
            let seen = seen_by_code(*session, file).says();
            (key(*session), format!("session {session}: {seen}"))
        })
        .collect();
    options.push((
        UNKNOWN.to_owned(),
        "none of them: no command names the file or rewrites the folder".to_owned(),
    ));
    let listed: Vec<(&str, &str)> = options
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let who = choice(
        "`changed_file` was written while these sessions worked in the same folder. The state shows what each was running at that moment, and in `seen_by_code` what code found in its commands. Which session wrote the file?",
        &listed,
    );
    BTreeMap::from([(WHO.to_owned(), who)])
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Verdict {
    Named { session: i64, probability: f64 },
    Nobody,
    Unanswered,
}

pub fn compose(asked: &Asked, candidates: &[i64]) -> Verdict {
    let Some((picked, probability)) = asked.choice(WHO) else {
        return Verdict::Unanswered;
    };
    let session = candidates.iter().find(|session| key(**session) == picked);
    match session {
        None if picked != UNKNOWN => Verdict::Unanswered,
        Some(session) if probability >= PICK_AT => Verdict::Named {
            session: *session,
            probability,
        },
        _ => Verdict::Nobody,
    }
}

pub fn effective(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let offered: Vec<i64> = ask["state"]["candidate_sessions"]
        .as_array()?
        .iter()
        .filter_map(|session| session["id"].as_str()?.strip_prefix('s')?.parse().ok())
        .collect();
    match compose(&Asked::answered(answers.clone()), &offered) {
        Verdict::Named { session, .. } => Some(key(session)),
        Verdict::Nobody => Some(UNKNOWN.to_owned()),
        Verdict::Unanswered => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Answered {
    pub verdict: Verdict,
    pub stopped: bool,
}

fn shortened(candidates: &[i64], file: &Facts<'_>) -> Vec<String> {
    let sessions: BTreeSet<i64> = file
        .runs
        .iter()
        .filter(|run| candidates.contains(&run.session_id) && ran_during(run, file))
        .filter(|run| {
            let command = run.command.as_deref().unwrap_or_default();
            command.chars().nth(COMMAND_CHARS).is_some()
        })
        .map(|run| run.session_id)
        .collect();
    sessions
        .into_iter()
        .map(|session| {
            let session = key(session);
            format!("a command of {session} to {COMMAND_CHARS} characters")
        })
        .collect()
}

pub fn tool_uses_shown(candidates: &[i64], file: &Facts<'_>) -> BTreeMap<i64, DateTime<Utc>> {
    let edits = file
        .calls
        .iter()
        .filter(|call| could_write(call, file))
        .map(|call| (call.session_id, call.tool_use_id, call.ran_from));
    let commands = file
        .runs
        .iter()
        .filter(|run| ran_during(run, file))
        .map(|run| (run.session_id, run.tool_use_id, run.started));
    edits
        .chain(commands)
        .filter(|(session, ..)| candidates.contains(session))
        .map(|(_, tool_use, started)| (tool_use, started))
        .collect()
}

fn subject_of(candidates: &[i64], change: i64, file: &Facts<'_>) -> DecisionSubject {
    let sources = tool_uses_shown(candidates, file)
        .into_iter()
        .map(|(tool_use, started)| SourceRef {
            kind: "tool_use",
            id: tool_use.to_string(),
            revision: None,
            happened_at: Some(started),
            available_at: Some(started),
        })
        .collect();
    DecisionSubject {
        trace: Trace {
            subject_key: Some(change_key(change)),
            sources,
            cut: shortened(candidates, file),
            feature_version: Some(author_features::VERSION.to_owned()),
            ..Trace::default()
        },
        ..DecisionSubject::default()
    }
}

pub fn change_key(change: i64) -> String {
    format!("change:{change}")
}

async fn answers(
    decider: &Decider,
    candidates: &[i64],
    file: &Facts<'_>,
    subject: DecisionSubject,
) -> Asked {
    let mut state = state(candidates, file);
    state[LEARNING] = author_features::learning(candidates, file);
    let asking = questions(candidates, file);
    let known = decider
        .reuse(QUESTION_SET, &state, &asking, &subject, REUSE_FOR)
        .await;
    if let Some(known) = known {
        return known;
    }
    decider
        .ask(
            QUESTION_SET,
            state,
            asking,
            subject,
            json!({"pick_at": PICK_AT}),
        )
        .await
}

fn about_this_call_only(asked: &Asked) -> bool {
    asked.this_item_only || asked.error.as_deref() == Some(LlmError::Timeout.to_string().as_str())
}

fn effect_of(verdict: Verdict, change: i64) -> ItemEffect {
    let (action, effective) = match verdict {
        Verdict::Named { session, .. } => ("name", Some(json!(key(session)))),
        Verdict::Nobody => ("none", Some(json!(UNKNOWN))),
        Verdict::Unanswered => ("ask_again", None),
    };
    ItemEffect {
        effective,
        destination: Some(change_key(change)),
        ..ItemEffect::new(WHO, CONSUMER, action)
    }
}

pub async fn ask(decider: &Decider, candidates: &[i64], file: &Facts<'_>, change: i64) -> Answered {
    let asked = answers(
        decider,
        candidates,
        file,
        subject_of(candidates, change, file),
    )
    .await;
    let verdict = compose(&asked, candidates);
    let (score, applied) = match verdict {
        Verdict::Named { probability, .. } if decider.applies() => (probability, "chosen"),
        Verdict::Named { probability, .. } => (probability, "none"),
        _ => (1.0, "none"),
    };
    let composed = asked.composed(json!({"score": score}));
    decider
        .mark_items(&asked, composed, applied, &[effect_of(verdict, change)])
        .await;
    Answered {
        verdict,
        stopped: asked.error.is_some() && !about_this_call_only(&asked),
    }
}

#[cfg(test)]
#[path = "author_jev_tests.rs"]
mod tests;
