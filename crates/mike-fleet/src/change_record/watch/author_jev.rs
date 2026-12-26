use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::author::{Window, written_texts};
use crate::change_record::ShellRun;
use crate::llm::LlmError;
use crate::llm::decisions::Question;
use crate::llm::decisions::point::{Asked, Decider, choice};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::reuse::recent_own_answers;
use crate::store::persistence::change_record::EditCall;

pub const POINT: &str = "change_author";
pub const QUESTION_SET: &str = "change_author_v6";
pub const FILES_PER_CALL: usize = 4;
const WHO: &str = "who";
const UNKNOWN: &str = "unknown";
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

fn key(session: i64) -> String {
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

fn merged(mut base: Value, extra: Value) -> Value {
    if let (Some(into), Value::Object(from)) = (base.as_object_mut(), extra) {
        into.extend(from);
    }
    base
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

fn edits_of(session: i64, files: &[Facts<'_>]) -> Vec<Value> {
    let edits = |file: &Facts<'_>| -> Vec<Value> {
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
    };
    match files {
        [one] => edits(one),
        several => several
            .iter()
            .flat_map(|file| {
                edits(file)
                    .into_iter()
                    .map(|edit| merged(edit, json!({"file": file.path})))
            })
            .collect(),
    }
}

fn touches(run: &ShellRun, path: &str) -> bool {
    run.names_checkout
        || run
            .command
            .as_deref()
            .is_some_and(|command| command.contains(path))
}

fn could_write(call: &EditCall, facts: &Facts<'_>) -> bool {
    call.failed != Some(true) && overlaps(call.ran_from, call.ran_to, facts.changed)
}

fn ran_during(run: &ShellRun, facts: &Facts<'_>) -> bool {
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

fn command_for(command: &str, files: &[Facts<'_>]) -> String {
    let named: Vec<String> = files
        .iter()
        .filter(|file| command.contains(file.path))
        .map(|file| trim_command(command, file.path))
        .collect::<BTreeSet<String>>()
        .into_iter()
        .collect();
    if named.is_empty() {
        trim_command(command, "")
    } else {
        named.join("\n")
    }
}

fn commands_of(session: i64, files: &[Facts<'_>]) -> Vec<String> {
    let Some(first) = files.first() else {
        return Vec::new();
    };
    first
        .runs
        .iter()
        .filter(|run| run.session_id == session && ran_during(run, first))
        .filter_map(|run| run.command.as_deref())
        .map(|command| command_for(command, files))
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

fn rewrites_the_folder(command: &str) -> bool {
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

fn candidate_facts(session: i64, files: &[Facts<'_>]) -> Value {
    let seen = match files {
        [one] => Value::from(seen_by_code(session, one).says()),
        several => several
            .iter()
            .map(|file| {
                (
                    file.path.to_owned(),
                    seen_by_code(session, file).says().into(),
                )
            })
            .collect::<serde_json::Map<String, Value>>()
            .into(),
    };
    json!({
        "id": key(session),
        "edits_of_the_file": edits_of(session, files),
        "commands_during_the_change": commands_of(session, files),
        "seen_by_code": seen,
    })
}

pub fn state(candidates: &[i64], files: &[Facts<'_>]) -> Value {
    let sessions: Vec<Value> = candidates
        .iter()
        .map(|session| candidate_facts(*session, files))
        .collect();
    match files {
        [one] => json!({"changed_file": one.path, "candidate_sessions": sessions}),
        several => json!({
            "changed_files": several.iter().map(|file| file.path).collect::<Vec<_>>(),
            "candidate_sessions": sessions,
        }),
    }
}

fn numbered(question: &str, file: usize) -> String {
    match file {
        0 => question.to_owned(),
        later => format!("{question}_{}", later + 1),
    }
}

fn who_question(candidates: &[i64], file: &Facts<'_>, called: &str) -> Question {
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
    choice(
        &format!(
            "`{called}` was written while these sessions worked in the same folder. The state shows what each was running at that moment, and in `seen_by_code` what code found in its commands. Which session wrote the file?"
        ),
        &listed,
    )
}

pub fn questions(candidates: &[i64], files: &[Facts<'_>]) -> BTreeMap<String, Question> {
    files
        .iter()
        .enumerate()
        .map(|(at, file)| {
            let called = if files.len() == 1 {
                "changed_file"
            } else {
                file.path
            };
            (numbered(WHO, at), who_question(candidates, file, called))
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Verdict {
    Named { session: i64, probability: f64 },
    Nobody,
    Unanswered,
}

pub fn compose(asked: &Asked, file: usize, candidates: &[i64]) -> Verdict {
    let Some((picked, probability)) = asked.choice(&numbered(WHO, file)) else {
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

#[derive(Debug, Clone, PartialEq)]
pub struct Answered {
    pub verdicts: Vec<Verdict>,
    pub stopped: bool,
}

async fn answers(decider: &Decider, candidates: &[i64], files: &[Facts<'_>]) -> Asked {
    let state = state(candidates, files);
    if let Some((_, known)) = recent_own_answers(decider, QUESTION_SET, &state, REUSE_FOR).await {
        return known;
    }
    decider
        .ask(
            QUESTION_SET,
            state,
            questions(candidates, files),
            DecisionSubject::default(),
            json!({"pick_at": PICK_AT}),
        )
        .await
}

fn mean_probability(verdicts: &[Verdict]) -> Option<f64> {
    let named: Vec<f64> = verdicts
        .iter()
        .filter_map(|verdict| match verdict {
            Verdict::Named { probability, .. } => Some(*probability),
            _ => None,
        })
        .collect();
    (!named.is_empty()).then(|| named.iter().sum::<f64>() / named.len() as f64)
}

fn about_this_call_only(asked: &Asked) -> bool {
    asked.this_item_only || asked.error.as_deref() == Some(LlmError::Timeout.to_string().as_str())
}

async fn ask_once(decider: &Decider, candidates: &[i64], files: &[Facts<'_>]) -> (Answered, bool) {
    let asked = answers(decider, candidates, files).await;
    let verdicts: Vec<Verdict> = (0..files.len())
        .map(|file| compose(&asked, file, candidates))
        .collect();
    let named = mean_probability(&verdicts);
    let applied = if named.is_some() && decider.applies() {
        "chosen"
    } else {
        "none"
    };
    let score = json!({"score": named.unwrap_or(1.0)});
    decider.mark(&asked, asked.composed(score), applied).await;
    let failed = asked.error.is_some();
    let split = failed && about_this_call_only(&asked);
    let stopped = failed && !split;
    (Answered { verdicts, stopped }, split)
}

pub async fn ask(decider: &Decider, candidates: &[i64], files: &[Facts<'_>]) -> Answered {
    let (together, split) = ask_once(decider, candidates, files).await;
    if !split || files.len() < 2 {
        return together;
    }
    let mut alone = Answered {
        verdicts: vec![Verdict::Unanswered; files.len()],
        stopped: false,
    };
    for (verdict, file) in alone.verdicts.iter_mut().zip(files.chunks(1)) {
        let (answered, _) = ask_once(decider, candidates, file).await;
        *verdict = answered
            .verdicts
            .first()
            .copied()
            .unwrap_or(Verdict::Unanswered);
        if answered.stopped {
            alone.stopped = true;
            break;
        }
    }
    alone
}

#[cfg(test)]
#[path = "author_jev_tests.rs"]
mod tests;
