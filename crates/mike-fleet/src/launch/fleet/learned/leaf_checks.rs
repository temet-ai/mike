use chrono::{DateTime, Utc};
use serde_json::Value;

use super::composers::stored;
use super::example::{Case, Found, ask_of, fleet_group, yes_or_no};
use super::features::text;
use super::leaf;
use super::witness::{commands_alone, ran_exactly};
use crate::launch::fleet::leaves::judge::{CriterionText, ReportFacts};
use crate::launch::fleet::leaves::judge_jev::{QUESTION_SET, criterion_answer, questions_about};
use crate::launch::fleet::leaves::named_check::{Runs, named_commands, runs};
use crate::llm::decisions::point::Asked;
use crate::store::persistence::fleet::judged_reports::{LaterCheck, ReportRow};
use crate::store::persistence::fleet::outcomes::EarlierChecksRow;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const SOURCE: &str = "leaf_named_check_after_v1";
pub const BEFORE: &str = "leaf_named_check_before_v1";
pub const AXIS: &str = "criterion_*";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    FirstAfter,
    NewestBefore,
}

fn settled_by<'a>(command: &str, checks: &'a [LaterCheck], pick: Pick) -> Option<&'a LaterCheck> {
    let witnesses = checks
        .iter()
        .filter(|check| ran_exactly(&check.command, command));
    let order = |check: &&LaterCheck| (check.at, check.receipt);
    match pick {
        Pick::FirstAfter => witnesses.min_by_key(order),
        Pick::NewestBefore => witnesses.max_by_key(order),
    }
}

pub fn met(check: &str, checks: &[LaterCheck], pick: Pick) -> Option<(bool, i64, DateTime<Utc>)> {
    let commands = commands_alone(check);
    let ran: Vec<&LaterCheck> = commands
        .iter()
        .map(|command| settled_by(command, checks, pick))
        .collect::<Option<_>>()?;
    let decisive = ran
        .iter()
        .find(|check| check.exit != 0)
        .or_else(|| ran.iter().max_by_key(|check| check.at))?;
    Some((decisive.exit == 0, decisive.receipt, decisive.at))
}

pub(super) struct Judged {
    pub criteria: Vec<CriterionText>,
    pub report: ReportFacts,
}

pub(super) fn judged(state: &Value) -> Option<Judged> {
    Some(Judged {
        criteria: serde_json::from_value(state.get("criteria")?.clone()).ok()?,
        report: serde_json::from_value(state.get("report")?.clone()).ok()?,
    })
}

fn proofs_are_green(state: &Value) -> bool {
    let proofs = state.get("revision_proofs").and_then(Value::as_array);
    let exercise = text(state, "exercised_command_on_this_commit");
    !["failed", "stale"].contains(&exercise)
        && proofs
            .into_iter()
            .flatten()
            .all(|proof| text(proof, "standing") == "passed")
}

pub fn effective(asked: &Asked, state: &Value, place: usize) -> Option<bool> {
    let judged = judged(state)?;
    let criterion = judged.criteria.get(place.checked_sub(1)?)?;
    let answer = criterion_answer(asked, (place, criterion), &judged.report)?;
    (!answer || proofs_are_green(state)).then_some(answer)
}

fn ask(state: &Value, place: usize) -> Option<Value> {
    let judged = judged(state)?;
    ask_of(
        state,
        &questions_about(place, &judged.criteria, &judged.report),
    )
}

fn incumbent(row: &ReportRow, place: usize) -> Option<String> {
    let answers = row
        .answers
        .as_ref()
        .filter(|_| row.variant == QUESTION_SET)?;
    let judged = judged(&row.state)?;
    let asked = stored(answers);
    questions_about(place, &judged.criteria, &judged.report)
        .keys()
        .all(|question| asked.answers.contains_key(question))
        .then(|| effective(&asked, &row.state, place))
        .flatten()
        .map(yes_or_no)
}

fn is_told_in_the_facts(state: &Value, criterion: &Value) -> bool {
    let exercised = state
        .get("report")
        .map_or("", |report| text(report, "exercised_command"));
    let ran_it = |command: &String| runs(exercised, command) != Runs::No;
    let proofs = state.get("revision_proofs").and_then(Value::as_array);
    let proven = proofs
        .into_iter()
        .flatten()
        .any(|proof| text(proof, "criterion") == text(criterion, "id"));
    proven || named_commands(text(criterion, "check")).iter().any(ran_it)
}

fn receipt_for(
    row: &ReportRow,
    criterion: &Value,
    pick: Pick,
) -> Result<(bool, i64, DateTime<Utc>), &'static str> {
    let check = text(criterion, "check");
    if commands_alone(check).is_empty() {
        return Err("open: the check is prose, or asks for more than its commands");
    }
    if pick == Pick::NewestBefore && is_told_in_the_facts(&row.state, criterion) {
        return Err("left out: the judge was told of the run");
    }
    met(check, &row.later.0, pick).ok_or("open: no run of exactly the named check on that commit")
}

fn read_by(rows: &[ReportRow], pick: Pick) -> Found {
    let mut found = Found::default();
    for row in rows {
        let criteria = row.state.get("criteria").and_then(Value::as_array);
        for (at, criterion) in criteria.into_iter().flatten().enumerate() {
            found.count("criteria judged");
            let (is_met, receipt, ran_at) = match receipt_for(row, criterion, pick) {
                Ok(receipt) => receipt,
                Err(why) => {
                    found.count(why);
                    continue;
                }
            };
            let key = format!("criterion_{}", at + 1);
            let Some(features) = leaf::features(&row.state, &key) else {
                found.count("left out: the facts were not kept");
                continue;
            };
            let incumbent = incumbent(row, at + 1);
            found.settled(Case {
                axis: AXIS,
                item: format!("note:{}/{}", row.note_uuid, text(criterion, "id")),
                group: fleet_group(&row.run_id),
                session_id: None,
                decided_at: row.decided_at,
                known_at: ran_at.max(row.decided_at),
                features,
                target: yes_or_no(is_met),
                ask: ask(&row.state, at + 1),
                incumbent,
                event: format!("receipt:{receipt}"),
            });
        }
    }
    found
}

pub fn read(rows: &[ReportRow]) -> Found {
    read_by(rows, Pick::FirstAfter)
}

pub fn read_before(rows: Vec<EarlierChecksRow>) -> Found {
    let rows: Vec<ReportRow> = rows.into_iter().map(ReportRow::from).collect();
    read_by(&rows, Pick::NewestBefore)
}

pub async fn find(persist: &PersistHandle, since: DateTime<Utc>) -> Result<Found, PersistError> {
    Ok(read(&persist.fleet().judged_reports_since(since).await?))
}

pub async fn find_before(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Found, PersistError> {
    let rows = persist
        .fleet()
        .checks_before_the_verdict_since(since)
        .await?;
    Ok(read_before(rows))
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use sqlx::types::Json;
    use uuid::Uuid;

    use super::*;

    fn at(seconds: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(seconds, 0).unwrap_or_default()
    }

    fn check(receipt: i64, command: &str, exit: i32) -> LaterCheck {
        LaterCheck {
            receipt,
            command: command.into(),
            exit,
            at: at(receipt * 10),
        }
    }

    fn row(later: Vec<LaterCheck>) -> ReportRow {
        ReportRow {
            note_uuid: Uuid::from_u128(1),
            run_id: "run".into(),
            decided_at: at(1),
            variant: QUESTION_SET.into(),
            state: json!({
                "criteria": [
                    {"id": "C1", "text": "it builds", "check": "make build"},
                    {"id": "C2", "text": "it reads well", "check": "A person reads it."},
                ],
                "report": {
                    "commit": "abc", "criteria": ["C1", "C2"], "exercised_command": "make test",
                    "exercised_exit": 0, "exercised_output_ref": "", "tests_changed": [],
                    "unestablished": [],
                },
            }),
            answers: Some(json!({
                "criterion_1": {"type": "noul", "noul": 0.9},
                "runs_check_1": {"type": "noul", "noul": 0.1},
            })),
            later: Json(later),
        }
    }

    #[test]
    fn a_later_run_of_the_named_check_on_the_commit_settles_its_criterion() {
        let found = read(&[row(vec![check(5, "make build", 2)])]);
        assert_eq!(found.cases.len(), 1);
        assert_eq!(found.cases[0].target, "false");
        assert_eq!(found.cases[0].incumbent.as_deref(), Some("true"));
        assert_eq!(found.cases[0].event, "receipt:5");
        assert!(found.cases[0].item.ends_with("/C1"));
    }

    #[test]
    fn the_first_later_run_counts_and_another_command_does_not() {
        let checks = [check(6, "make build", 1), check(5, "make build", 0)];
        assert_eq!(
            met("make build", &checks, Pick::FirstAfter).map(|(ok, id, _)| (ok, id)),
            Some((true, 5))
        );
        assert_eq!(
            met("make build", &[check(5, "make lint", 0)], Pick::FirstAfter),
            None
        );
        assert_eq!(met("A person reads it.", &checks, Pick::FirstAfter), None);
    }

    fn before(checks: Vec<LaterCheck>) -> EarlierChecksRow {
        let judged = row(Vec::new());
        EarlierChecksRow {
            note_uuid: judged.note_uuid,
            run_id: judged.run_id,
            decided_at: at(1000),
            variant: judged.variant,
            state: judged.state,
            answers: judged.answers,
            later: Json(checks),
        }
    }

    #[test]
    fn the_newest_run_before_the_verdict_settles_what_the_judge_was_not_told() {
        let runs = vec![check(5, "make build", 1), check(6, "make build", 0)];
        let found = read_before(vec![before(runs)]);
        assert_eq!(found.cases.len(), 1);
        assert_eq!(found.cases[0].target, "true");
        assert_eq!(found.cases[0].event, "receipt:6");
        assert_eq!(found.cases[0].known_at, at(1000));
    }

    #[test]
    fn a_run_the_judge_was_told_of_is_left_out() {
        let mut exercised = before(vec![check(5, "make build", 0)]);
        exercised.state["report"]["exercised_command"] = json!("make build");
        let mut proven = before(vec![check(5, "make build", 0)]);
        proven.state["revision_proofs"] = json!([{"criterion": "C1", "standing": "passed"}]);
        assert!(read_before(vec![exercised, proven]).cases.is_empty());
    }

    #[test]
    fn a_told_criterion_stays_out_when_another_names_the_same_command() {
        let mut shared = before(vec![check(5, "make build", 0)]);
        shared.state["criteria"][1]["check"] = json!("make build");
        shared.state["revision_proofs"] = json!([{"criterion": "C1", "standing": "passed"}]);
        let found = read_before(vec![shared]);
        assert_eq!(found.cases.len(), 1);
        assert!(found.cases[0].item.ends_with("/C2"));
        assert_eq!(found.funnel["left out: the judge was told of the run"], 1);
    }

    #[test]
    fn a_wrapped_or_narrowed_command_settles_no_criterion() {
        for ran in ["echo make build", "false && make build", "make build one"] {
            let after = read(&[row(vec![check(5, ran, 1)])]);
            let earlier = read_before(vec![before(vec![check(5, ran, 0)])]);
            assert!(after.cases.is_empty() && earlier.cases.is_empty(), "{ran}");
        }
    }

    #[test]
    fn every_named_command_has_to_have_run() {
        let both = "`make build` and `make lint` pass";
        assert_eq!(
            met(both, &[check(5, "make build", 0)], Pick::FirstAfter),
            None
        );
        let one_red = [check(5, "make build", 0), check(6, "make lint", 1)];
        assert_eq!(
            met(both, &one_red, Pick::FirstAfter).map(|(ok, id, _)| (ok, id)),
            Some((false, 6))
        );
    }

    #[test]
    fn an_answer_the_judge_would_hand_on_is_no_incumbent_and_only_its_criterion_is_asked() {
        let mut unsure = row(vec![check(5, "make build", 0)]);
        unsure.answers = Some(json!({"criterion_1": {"type": "noul", "noul": 0.5}}));
        let found = read(&[unsure]);
        assert_eq!(found.cases[0].incumbent, None);
        let ask = found.cases[0].ask.clone().unwrap_or_default();
        assert!(ask["questions"].get("criterion_1").is_some());
        assert!(ask["questions"].get("criterion_2").is_none());
    }

    #[test]
    fn a_pass_does_not_count_over_a_proof_that_is_not_green() {
        let mut stale = row(vec![check(5, "make build", 0)]);
        stale.state["revision_proofs"] = json!([{"criterion": "C1", "standing": "stale"}]);
        assert_eq!(read(&[stale]).cases[0].incumbent, None);
    }

    #[test]
    fn a_call_that_held_only_some_of_the_questions_of_a_criterion_gives_no_incumbent() {
        let mut split = row(vec![check(5, "make build", 0)]);
        split.answers = Some(json!({"criterion_1": {"type": "noul", "noul": 0.1}}));
        assert_eq!(read(&[split]).cases[0].incumbent, None);
    }
}
