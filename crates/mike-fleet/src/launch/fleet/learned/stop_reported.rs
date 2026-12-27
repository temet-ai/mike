use chrono::{DateTime, Utc};

use super::example::{Found, under_their_items};
use super::stop::{Shown, case};
use crate::launch::fleet::decisions::stop::{UNANSWERED, WAITING};
use crate::store::persistence::fleet::learned::StopRow;
use crate::store::persistence::fleet::outcomes::ReportedStopRow;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const SOURCE: &str = "fleet_stop_reported_v1";

fn something_came(row: &ReportedStopRow) -> bool {
    row.own_work_open || row.a_check_ran || row.files_changed || row.answer_came || row.reply_came
}

fn as_stop(row: &ReportedStopRow) -> StopRow {
    StopRow {
        id: Some(row.id),
        item_of_the_rule: None,
        stopped_at: row.stopped_at,
        session_id: row.session_id,
        run_id: row.run_id.clone(),
        variant: row.variant.clone(),
        state: row.state.clone(),
        answers: row.answers.clone(),
        pushed_back: false,
        asked: None,
        open_question: row.question_left_open,
        answered_at: None,
        reply_id: None,
        replied_at: None,
        open_mail: 0,
        act_id: Some(row.report_id),
        acted_at: Some(row.reported_at),
        heard_at: None,
        own_work_id: None,
        own_work_kind: None,
        own_work_ended_at: None,
        own_work_open: row.own_work_open,
    }
}

pub fn read(rows: &[ReportedStopRow]) -> Found {
    let mut found = Found::default();
    for row in rows {
        found.count("stops with a report as the next act");
        if something_came(row) {
            found.count("open: something the seat could have waited for came first");
            continue;
        }
        let stop = as_stop(row);
        let not_so = || Shown {
            is_so: false,
            event: format!("fleet_event:{}", row.report_id),
            known_at: row.reported_at,
        };
        found.settled(case(&stop, WAITING, not_so()));
        if row.question_left_open.is_some() {
            found.settled(case(&stop, UNANSWERED, not_so()));
        }
    }
    found
}

pub async fn find(persist: &PersistHandle, since: DateTime<Utc>) -> Result<Found, PersistError> {
    let rows = persist.fleet().stops_reported_since(since).await?;
    let mut found = read(&rows);
    let records: Vec<i64> = rows.iter().map(|row| row.id).collect();
    under_their_items(persist, &mut found, &records).await?;
    Ok(found)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uuid::Uuid;

    use super::*;
    use crate::launch::fleet::decisions::stop::QUESTION_SET;

    fn at(seconds: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(seconds, 0).unwrap_or_default()
    }

    fn reported() -> ReportedStopRow {
        ReportedStopRow {
            id: 5,
            stopped_at: at(100),
            session_id: 3,
            run_id: "run".into(),
            variant: QUESTION_SET.into(),
            state: json!({"final_message": "I wait for the build."}),
            answers: Some(json!({WAITING: {"type": "noul", "noul": 0.9}})),
            report_id: 8,
            reported_at: at(300),
            own_work_open: false,
            a_check_ran: false,
            files_changed: false,
            answer_came: false,
            question_left_open: None,
            reply_came: false,
        }
    }

    #[test]
    fn a_report_with_nothing_new_shows_the_seat_waited_for_nothing() {
        let found = read(&[reported()]);
        assert_eq!(found.cases.len(), 1);
        let case = &found.cases[0];
        assert_eq!((case.axis, case.target.as_str()), (WAITING, "false"));
        assert_eq!(case.incumbent.as_deref(), Some("true"));
        assert_eq!(case.event, "fleet_event:8");
        assert_eq!(case.known_at, at(300));
    }

    #[test]
    fn a_report_without_the_answer_shows_the_question_held_nothing_up() {
        let open = ReportedStopRow {
            question_left_open: Some(Uuid::from_u128(1)),
            ..reported()
        };
        let axes: Vec<&str> = read(&[open]).cases.iter().map(|case| case.axis).collect();
        assert_eq!(axes, [WAITING, UNANSWERED]);
    }

    #[test]
    fn anything_that_came_before_the_report_leaves_the_stop_open() {
        let all = [
            ReportedStopRow {
                own_work_open: true,
                ..reported()
            },
            ReportedStopRow {
                a_check_ran: true,
                ..reported()
            },
            ReportedStopRow {
                files_changed: true,
                ..reported()
            },
            ReportedStopRow {
                answer_came: true,
                ..reported()
            },
            ReportedStopRow {
                reply_came: true,
                ..reported()
            },
        ];
        assert!(read(&all).cases.is_empty());
    }
}
