use chrono::{DateTime, NaiveDate, TimeZone as _, Utc};
use uuid::Uuid;

use super::{Project, Week, by_project, by_week, end_of_today, page};
use crate::finish_checks::LEAD;
use crate::store::persistence::finish_checks::{FoundRow, WeekCount};

fn day(month: u32, day: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, month, day, 0, 0, 0)
        .single()
        .unwrap_or_default()
}

fn count(project_id: i64, weeks_ago: i64, checks: i64, finds: i64) -> WeekCount {
    WeekCount {
        project_id,
        project_path: format!("/srv/project-{project_id}"),
        weeks_ago,
        checks,
        finds,
    }
}

fn week(week_start: NaiveDate, checks: i64, finds: i64) -> Week {
    Week {
        week_start,
        checks,
        finds,
    }
}

fn found(turn_id: i64) -> FoundRow {
    FoundRow {
        turn_id,
        session_id: Uuid::nil(),
        session_title: None,
        project_id: 1,
        project_path: "/srv/project-1".to_owned(),
        at: day(12, 20),
        opening: format!("{LEAD}\n1. Send the note"),
        missing: "The note was not sent.".to_owned(),
    }
}

#[test]
fn end_of_today_during_the_day_is_the_next_midnight() {
    let afternoon = day(12, 22) + chrono::Duration::hours(15);
    assert_eq!(end_of_today(afternoon), day(12, 23));
}

#[test]
fn by_week_with_a_quiet_week_keeps_it_as_zero_oldest_first() {
    let rows = [count(1, 0, 5, 3), count(1, 2, 4, 1), count(2, 0, 2, 2)];
    assert_eq!(
        by_week(&rows, day(12, 23), 21),
        vec![
            week(day(12, 2).date_naive(), 4, 1),
            week(day(12, 9).date_naive(), 0, 0),
            week(day(12, 16).date_naive(), 7, 5),
        ]
    );
}

#[test]
fn by_week_over_days_that_are_no_whole_weeks_starts_the_oldest_where_the_days_do() {
    let weeks = by_week(&[], day(12, 23), 10);
    let starts: Vec<NaiveDate> = weeks.iter().map(|w| w.week_start).collect();
    assert_eq!(
        starts,
        vec![day(12, 13).date_naive(), day(12, 16).date_naive()]
    );
}

#[test]
fn by_project_with_several_weeks_adds_them_up_and_puts_most_finds_first() {
    let rows = [count(1, 0, 5, 1), count(1, 1, 5, 1), count(2, 0, 4, 3)];
    let project = |project_id: i64, checks, finds| Project {
        project_id,
        project_path: format!("/srv/project-{project_id}"),
        checks,
        finds,
    };
    assert_eq!(by_project(&rows), vec![project(2, 4, 3), project(1, 10, 2)]);
}

#[test]
fn page_with_more_rows_than_asked_for_names_the_last_one_it_holds() {
    let (finds, next) = page(vec![found(9), found(7), found(4)], 2);
    let turns: Vec<i64> = finds.iter().map(|find| find.turn_id).collect();
    assert_eq!((turns, next), (vec![9, 7], Some(7)));
    assert_eq!(finds[0].asks, "1. Send the note");
}

#[test]
fn page_that_holds_every_row_has_no_next() {
    let (finds, next) = page(vec![found(9), found(7)], 2);
    assert_eq!((finds.len(), next), (2, None));
}
