use chrono::{DateTime, Utc};
use serde_json::json;

use super::composers::stored;
use super::example::{Case, Found, fleet_group};
use super::solver::features;
use super::witness::{commands_alone, ran_exactly};
use crate::launch::fleet::leaves::solver_jev::{ACTION, QUESTION_SET, reached};
use crate::store::persistence::fleet::outcomes::{CheckOnState, CheckedRemedyRow};
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const SOURCE: &str = "fleet_remedy_verified_v1";

fn runs_of<'a>(
    command: &'a str,
    checks: &'a [CheckOnState],
) -> impl DoubleEndedIterator<Item = &'a CheckOnState> {
    checks
        .iter()
        .filter(move |check| ran_exactly(&check.command, command))
}

fn last_red<'a>(commands: &'a [String], row: &'a CheckedRemedyRow) -> Option<&'a CheckOnState> {
    commands
        .iter()
        .filter_map(|command| {
            runs_of(command, &row.checks.0).rfind(|check| check.at <= row.decided_at)
        })
        .filter(|check| check.exit != 0)
        .max_by_key(|check| check.at)
}

fn all_green<'a>(
    commands: &'a [String],
    checks: &'a [CheckOnState],
    done_at: DateTime<Utc>,
) -> Option<&'a CheckOnState> {
    let first_after = |command: &'a String| {
        runs_of(command, checks)
            .find(|check| check.at > done_at)
            .filter(|check| check.exit == 0)
    };
    let green: Vec<&CheckOnState> = commands.iter().map(first_after).collect::<Option<_>>()?;
    green.into_iter().max_by_key(|check| check.at)
}

fn was_the_only_change(row: &CheckedRemedyRow, red: &CheckOnState, green: &CheckOnState) -> bool {
    let mut landed = row
        .landed
        .0
        .iter()
        .filter(|commit| commit.at > red.at && commit.at <= green.at)
        .peekable();
    let something_landed = landed.peek().is_some();
    match row.decision.as_str() {
        "rerun_targeted" => !something_landed && red.state == green.state,
        "patch_definition" => something_landed && landed.all(|commit| commit.by_the_task),
        "new_task" => something_landed && landed.all(|commit| !commit.by_the_task),
        _ => false,
    }
}

pub fn recovered(row: &CheckedRemedyRow) -> Result<(i64, DateTime<Utc>), &'static str> {
    let done_at = row
        .done_at
        .ok_or("open: nothing shows the remedy was done")?;
    if row.came_back {
        return Err("open: the problem came back");
    }
    if row.other_remedies > 0 {
        return Err("open: more than one remedy was decided");
    }
    let commands = commands_alone(&row.named);
    let red = last_red(&commands, row).ok_or("open: the named check was not red before")?;
    let green =
        all_green(&commands, &row.checks.0, done_at).ok_or("open: the named check is not green")?;
    if was_the_only_change(row, red, green) {
        Ok((green.receipt, green.at))
    } else {
        Err("open: something else changed before the check went green")
    }
}

fn case(row: &CheckedRemedyRow, (receipt, known_at): (i64, DateTime<Utc>)) -> Case {
    let is_todays = row.variant.as_deref() == Some(QUESTION_SET);
    let answers = row.answers.as_ref().filter(|_| is_todays);
    let state = row.state.clone().unwrap_or_else(|| json!({}));
    Case {
        axis: ACTION,
        item: format!("problem:{}", row.problem_id),
        group: fleet_group(&row.run_id),
        session_id: None,
        decided_at: row.decided_at,
        known_at,
        features: features(&state),
        target: row.decision.clone(),
        incumbent: answers
            .and_then(|answers| reached(&stored(answers)))
            .map(str::to_owned),
        ask: None,
        event: format!("receipt:{receipt}"),
    }
}

pub fn read(rows: &[CheckedRemedyRow]) -> Found {
    let mut found = Found::default();
    for row in rows {
        found.count("problems decided about a criterion with a check");
        match recovered(row) {
            Ok(_) if row.state.is_none() => found.count("left out: the facts were not kept"),
            Ok(green) => found.settled(case(row, green)),
            Err(why) => found.count(why),
        }
    }
    found
}

pub async fn find(persist: &PersistHandle, since: DateTime<Utc>) -> Result<Found, PersistError> {
    Ok(read(
        &persist.fleet().remedies_of_a_check_since(since).await?,
    ))
}

#[cfg(test)]
mod tests {
    use sqlx::types::Json;

    use super::*;
    use crate::store::persistence::fleet::outcomes::LandedInRun;

    fn at(seconds: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(seconds, 0).unwrap_or_default()
    }

    fn check(receipt: i64, exit: i32, seconds: i64, state: &str) -> CheckOnState {
        CheckOnState {
            receipt,
            command: "make check".into(),
            exit,
            at: at(seconds),
            state: state.into(),
        }
    }

    fn landed(by_the_task: bool) -> Vec<LandedInRun> {
        vec![LandedInRun {
            at: at(300),
            by_the_task,
        }]
    }

    fn fixed_by(decision: &str, commits: Vec<LandedInRun>) -> CheckedRemedyRow {
        CheckedRemedyRow {
            event_id: 1,
            run_id: "run".into(),
            decided_at: at(200),
            problem_id: "p-1".into(),
            decision: decision.into(),
            named: "make check".into(),
            other_remedies: 0,
            done_at: Some(at(250)),
            came_back: false,
            landed: Json(commits),
            checks: Json(vec![check(4, 1, 100, "a"), check(5, 0, 400, "b")]),
            state: Some(json!({"trigger": "criterion_failed_thrice"})),
            variant: None,
            answers: None,
        }
    }

    #[test]
    fn a_red_check_that_went_green_after_one_remedy_names_that_remedy() {
        let rows = [
            fixed_by("new_task", landed(false)),
            fixed_by("patch_definition", landed(true)),
        ];
        let found = read(&rows);
        let targets: Vec<&str> = found.cases.iter().map(|c| c.target.as_str()).collect();
        assert_eq!(targets, ["new_task", "patch_definition"]);
        assert_eq!(found.cases[0].event, "receipt:5");
        assert_eq!(found.cases[0].known_at, at(400));
    }

    #[test]
    fn a_rerun_recovers_only_on_the_same_files() {
        let mut rerun = fixed_by("rerun_targeted", Vec::new());
        assert!(recovered(&rerun).is_err());
        rerun.checks.0[1].state = "a".into();
        assert_eq!(recovered(&rerun), Ok((5, at(400))));
    }

    #[test]
    fn a_recommendation_alone_or_a_shared_recovery_teaches_nothing() {
        let good = || fixed_by("new_task", landed(false));
        let undone = CheckedRemedyRow {
            done_at: None,
            ..good()
        };
        let returned = CheckedRemedyRow {
            came_back: true,
            ..good()
        };
        let two = CheckedRemedyRow {
            other_remedies: 1,
            ..good()
        };
        let mut never_red = good();
        never_red.checks.0.remove(0);
        let mut still_red = good();
        still_red.checks.0[1].exit = 1;
        let others_too = fixed_by("new_task", [landed(false), landed(true)].concat());
        let prose = CheckedRemedyRow {
            named: "A person reads it.".into(),
            ..good()
        };
        let handed_on = fixed_by("escalate", landed(false));
        let instructed = fixed_by("instruct_seats", landed(true));
        let all = [
            undone, returned, two, never_red, still_red, others_too, prose, handed_on, instructed,
        ];
        assert!(read(&all).cases.is_empty());
    }
}
