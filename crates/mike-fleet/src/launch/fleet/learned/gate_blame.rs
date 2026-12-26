use chrono::{DateTime, Utc};
use serde_json::Value;

use super::composers::stored;
use super::example::{Case, Found, ask_of, fleet_group};
use super::features::{Features, items, says_any, text};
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

pub fn first_bad(state: &Value, runs: &[GateRun]) -> Option<(String, DateTime<Utc>)> {
    let ran = |commit: &str| -> Option<(bool, DateTime<Utc>)> {
        if commit.is_empty() {
            return None;
        }
        let mut here = runs.iter().filter(|run| run.sha.starts_with(commit));
        let first = here.next()?;
        here.all(|run| run.passed == first.passed)
            .then_some((first.passed, first.at))
    };
    let mut before = ran(text(state, "last_green_commit"));
    for candidate in listed(state) {
        let now = ran(text(candidate, "commit"));
        if let (Some((true, green_at)), Some((false, red_at))) = (before, now) {
            return Some((text(candidate, "id").to_owned(), green_at.max(red_at)));
        }
        before = now;
    }
    None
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

pub fn read(rows: &[GateRow]) -> Found {
    let mut found = Found::default();
    for row in rows {
        found.count("gate failures asked about");
        match first_bad(&row.state, &row.runs.0) {
            Some((target, at)) => found.settled(case(row, target, at)),
            None => found.count("open: no gate ran on both sides of one commit"),
        }
    }
    found
}

pub async fn find(persist: &PersistHandle, since: DateTime<Utc>) -> Result<Found, PersistError> {
    Ok(read(&persist.fleet().gates_asked_since(since).await?))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn state() -> Value {
        json!({
            "failing_output_tail": "error: no space left on device",
            "last_green_commit": "aaaaaaaaaa",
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
            Some(("c2".to_owned(), 5))
        );
    }

    #[test]
    fn a_gap_or_a_gate_that_changed_its_mind_names_nobody() {
        let gap = [run("a", true, 1), run("c", false, 3)];
        assert_eq!(first_bad(&state(), &gap), None);
        let flaky = [run("a", true, 1), run("b", false, 2), run("b", true, 3)];
        assert_eq!(first_bad(&state(), &flaky), None);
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
