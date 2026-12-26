use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::example::{Case, Found, fleet_group};
use super::features::{Features, all_text, items, says_any, text};
use crate::launch::fleet::leaves::solver_jev::{ACTION, NEEDS_AUTHORITY};
use crate::launch::fleet::problems::DecisionKind;
use crate::store::persistence::fleet::learned::RemedyRow;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const SOURCE: &str = "fleet_problem_came_back_v1";

fn of_problem(state: &Value) -> Features {
    let trigger = text(state, "trigger");
    let detail = text(state, "detail");
    let events = state.get("tasks").map(all_text).unwrap_or_default();
    Features::default()
        .flag("criterion_failed", trigger == "criterion_failed_thrice")
        .flag("disputed", trigger == "disputed_fail")
        .flag(
            "stalled",
            trigger == "stalled_seat" || trigger == "all_seats_idle",
        )
        .flag("environment", trigger == "environment_fault")
        .flag(
            "red_base",
            trigger == "red_baseline" || trigger == "predating_gate_failure",
        )
        .flag("question", trigger == "worker_question")
        .count("earlier_decisions", items(state, "earlier_decisions"))
        .count("tasks", items(state, "tasks"))
        .count("verdicts", events.matches("verdict_recorded").count())
        .count("checks", events.matches("check_finished").count())
        .flag("a_check_failed", events.contains("\"passed\":false"))
        .flag("names_a_file", detail.contains('/'))
        .flag(
            "names_the_text",
            says_any(detail, &["criterion", "wording", "asks for"]),
        )
        .flag(
            "names_a_tool",
            says_any(detail, &["not found", "missing", "permission"]),
        )
        .count("detail", detail.len())
}

fn offered(state: &Value) -> Vec<&'static str> {
    let left_out: Vec<&str> = state
        .get("not_offered")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|line| line.as_str()?.split(':').next())
        .collect();
    DecisionKind::names()
        .into_iter()
        .filter(|kind| !left_out.contains(kind))
        .chain([NEEDS_AUTHORITY])
        .collect()
}

pub fn features(state: &Value) -> Features {
    let problem = of_problem(state);
    offered(state)
        .into_iter()
        .fold(Features::default(), |all, kind| {
            let own = problem.each_named(|name| format!("{kind}:{name}"));
            all.of_option(kind, own.flag(kind, true))
        })
}

fn case(row: &RemedyRow, again: (i64, DateTime<Utc>)) -> Case {
    Case {
        axis: ACTION,
        item: format!("problem:{}", row.problem_id),
        group: fleet_group(&row.run_id),
        session_id: None,
        decided_at: row.decided_at,
        known_at: again.1,
        features: features(&row.state.clone().unwrap_or_else(|| json!({}))),
        target: row.decision.clone(),
        incumbent: row.answer.clone(),
        ask: None,
        event: format!("fleet_event:{}", again.0),
    }
}

pub fn read(rows: &[RemedyRow]) -> Found {
    let mut found = Found::default();
    for row in rows {
        found.count("problems decided");
        match row.again_id.zip(row.again_at) {
            Some(again) if row.was_done => {
                found.rules_out(
                    "the problem came back after the remedy was done",
                    case(row, again),
                );
            }
            Some(_) => found.count("open: it came back, and nothing shows the remedy was done"),
            None => found.count("open: it did not come back, which proves nothing"),
        }
    }
    found
}

pub async fn find(persist: &PersistHandle, since: DateTime<Utc>) -> Result<Found, PersistError> {
    Ok(read(&persist.fleet().remedies_since(since).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decided() -> RemedyRow {
        RemedyRow {
            event_id: 1,
            run_id: "run".into(),
            decided_at: DateTime::UNIX_EPOCH,
            problem_id: "p-1".into(),
            decision: "rerun_targeted".into(),
            again_id: Some(9),
            again_at: DateTime::from_timestamp(60, 0),
            was_done: true,
            state: None,
            answer: None,
        }
    }

    #[test]
    fn a_remedy_that_was_done_and_did_not_hold_is_ruled_out_and_never_a_target() {
        let found = read(&[decided()]);
        assert!(found.cases.is_empty());
        assert_eq!(found.ruled_out[0].target, "rerun_targeted");
        assert_eq!(found.ruled_out[0].event, "fleet_event:9");
    }

    #[test]
    fn a_quiet_problem_or_a_remedy_nobody_did_shows_nothing() {
        let quiet = RemedyRow {
            again_id: None,
            again_at: None,
            ..decided()
        };
        let undone = RemedyRow {
            was_done: false,
            ..decided()
        };
        let found = read(&[quiet, undone]);
        assert!(found.cases.is_empty() && found.ruled_out.is_empty());
        assert_eq!(found.funnel["problems decided"], 2);
    }

    #[test]
    fn every_remedy_on_offer_has_its_own_numbers_and_the_others_have_none() {
        let state = json!({
            "trigger": "criterion_failed_thrice",
            "not_offered": ["waive_obligation: it needs authority this question does not have"],
        });
        let features = features(&state);
        assert_eq!(features.get("opt/new_task/new_task"), Some(1.0));
        assert_eq!(
            features.get("opt/new_task/new_task:criterion_failed"),
            Some(1.0)
        );
        assert_eq!(features.get("opt/escalate/escalate:stalled"), Some(0.0));
        assert_eq!(
            features.get("opt/needs_authority/needs_authority"),
            Some(1.0)
        );
        assert_eq!(features.get("opt/waive_obligation/waive_obligation"), None);
    }
}
