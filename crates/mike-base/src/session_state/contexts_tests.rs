use chrono::{Duration, TimeZone, Utc};

use super::*;

fn t(h: u32, m: u32, s: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 8, h, m, s)
        .single()
        .unwrap_or_else(Utc::now)
}

fn span(row_id: i64, began: DateTime<Utc>, sighted: DateTime<Utc>) -> SightingSpan {
    SightingSpan {
        row_id,
        began,
        sighted,
    }
}

fn report(report_id: i64, at: DateTime<Utc>) -> ReportAt {
    ReportAt {
        report_id,
        cause: ClientCause::Compacted,
        at,
    }
}

fn permutations<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut out = Vec::new();
    for i in 0..items.len() {
        let mut rest = items.to_vec();
        let head = rest.remove(i);
        for mut tail in permutations(&rest) {
            tail.insert(0, head.clone());
            out.push(tail);
        }
    }
    out
}

#[test]
fn assign_is_order_independent() {
    let sightings = vec![
        span(10, t(10, 1, 0), t(10, 2, 0)),
        span(11, t(10, 5, 0), t(10, 6, 0)),
    ];
    let reports = vec![
        report(1, t(10, 1, 30)),
        report(2, t(10, 5, 30)),
        report(3, t(10, 2, 0) + Duration::milliseconds(800)),
        ReportAt {
            report_id: 4,
            cause: ClientCause::Cleared,
            at: t(10, 3, 0),
        },
    ];
    let expected = assign(&sightings, &reports);
    for s in permutations(&sightings) {
        for r in permutations(&reports) {
            assert_eq!(assign(&s, &r), expected);
        }
    }
    assert_eq!(
        expected,
        vec![(1, Some(10)), (2, Some(11)), (3, None), (4, None)]
    );
}

#[test]
fn assign_report_within_slack_matches_nearest_sighting() {
    let sightings = vec![span(10, t(10, 1, 0), t(10, 2, 0))];
    let reports = vec![report(1, t(10, 2, 0) + Duration::milliseconds(800))];
    assert_eq!(assign(&sightings, &reports), vec![(1, Some(10))]);
}

#[test]
fn assign_report_off_by_30s_stays_unmatched() {
    let sightings = vec![span(10, t(10, 1, 0), t(10, 2, 0))];
    let reports = vec![report(1, t(10, 2, 30))];
    assert_eq!(assign(&sightings, &reports), vec![(1, None)]);
}

#[test]
fn assign_cleared_report_never_matches() {
    let sightings = vec![span(10, t(10, 1, 0), t(10, 2, 0))];
    let reports = vec![ReportAt {
        report_id: 1,
        cause: ClientCause::Cleared,
        at: t(10, 1, 30),
    }];
    assert_eq!(assign(&sightings, &reports), vec![(1, None)]);
}

#[test]
fn assign_exact_containment_beats_slack_of_earlier_sighting() {
    let sightings = vec![
        span(10, t(10, 1, 0), t(10, 2, 0)),
        span(11, t(10, 2, 0) + Duration::milliseconds(500), t(10, 3, 0)),
    ];
    let reports = vec![report(1, t(10, 2, 0) + Duration::milliseconds(700))];
    assert_eq!(assign(&sightings, &reports), vec![(1, Some(11))]);
}
