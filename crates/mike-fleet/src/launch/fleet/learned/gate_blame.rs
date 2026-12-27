use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use serde_json::Value;

use super::composers::stored;
use super::example::{Case, Found, ask_of, fleet_group};
use super::features::{Features, items, says_any, text};
use crate::launch::fleet::decisions::failure_text::{cleaned, signature};
use crate::launch::fleet::gate_blame_jev::{NOBODYS, QUESTION_SET, WHOSE, answer_key};
use crate::store::persistence::fleet::learned::{GateRow, GateRun};
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const SOURCE: &str = "gate_first_bad_revision_v1";

const MACHINE: [&str; 7] = [
    "no space left",
    "timed out",
    "connection refused",
    "command not found",
    "lock",
    "killed",
    "out of memory",
];

pub fn listed(state: &Value) -> &[Value] {
    state
        .get("commits_oldest_first")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

pub fn features(state: &Value) -> Features {
    let output = text(state, "failing_output_tail");
    let candidates = listed(state);
    let named = candidates
        .iter()
        .filter(|c| !text(c, "name_match").is_empty())
        .count();
    let mut all = Features::default();
    for (at, candidate) in candidates.iter().enumerate() {
        let why = text(candidate, "name_match");
        let mine = Features::default()
            .flag("is_a_commit", true)
            .flag("defines_a_name", why.starts_with("defines"))
            .flag("adds_the_only_name", why.starts_with("is the only"))
            .flag("changes_the_line", why.starts_with("changes"))
            .flag("touches_the_file", why.starts_with("touches"))
            .count("shared", items(candidate, "names_shared_with_the_output"))
            .count("files", items(candidate, "files"))
            .count("commits_after", candidates.len() - at - 1);
        all = all.of_option(text(candidate, "id"), mine);
    }
    let left = state
        .get("commits_of_this_run_not_listed")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let others = state
        .get("commits_by_others_in_between")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    for (key, _) in NOBODYS {
        let mine = Features::default()
            .flag("is_a_commit", false)
            .flag("no_name_matches", named == 0)
            .flag(
                "machine_and_says_so",
                key == "machine" && says_any(output, &MACHINE),
            )
            .count(
                "commits_not_listed",
                if key == "older" {
                    (left + others) as usize
                } else {
                    0
                },
            );
        all = all.of_option(key, mine);
    }
    all
}

fn every_commit_is_listed(state: &Value) -> bool {
    [
        "commits_of_this_run_not_listed",
        "commits_by_others_in_between",
    ]
    .iter()
    .all(|key| state.get(key).and_then(Value::as_u64) == Some(0))
}

pub fn first_bad(state: &Value, runs: &[GateRun]) -> Result<(String, DateTime<Utc>), &'static str> {
    if !every_commit_is_listed(state) {
        return Err("open: a commit of the range is not listed");
    }
    let ran = |commit: &str| -> Option<(bool, DateTime<Utc>)> {
        if commit.is_empty() {
            return None;
        }
        let mut here = runs.iter().filter(|run| run.sha.starts_with(commit));
        let first = here.next()?;
        here.all(|run| run.passed == first.passed)
            .then_some((first.passed, first.at))
    };
    let was_green = |commit: &str| {
        let mut here = runs.iter().filter(|run| run.sha.starts_with(commit));
        here.any(|run| run.passed)
    };
    let mut before = ran(text(state, "last_green_commit"));
    let mut culprit = None;
    for candidate in listed(state) {
        let commit = text(candidate, "commit");
        let now = ran(commit);
        if let (Some((true, green_at)), Some((false, red_at))) = (before, now) {
            culprit = Some((text(candidate, "id").to_owned(), green_at.max(red_at)));
        } else if was_green(commit) {
            culprit = None;
        }
        before = now;
    }
    culprit.ok_or("open: no gate ran on both sides of the commit that broke it")
}

fn case(row: &GateRow, target: String, known_at: DateTime<Utc>) -> Case {
    Case {
        axis: WHOSE,
        item: format!("gate:{}", row.failed_sha),
        group: fleet_group(&row.run_id),
        session_id: None,
        decided_at: row.decided_at,
        known_at,
        features: features(&row.state),
        target,
        incumbent: row
            .answers
            .as_ref()
            .filter(|_| row.variant == QUESTION_SET)
            .and_then(|answers| answer_key(&stored(answers), listed(&row.state).len())),
        ask: ask_of(&row.state, &row.questions),
        event: format!("gate:{}", row.failed_sha),
    }
}

pub type Failures = BTreeMap<String, Vec<String>>;

fn signatures(failures: &Failures, commit: &str) -> BTreeSet<String> {
    failures
        .iter()
        .filter(|(sha, _)| sha.starts_with(commit))
        .flat_map(|(_, outputs)| outputs)
        .map(|output| signature(&cleaned(output)))
        .collect()
}

fn broke_the_same_way(row: &GateRow, id: &str, failures: &Failures) -> bool {
    let culprit = listed(&row.state).iter().find(|one| text(one, "id") == id);
    let commit = culprit.map_or("", |one| text(one, "commit"));
    if commit.is_empty() {
        return false;
    }
    if row.failed_sha.starts_with(commit) {
        return true;
    }
    let there = signatures(failures, commit);
    there.len() == 1 && !there.contains("") && there == signatures(failures, &row.failed_sha)
}

pub fn read(rows: &[GateRow], failures: &Failures) -> Found {
    let mut found = Found::default();
    for row in rows {
        found.count("gate failures asked about");
        match first_bad(&row.state, &row.runs.0) {
            Ok((target, _)) if !broke_the_same_way(row, &target, failures) => {
                found.count("open: nothing shows that the gate first broke the same way");
            }
            Ok((target, at)) => found.settled(case(row, target, at)),
            Err(why) => found.count(why),
        }
    }
    found
}

pub async fn find(persist: &PersistHandle, since: DateTime<Utc>) -> Result<Found, PersistError> {
    let rows = persist.fleet().gates_asked_since(since).await?;
    let red = rows.iter().flat_map(|row| {
        let runs = row.runs.0.iter().filter(|run| !run.passed);
        runs.map(|run| run.sha.clone())
            .chain([row.failed_sha.clone()])
    });
    let shas: BTreeSet<String> = red.collect();
    let shas: Vec<String> = shas.into_iter().collect();
    let mut failures = Failures::new();
    for (sha, output) in persist.fleet().gate_failures_of(&shas).await? {
        failures.entry(sha).or_default().push(output);
    }
    Ok(read(&rows, &failures))
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use sqlx::types::Json;

    use super::*;

    fn state() -> Value {
        json!({
            "failing_output_tail": "error: no space left on device",
            "last_green_commit": "aaaaaaaaaa",
            "commits_of_this_run_not_listed": 0,
            "commits_by_others_in_between": 0,
            "commits_oldest_first": [
                {"id": "c1", "commit": "bbbbbbbbbb", "files": ["a.rs"], "name_match": null},
                {"id": "c2", "commit": "cccccccccc", "files": ["b.rs"], "name_match": "defines `x`, which"},
            ],
        })
    }

    fn run(sha: &str, passed: bool, at: i64) -> GateRun {
        GateRun {
            sha: sha.repeat(40),
            passed,
            at: DateTime::from_timestamp(at, 0).unwrap_or_default(),
        }
    }

    #[test]
    fn the_first_red_commit_after_a_green_one_is_the_culprit() {
        let runs = [run("a", true, 1), run("b", true, 5), run("c", false, 3)];
        let found = first_bad(&state(), &runs);
        assert_eq!(
            found.map(|(id, at)| (id, at.timestamp())),
            Ok(("c2".to_owned(), 5))
        );
    }

    #[test]
    fn a_gap_or_a_gate_that_changed_its_mind_names_nobody() {
        let gap = [run("a", true, 1), run("c", false, 3)];
        assert!(first_bad(&state(), &gap).is_err());
        let flaky = [run("a", true, 1), run("b", false, 2), run("b", true, 3)];
        assert!(first_bad(&state(), &flaky).is_err());
    }

    #[test]
    fn a_commit_left_out_of_the_range_names_nobody() {
        let runs = [run("a", true, 1), run("b", true, 5), run("c", false, 3)];
        for key in [
            "commits_of_this_run_not_listed",
            "commits_by_others_in_between",
        ] {
            let mut short = state();
            short[key] = json!(1);
            assert!(first_bad(&short, &runs).is_err(), "{key}");
            short[key] = Value::Null;
            assert!(first_bad(&short, &runs).is_err(), "{key}");
        }
    }

    #[test]
    fn a_gate_that_was_green_again_clears_the_commit_before_it() {
        let mut longer = state();
        let last = json!({"id": "c3", "commit": "dddddddddd", "files": [], "name_match": null});
        if let Some(commits) = longer["commits_oldest_first"].as_array_mut() {
            commits.push(last);
        }
        let mut runs = vec![run("a", true, 1), run("b", false, 2), run("c", true, 3)];
        assert!(first_bad(&longer, &runs).is_err());
        runs.push(run("d", false, 4));
        assert_eq!(
            first_bad(&longer, &runs).map(|(id, _)| id),
            Ok("c3".to_owned())
        );
        runs.push(run("c", false, 5));
        assert!(first_bad(&longer, &runs).is_err());
    }

    #[test]
    fn a_commit_is_named_only_when_the_gate_first_broke_the_same_way() {
        let row = GateRow {
            failed_sha: "c".repeat(40),
            decided_at: DateTime::UNIX_EPOCH,
            state: state(),
            variant: QUESTION_SET.into(),
            questions: json!({}),
            answers: None,
            run_id: "run".into(),
            runs: Json(vec![
                run("a", true, 1),
                run("b", false, 2),
                run("c", false, 3),
            ]),
        };
        let targets = |there: &[&str], here: &str| -> Vec<String> {
            let owned = |all: &[&str]| all.iter().map(|one| (*one).to_owned()).collect();
            let failures = Failures::from([
                ("b".repeat(40), owned(there)),
                ("c".repeat(40), owned(&[here])),
            ]);
            let cases = read(std::slice::from_ref(&row), &failures).cases;
            cases.into_iter().map(|case| case.target).collect()
        };
        let commas = "FAIL app parser::reads_commas";
        let export = "FAIL app writer::writes_export";
        assert_eq!(targets(&[commas], commas), ["c1"]);
        assert!(targets(&[export], commas).is_empty());
        assert!(targets(&[commas, export], commas).is_empty());
        assert!(targets(&[], commas).is_empty());
        let failed_here = GateRow {
            runs: Json(vec![run("b", true, 2), run("c", false, 3)]),
            ..row.clone()
        };
        let alone = read(&[failed_here], &Failures::new()).cases;
        assert_eq!(alone[0].target, "c2");
    }

    #[test]
    fn every_option_has_its_own_features() {
        let features = features(&state());
        assert_eq!(features.get("opt/c2/defines_a_name"), Some(1.0));
        assert_eq!(features.get("opt/c1/defines_a_name"), Some(0.0));
        assert_eq!(features.get("opt/machine/machine_and_says_so"), Some(1.0));
        assert_eq!(features.get("opt/none/machine_and_says_so"), Some(0.0));
    }
}
