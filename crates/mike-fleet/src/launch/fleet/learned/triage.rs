use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::LazyLock;

use chrono::{DateTime, Utc};
use regex::Regex;
use serde_json::{Value, json};

use super::example::{Case, Found, ask_of, fleet_group};
use super::features::{Features, items, says_any, text};
use super::triage_retry;
use crate::launch::fleet::decisions::failure_text::{
    cleaned, failing_tests, first_error, signature,
};
use crate::launch::fleet::decisions::triage::{NEXT_STEP, QUESTION_SET, questions, state};
use crate::launch::fleet::decisions::triage_history::{EarlierRun, History, RUNS_READ};
use crate::launch::fleet::decisions::triage_rules::{Action, by_rules};
use crate::launch::fleet::hunks::words;
use crate::store::persistence::fleet::TreeCheckRow;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const SOURCE: &str = "fleet_check_rerun_v1";
const STEM_CHARS: usize = 5;

const LOCKS: [&str; 5] = ["lock", "busy", "in use", "deadlock", "address already"];
const NETWORK: [&str; 6] = [
    "connection refused",
    "connection reset",
    "could not resolve",
    "network",
    "502",
    "503",
];
const MISSING: [&str; 5] = [
    "no such file",
    "not found",
    "cannot find",
    "does not exist",
    "missing",
];
const REFUSED: [&str; 4] = [
    "permission denied",
    "unauthorized",
    "forbidden",
    "read-only",
];
const FULL: [&str; 3] = ["no space left", "out of memory", "cannot allocate"];
const ASSERTED: [&str; 5] = ["assert", "panicked", "expected", "left:", "mismatch"];
const COMPILED: [&str; 4] = ["error[e", "could not compile", "error ts", "syntaxerror"];
const LINTED: [&str; 4] = ["clippy", "lint", "prettier", "rustfmt"];

static CHANGES_THE_MACHINE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)\b(?:install|(?:up|down|start|stop)\.sh|docker\s+(?:start|stop|restart|run|rm|pull|compose)|systemctl",
        r"|chown|ln\s+-s|rustup|corepack|pnpm\s+i\b|npm\s+ci|uv\s+sync|createdb|dropdb|prune|cargo\s+clean)",
    ))
    .ok()
});
static MAY_CHANGE_THE_MACHINE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:mkdir|chmod|rm\s+-r|p?kill|export\s+\w+=)").ok());

pub fn features(state: &Value) -> Features {
    let output = text(state, "output");
    let error = text(state, "first_error");
    let command = text(state, "command");
    let history = state.get("history").cloned().unwrap_or_default();
    let count = |key: &str| history.get(key).and_then(Value::as_u64).unwrap_or(0) as usize;
    let exit = state.get("exit_code").and_then(Value::as_i64);
    Features::default()
        .flag("exit_1", exit == Some(1))
        .flag("exit_2", exit == Some(2))
        .flag("exit_100", exit == Some(100))
        .flag("exit_101", exit == Some(101))
        .flag(
            "exit_shell",
            exit.is_some_and(|code| (125..=128).contains(&code)),
        )
        .count("failing_tests", items(state, "failing_tests"))
        .count("output", output.len())
        .flag("has_error_line", !error.is_empty())
        .flag("error_lock", says_any(error, &LOCKS))
        .flag("error_missing", says_any(error, &MISSING))
        .flag("error_refused", says_any(error, &REFUSED))
        .flag("says_lock", says_any(output, &LOCKS))
        .flag("says_network", says_any(output, &NETWORK))
        .flag("says_missing", says_any(output, &MISSING))
        .flag("says_refused", says_any(output, &REFUSED))
        .flag("says_full", says_any(output, &FULL))
        .flag("says_assert", says_any(output, &ASSERTED))
        .flag("says_compile", says_any(output, &COMPILED))
        .flag("says_lint", says_any(output, &LINTED))
        .flag("runs_tests", says_any(command, &["test"]))
        .count("earlier_runs", count("earlier_runs_of_this_check"))
        .known(
            "run_before_passed",
            history
                .get("the_run_before_passed")
                .and_then(Value::as_bool),
        )
        .flag(
            "passed_on_these_files",
            history.get("it_passed_before_on_these_same_files") == Some(&json!(true)),
        )
        .count(
            "same_failure_here",
            count("it_failed_the_same_way_on_these_same_files"),
        )
        .count(
            "same_failure_elsewhere",
            count("it_failed_the_same_way_on_other_files"),
        )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub row: TreeCheckRow,
    pub began_at: DateTime<Utc>,
}

impl Receipt {
    fn is_clean(&self) -> bool {
        self.row.exit_code.is_some() && !self.row.moved()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Between {
    pub edited: Vec<String>,
    pub commands: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settled {
    Step(Action),
    Not(Action),
    Open(&'static str),
}

pub(super) fn machine_changes<'a>(
    commands: &'a [String],
    error: &BTreeSet<String>,
) -> Vec<&'a String> {
    let is = |pattern: &LazyLock<Option<Regex>>, command: &str| {
        pattern.as_ref().is_some_and(|re| re.is_match(command))
    };
    commands
        .iter()
        .filter(|command| {
            is(&CHANGES_THE_MACHINE, command)
                || (is(&MAY_CHANGE_THE_MACHINE, command) && !words(command).is_disjoint(error))
        })
        .collect()
}

fn stem(path: &str) -> Option<String> {
    let path = Path::new(path);
    let name = path.file_stem()?.to_str()?;
    if matches!(name, "mod" | "lib" | "main" | "index") {
        return Some(path.parent()?.file_name()?.to_str()?.to_owned());
    }
    Some(name.trim_end_matches("_tests").to_owned())
}

fn names_the_file(output: &str, path: &str) -> bool {
    output.contains(path)
        || stem(path).is_some_and(|stem| stem.len() >= STEM_CHARS && output.contains(&stem))
}

fn its_tests_pass_now(command: &str, output: &str, next_output: &str) -> bool {
    let failed = failing_tests(output);
    let still = failing_tests(&cleaned(next_output));
    command.contains("no-fail-fast")
        && !failed.is_empty()
        && !still.is_empty()
        && failed.is_disjoint(&still)
}

pub fn settle(failed: &Receipt, next: &Receipt, between: &Between) -> Settled {
    let output = cleaned(&failed.row.output);
    let is_same_tree = failed.row.state == next.row.state;
    if !next.row.passed() && !its_tests_pass_now(&failed.row.command, &output, &next.row.output) {
        let repeats = signature(&output) == signature(&cleaned(&next.row.output));
        return if is_same_tree && repeats && between.edited.is_empty() {
            Settled::Not(Action::Retry)
        } else {
            Settled::Open("open: the next run failed too")
        };
    }
    let is_unchanged = is_same_tree && between.edited.is_empty();
    if is_unchanged && !next.row.passed() {
        return Settled::Open("open: the retry failed on something else");
    }
    let error = words(first_error(&output).unwrap_or_default());
    let machine = machine_changes(&between.commands, &error);
    match (is_unchanged, machine.as_slice()) {
        (true, []) => Settled::Step(Action::Retry),
        (true, changed) => {
            let is_about_it = |c: &&&String| !words(c).is_disjoint(&error);
            if changed.iter().any(|c| is_about_it(&c)) {
                Settled::Step(Action::FixEnvironment)
            } else {
                Settled::Open("open: the machine changed in a way the failure does not name")
            }
        }
        (false, [_, ..]) => Settled::Open("open: files and the machine both changed"),
        (false, []) if between.edited.is_empty() => {
            Settled::Open("open: the files differ and no edit was seen")
        }
        (false, []) => {
            if between
                .edited
                .iter()
                .any(|path| names_the_file(&output, path))
            {
                Settled::Step(Action::FixCode)
            } else {
                Settled::Open("open: no edited file is named in the failure")
            }
        }
    }
}

fn history_of(receipt: &Receipt, before: &[&Receipt]) -> History {
    let earlier: Vec<EarlierRun> = before
        .iter()
        .rev()
        .take(RUNS_READ as usize)
        .map(|r| EarlierRun {
            state: r.row.state.clone(),
            exit_code: r.row.exit_code,
            output: r.row.output.clone(),
            finished_at: r.row.finished_at,
        })
        .collect();
    History::of(&receipt.row, &earlier)
}

pub struct Pair<'a> {
    pub failed: &'a Receipt,
    pub next: &'a Receipt,
    pub history: History,
    pub follows_at_once: bool,
}

pub fn pairs<'a>(receipts: &'a [Receipt], found: &mut Found) -> Vec<Pair<'a>> {
    let mut by_check: BTreeMap<(&str, &str), Vec<&Receipt>> = BTreeMap::new();
    for receipt in receipts {
        by_check
            .entry((&receipt.row.run_id, &receipt.row.command))
            .or_default()
            .push(receipt);
    }
    let mut out = Vec::new();
    for runs in by_check.into_values() {
        for (at, failed) in runs.iter().copied().enumerate() {
            if failed.row.passed() {
                continue;
            }
            found.count("failed checks");
            if !failed.is_clean() {
                found.count("left out: no trusted exit code");
            } else if by_rules(failed.row.exit_code, &failed.row.output).is_some() {
                found.count("left out: a rule settles it");
            } else if let Some(next) = runs[at + 1..].iter().copied().find(|r| r.is_clean()) {
                let history = history_of(failed, &runs[..at]);
                out.push(Pair {
                    failed,
                    next,
                    history,
                    follows_at_once: runs[at + 1].is_clean(),
                });
            } else {
                found.count("open: never run again");
            }
        }
    }
    out
}

pub(super) fn case(pair: &Pair<'_>, action: Action, incumbent: Option<String>) -> Case {
    let row = &pair.failed.row;
    let state = state(row, &pair.history);
    let decided_at = row.finished_at.unwrap_or(row.started_at);
    Case {
        axis: NEXT_STEP,
        item: format!("receipt:{}", row.id),
        group: fleet_group(&row.run_id),
        session_id: None,
        decided_at,
        known_at: pair.next.row.finished_at.unwrap_or(decided_at),
        features: features(&state),
        target: action.key().to_owned(),
        ask: ask_of(&state, &questions()),
        incumbent,
        event: format!("receipt:{}", pair.next.row.id),
    }
}

pub(super) async fn receipts(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Vec<Receipt>, PersistError> {
    let rows = persist.fleet().finished_checks_since(since).await?;
    Ok(rows
        .into_iter()
        .map(|r| Receipt {
            began_at: r.began_at,
            row: r.into(),
        })
        .collect())
}

pub(super) async fn between(
    persist: &PersistHandle,
    pairs: &[Pair<'_>],
) -> Result<HashMap<i64, Between>, PersistError> {
    let runs: Vec<String> = pairs
        .iter()
        .map(|p| {
            p.failed
                .row
                .run_id
                .split('#')
                .next()
                .unwrap_or_default()
                .to_owned()
        })
        .collect();
    let from: Vec<DateTime<Utc>> = pairs
        .iter()
        .map(|p| p.failed.row.finished_at.unwrap_or(p.failed.row.started_at))
        .collect();
    let to: Vec<DateTime<Utc>> = pairs.iter().map(|p| p.next.began_at).collect();
    let mut out: HashMap<i64, Between> = HashMap::new();
    let id_of = |place: i64| pairs[(place - 1) as usize].failed.row.id;
    for (place, path) in persist.fleet().edits_between(&runs, &from, &to).await? {
        out.entry(id_of(place)).or_default().edited.push(path);
    }
    for (place, command) in persist.fleet().commands_between(&runs, &from, &to).await? {
        out.entry(id_of(place)).or_default().commands.push(command);
    }
    Ok(out)
}

pub(super) async fn answered(
    persist: &PersistHandle,
    pairs: &[Pair<'_>],
) -> Result<HashMap<i64, String>, PersistError> {
    let ids: Vec<i64> = pairs.iter().map(|p| p.failed.row.id).collect();
    let answers = persist.fleet().triage_answers(&ids, QUESTION_SET).await?;
    Ok(answers.into_iter().collect())
}

pub async fn find(persist: &PersistHandle, since: DateTime<Utc>) -> Result<Found, PersistError> {
    let mut found = Found::default();
    let receipts = receipts(persist, since).await?;
    let pairs = pairs(&receipts, &mut found);
    let between = between(persist, &pairs).await?;
    let answered = answered(persist, &pairs).await?;
    let none = Between::default();
    let mut seen = BTreeSet::new();
    for pair in &pairs {
        let id = pair.failed.row.id;
        let changes = between.get(&id).unwrap_or(&none);
        if triage_retry::is_verified(pair, changes) {
            found.count("settled by the verified retry");
            continue;
        }
        match settle(pair.failed, pair.next, changes) {
            Settled::Step(action) if seen.insert(id) => {
                found.settled(case(pair, action, answered.get(&id).cloned()));
            }
            Settled::Step(_) => {}
            Settled::Not(action) => {
                let answer = answered.get(&id).cloned();
                found.rules_out("the same failure came back", case(pair, action, answer));
            }
            Settled::Open(why) => found.count(why),
        }
    }
    Ok(found)
}

#[cfg(test)]
#[path = "triage_tests.rs"]
mod tests;
