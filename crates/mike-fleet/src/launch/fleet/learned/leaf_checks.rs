use chrono::{DateTime, Utc};
use serde_json::Value;

use super::composers::stored;
use super::example::{Case, Found, ask_of, fleet_group, yes_or_no};
use super::features::text;
use super::leaf;
use crate::launch::fleet::leaves::judge::{CriterionText, ReportFacts};
use crate::launch::fleet::leaves::judge_jev::{QUESTION_SET, criterion_answer, questions_about};
use crate::launch::fleet::leaves::named_check::{Runs, named_commands, runs};
use crate::llm::decisions::point::Asked;
use crate::store::persistence::fleet::judged_reports::{LaterCheck, ReportRow};
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const SOURCE: &str = "leaf_named_check_after_v1";
pub const AXIS: &str = "criterion_*";

fn settled_by<'a>(command: &str, checks: &'a [LaterCheck]) -> Option<&'a LaterCheck> {
    checks
        .iter()
        .filter(|check| matches!(runs(&check.command, command), Runs::Exactly | Runs::Within))
        .min_by_key(|check| (check.at, check.receipt))
}

pub fn met(check: &str, checks: &[LaterCheck]) -> Option<(bool, i64, DateTime<Utc>)> {
    let commands = named_commands(check);
    let ran: Vec<&LaterCheck> = commands
        .iter()
        .map(|command| settled_by(command, checks))
        .collect::<Option<_>>()?;
    let decisive = ran
        .iter()
        .find(|check| check.exit != 0)
        .or_else(|| ran.iter().max_by_key(|check| check.at))?;
    Some((decisive.exit == 0, decisive.receipt, decisive.at))
}

struct Judged {
    criteria: Vec<CriterionText>,
    report: ReportFacts,
}

fn judged(state: &Value) -> Option<Judged> {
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

pub fn read(rows: &[ReportRow]) -> Found {
    let mut found = Found::default();
    for row in rows {
        let criteria = row.state.get("criteria").and_then(Value::as_array);
        for (at, criterion) in criteria.into_iter().flatten().enumerate() {
            found.count("criteria judged");
            let check = text(criterion, "check");
            if named_commands(check).is_empty() {
                found.count("open: the check is prose");
                continue;
            }
            let Some((is_met, receipt, known_at)) = met(check, &row.later.0) else {
                found.count("open: the named check did not run again on that commit");
                continue;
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
                known_at,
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

pub async fn find(persist: &PersistHandle, since: DateTime<Utc>) -> Result<Found, PersistError> {
    Ok(read(&persist.fleet().judged_reports_since(since).await?))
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
            met("make build", &checks).map(|(ok, id, _)| (ok, id)),
            Some((true, 5))
        );
        assert_eq!(met("make build", &[check(5, "make lint", 0)]), None);
        assert_eq!(met("A person reads it.", &checks), None);
    }

    #[test]
    fn every_named_command_has_to_have_run() {
        let both = "`make build` and `make lint` pass";
        assert_eq!(met(both, &[check(5, "make build", 0)]), None);
        let one_red = [check(5, "make build", 0), check(6, "make lint", 1)];
        assert_eq!(
            met(both, &one_red).map(|(ok, id, _)| (ok, id)),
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
