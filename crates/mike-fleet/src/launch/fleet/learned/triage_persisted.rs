use std::path::Path;

use chrono::{DateTime, Utc};

use super::example::Found;
use super::triage::{self, Between, Pair, Settled, answered, between, case, pairs, receipts};
use crate::launch::fleet::decisions::failure_text::{cleaned, first_error};
use crate::launch::fleet::decisions::triage_rules::Action;
use crate::launch::fleet::hunks::words;
use crate::store::persistence::{PersistError, PersistHandle};

pub const SOURCE: &str = "fleet_failure_persisted_v1";
const SAME_FAILURE_ELSEWHERE: usize = 2;

fn is_code(path: &str) -> bool {
    let extension = Path::new(path).extension().and_then(|kind| kind.to_str());
    !matches!(extension, Some("md" | "txt"))
}

fn a_rerun_had_not_cured_it(pair: &Pair<'_>) -> bool {
    let history = &pair.history;
    history.last_passed == Some(false)
        && (history.same_failure_on_these_files > 0
            || history.same_failure_on_other_files >= SAME_FAILURE_ELSEWHERE)
}

pub fn settle(pair: &Pair<'_>, between: &Between) -> Result<Action, &'static str> {
    if !matches!(
        triage::settle(pair.failed, pair.next, between),
        Settled::Open(_)
    ) {
        return Err("settled by the first rerun");
    }
    if !pair.next.row.passed() {
        return Err("open: the next run failed too");
    }
    if !a_rerun_had_not_cured_it(pair) {
        return Err("open: the failure was not seen often enough to rule out chance");
    }
    let output = cleaned(&pair.failed.row.output);
    let error = words(first_error(&output).unwrap_or_default());
    let machine = triage::machine_changes(&between.commands, &error);
    let is_same_tree = pair.failed.row.state == pair.next.row.state && between.edited.is_empty();
    let edited_code = between.edited.iter().any(|path| is_code(path));
    match (is_same_tree, machine.is_empty()) {
        (true, false) if pair.history.same_failure_on_these_files > 0 => Ok(Action::FixEnvironment),
        (false, true) if edited_code => Ok(Action::FixCode),
        _ => Err("open: not one kind of change alone stands before the pass"),
    }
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
        match settle(pair, changes.get(&id).unwrap_or(&none)) {
            Ok(action) => found.settled(case(pair, action, answers.get(&id).cloned())),
            Err(why) => found.count(why),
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

    const REFUSED: &str = "error: artifacts folder: No such file or directory";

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
                output: if exit == 0 { "" } else { REFUSED }.into(),
                askers: Vec::new(),
                told: Vec::new(),
            },
            began_at,
        }
    }

    fn last_settled(
        receipts: &[Receipt],
        edited: &[&str],
        commands: &[&str],
    ) -> Result<Action, &'static str> {
        let paired = pairs(receipts, &mut Found::default());
        let owned = |all: &[&str]| all.iter().map(|one| (*one).to_owned()).collect();
        let between = Between {
            edited: owned(edited),
            commands: owned(commands),
        };
        settle(paired.last().ok_or("no pair")?, &between)
    }

    #[test]
    fn a_failure_that_came_twice_and_went_with_an_edit_was_in_the_code() {
        let twice = [receipt(1, "a", 1), receipt(2, "a", 1), receipt(3, "b", 0)];
        assert_eq!(
            last_settled(&twice, &["src/queue.rs"], &[]),
            Ok(Action::FixCode)
        );
        assert!(last_settled(&twice, &["docs/guide.md"], &[]).is_err());
        assert!(last_settled(&twice, &["src/queue.rs"], &["docker compose up"]).is_err());
    }

    #[test]
    fn a_failure_that_came_twice_and_went_with_the_machine_was_the_environment() {
        let twice = [receipt(1, "a", 1), receipt(2, "a", 1), receipt(3, "a", 0)];
        assert_eq!(
            last_settled(&twice, &[], &["docker compose up"]),
            Ok(Action::FixEnvironment)
        );
    }

    #[test]
    fn a_failure_seen_once_proves_nothing_here() {
        let once = [receipt(1, "a", 1), receipt(2, "b", 0)];
        assert!(last_settled(&once, &["src/queue.rs"], &[]).is_err());
        let once_elsewhere = [receipt(1, "a", 1), receipt(2, "b", 1), receipt(3, "c", 0)];
        assert!(last_settled(&once_elsewhere, &["src/queue.rs"], &[]).is_err());
    }
}
