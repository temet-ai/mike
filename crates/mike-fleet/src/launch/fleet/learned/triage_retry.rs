use chrono::{DateTime, Utc};

use super::example::Found;
use super::triage::{Between, Pair, answered, between, case, pairs, receipts};
use super::witness::ran_exactly;
use crate::launch::fleet::decisions::triage_rules::Action;
use crate::store::persistence::{PersistError, PersistHandle};

pub const SOURCE: &str = "fleet_retry_verified_v1";
const COMMAND_READ: usize = 2_000;
const READERS: [&str; 14] = [
    "cat", "cd", "echo", "grep", "head", "jq", "ls", "pwd", "rg", "sleep", "stat", "tail", "true",
    "wc",
];
const GIT_READERS: [&str; 6] = ["blame", "diff", "log", "rev-parse", "show", "status"];

fn step_only_reads(step: &str) -> bool {
    let words: Vec<&str> = step.split_whitespace().collect();
    match words[..] {
        [] => true,
        ["git", verb, ..] => GIT_READERS.contains(&verb) && !step.contains("--output"),
        ["sed", "-n", lines, ref files @ ..] => {
            lines.chars().all(|c| "0123456789,p'\"".contains(c))
                && !files.iter().any(|word| word.starts_with('-'))
        }
        [program, ..] => READERS.contains(&program),
    }
}

fn only_reads(command: &str) -> bool {
    let command = command.replace("2>&1", "").replace("2>/dev/null", "");
    let is_whole = command.chars().count() < COMMAND_READ;
    let is_plain = !command.contains(['>', '<', '`', '$', '(']);
    is_whole && is_plain && command.split(['\n', ';', '|', '&']).all(step_only_reads)
}

pub fn is_verified(pair: &Pair<'_>, between: &Between) -> bool {
    let (failed, next) = (&pair.failed.row, &pair.next.row);
    let stood_still = |state: &str, after: Option<&String>| after.is_some_and(|it| it == state);
    let is_same_check = failed.run_id == next.run_id && ran_exactly(&next.command, &failed.command);
    let is_same_tree = failed.state == next.state
        && stood_still(&failed.state, failed.state_after.as_ref())
        && stood_still(&next.state, next.state_after.as_ref())
        && between.edited.is_empty();
    pair.follows_at_once
        && is_same_check
        && is_same_tree
        && next.exit_code == Some(0)
        && between.commands.iter().all(|command| only_reads(command))
}

pub async fn find(persist: &PersistHandle, since: DateTime<Utc>) -> Result<Found, PersistError> {
    let mut found = Found::default();
    let receipts = receipts(persist, since).await?;
    let pairs = pairs(&receipts, &mut found);
    let changes = between(persist, &pairs).await?;
    let answers = answered(persist, &pairs).await?;
    let none = Between::default();
    for pair in &pairs {
        let id = pair.failed.row.id;
        if is_verified(pair, changes.get(&id).unwrap_or(&none)) {
            found.settled(case(pair, Action::Retry, answers.get(&id).cloned()));
        } else {
            found.count("open: not an unchanged retry that passed");
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use chrono::Duration;

    use super::super::triage::Receipt;
    use super::*;
    use crate::store::persistence::fleet::TreeCheckRow;

    fn receipt(id: i64, state: &str, exit: i32) -> Receipt {
        let began_at = DateTime::UNIX_EPOCH + Duration::seconds(id * 100);
        Receipt {
            row: TreeCheckRow {
                id,
                run_id: "run".into(),
                state: state.into(),
                state_after: Some(state.into()),
                command: "make check".into(),
                started_at: began_at,
                finished_at: Some(began_at + Duration::seconds(10)),
                exit_code: Some(exit),
                output: if exit == 0 {
                    ""
                } else {
                    "FAIL app reads_commas"
                }
                .into(),
                askers: Vec::new(),
                told: Vec::new(),
            },
            began_at,
        }
    }

    fn verified(receipts: &[Receipt], edited: &[&str], commands: &[&str]) -> bool {
        let owned = |all: &[&str]| all.iter().map(|one| (*one).to_owned()).collect();
        let between = Between {
            edited: owned(edited),
            commands: owned(commands),
        };
        let paired = pairs(receipts, &mut Found::default());
        paired
            .first()
            .is_some_and(|pair| is_verified(pair, &between))
    }

    #[test]
    fn a_retry_that_passed_with_nothing_changed_is_verified() {
        let retried = [receipt(1, "a", 1), receipt(2, "a", 0)];
        assert!(verified(&retried, &[], &[]));
        let looked = [
            "git status && git diff | head -40",
            "sed -n 1,20p a.rs; rg -n x src",
        ];
        assert!(verified(&retried, &[], &looked));
    }

    #[test]
    fn a_retry_that_failed_on_anything_is_no_verified_retry() {
        let mut other = [receipt(1, "a", 1), receipt(2, "a", 1)];
        assert!(!verified(&other, &[], &[]));
        for one in &mut other {
            one.row.command = "nextest run --no-fail-fast".into();
        }
        other[1].row.output = "FAIL app writes_commas".into();
        assert!(!verified(&other, &[], &[]));
    }

    #[test]
    fn any_change_of_the_files_or_the_machine_leaves_the_retry_unverified() {
        let retried = [receipt(1, "a", 1), receipt(2, "a", 0)];
        assert!(!verified(&retried, &["src/a.rs"], &[]));
        for command in [
            "mkdir -p /tmp/scratch",
            "docker compose up -d",
            "cargo build",
            "python3 fix.py",
            "echo x > config.toml",
            "cat $(make path)",
            "git stash",
            "sed -n -i 1p a.rs",
            "sed -n 1w a.rs",
            "git diff & ./start.sh",
        ] {
            assert!(!verified(&retried, &[], &[command]), "{command}");
        }
        let long = format!("cat {}", "a".repeat(COMMAND_READ));
        assert!(!verified(&retried, &[], &[long.as_str()]));
        let elsewhere = [receipt(1, "a", 1), receipt(2, "b", 0)];
        assert!(!verified(&elsewhere, &[], &[]));
    }

    #[test]
    fn a_run_in_between_a_moved_tree_or_a_hidden_exit_leaves_the_retry_unverified() {
        let mut moved = receipt(2, "a", 1);
        moved.row.state_after = Some("b".into());
        let between = [receipt(1, "a", 1), moved, receipt(3, "a", 0)];
        assert!(!verified(&between, &[], &[]));
        let mut unread = [receipt(1, "a", 1), receipt(2, "a", 0)];
        unread[1].row.state_after = None;
        assert!(!verified(&unread, &[], &[]));
        let mut hidden = [receipt(1, "a", 1), receipt(2, "a", 0)];
        for one in &mut hidden {
            one.row.command = "make check | tail -5".into();
        }
        assert!(!verified(&hidden, &[], &[]));
    }
}
