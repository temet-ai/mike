use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::code_finding::features;
use super::composers::stored;
use super::example::{Case, Found, ask_of, under_their_items, yes_or_no};
use crate::change_record::code_scan::judge::{QUESTION_SET, SPECIFIC, acted_on, questions};
use crate::store::persistence::fleet::outcomes::ExceptionRow;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const ACCEPTED: &str = "code_exception_accepted_v1";
pub const REVERSED: &str = "code_exception_reversed_v1";

fn state_of(row: &ExceptionRow) -> Value {
    row.state.clone().unwrap_or_else(|| {
        json!({
            "rule": row.rule_id,
            "rule_says": row.rule_says,
            "file": row.path,
            "lines": [row.line],
            "flagged_code": [row.matched],
            "session_reason": row.reason,
        })
    })
}

fn case(row: &ExceptionRow, holds: bool, (event, known_at): (String, DateTime<Utc>)) -> Case {
    let state = state_of(row);
    let is_todays = row.variant.as_deref() == Some(QUESTION_SET);
    let answers = row.answers.as_ref().filter(|_| is_todays);
    let item = row.record_id.map_or_else(
        || format!("finding:{}", row.id),
        |id| format!("record:{id}"),
    );
    Case {
        axis: SPECIFIC,
        item,
        group: format!("session:{}", row.session_id),
        session_id: Some(row.session_id),
        decided_at: row.answered_at,
        known_at: known_at.max(row.answered_at),
        features: features(&state),
        target: yes_or_no(holds),
        incumbent: answers
            .and_then(|answers| acted_on(&stored(answers), SPECIFIC))
            .map(yes_or_no),
        ask: ask_of(&state, &questions()),
        event,
    }
}

pub fn read(rows: &[ExceptionRow], source: &str) -> Found {
    let mut found = Found::default();
    for row in rows {
        found.count("exceptions somebody ruled on later");
        let reversed = row.fixed_id.zip(row.fixed_at);
        match (row.by_operator, reversed) {
            (true, Some(_)) => found.count("open: accepted, and changed later all the same"),
            (true, None) if source == ACCEPTED => {
                let at = row.outcome_at.unwrap_or(row.answered_at);
                found.settled(case(row, true, (format!("finding:{}", row.id), at)));
            }
            (false, Some(_)) if row.record_id.is_none() => {
                found.count("left out: no model was asked about the reason");
            }
            (false, Some((id, at))) if source == REVERSED => {
                found.settled(case(row, false, (format!("finding:{id}"), at)));
            }
            _ => found.count("settled by the other source"),
        }
    }
    found
}

pub async fn find(
    persist: &PersistHandle,
    since: DateTime<Utc>,
    source: &str,
) -> Result<Found, PersistError> {
    let rows = persist.fleet().exceptions_settled_since(since).await?;
    let mut found = read(&rows, source);
    let records: Vec<i64> = rows.iter().filter_map(|row| row.record_id).collect();
    under_their_items(persist, &mut found, &records).await?;
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(seconds, 0).unwrap_or_default()
    }

    fn excused() -> ExceptionRow {
        ExceptionRow {
            id: 4,
            session_id: 2,
            path: "src/a.rs".into(),
            rule_id: "rust-query-in-loop".into(),
            rule_says: "A query runs once per item.".into(),
            line: 3,
            matched: "for id in ids {".into(),
            reason: "The list never holds more than two entries.".into(),
            answered_at: at(100),
            by_operator: false,
            outcome_at: Some(at(100)),
            fixed_id: None,
            fixed_at: None,
            record_id: None,
            state: None,
            variant: None,
            answers: None,
        }
    }

    #[test]
    fn a_reason_the_operator_accepted_held_and_one_that_was_fixed_after_all_did_not() {
        let accepted = ExceptionRow {
            by_operator: true,
            ..excused()
        };
        let reversed = ExceptionRow {
            fixed_id: Some(9),
            fixed_at: Some(at(500)),
            record_id: Some(7),
            variant: Some(QUESTION_SET.into()),
            answers: Some(json!({SPECIFIC: {"type": "noul", "noul": 0.9}})),
            ..excused()
        };
        let rows = [accepted, reversed];
        let held = read(&rows, ACCEPTED);
        assert_eq!(held.cases.len(), 1);
        assert_eq!(held.cases[0].target, "true");
        assert_eq!(held.cases[0].item, "finding:4");
        let ask = held.cases[0].ask.clone().unwrap_or_default();
        assert_eq!(ask["state"]["file"], "src/a.rs");
        let undone = read(&rows, REVERSED);
        assert_eq!(undone.cases.len(), 1);
        assert_eq!(undone.cases[0].target, "false");
        assert_eq!(undone.cases[0].incumbent.as_deref(), Some("true"));
        assert_eq!(undone.cases[0].event, "finding:9");
        assert_eq!(undone.cases[0].item, "record:7");
    }

    #[test]
    fn a_reason_nobody_ruled_on_or_both_ways_settles_nothing() {
        let both = ExceptionRow {
            by_operator: true,
            fixed_id: Some(9),
            fixed_at: Some(at(500)),
            ..excused()
        };
        let never_judged = ExceptionRow {
            by_operator: false,
            ..both.clone()
        };
        for source in [ACCEPTED, REVERSED] {
            let rows = [excused(), both.clone(), never_judged.clone()];
            assert!(read(&rows, source).cases.is_empty());
        }
    }
}
