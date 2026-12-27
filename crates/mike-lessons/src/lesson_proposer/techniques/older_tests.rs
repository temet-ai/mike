use std::collections::BTreeSet;

use super::*;
use crate::lesson_proposer::techniques::SEARCH_EVERY;

const HALF_A_YEAR_DAYS: i64 = 180;

fn at(hour: i64) -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + TimeDelta::hours(500_000 + hour)
}

fn days_back(now: DateTime<Utc>) -> (i64, i64) {
    let (since, until) = slice(now);
    ((now - since).num_days(), (now - until).num_days())
}

#[test]
fn slices_join_up_from_the_recent_window_to_half_a_year() {
    let slices: BTreeSet<(i64, i64)> = (0..SLICES).map(|hour| days_back(at(hour))).collect();
    let mut edge = LOOKBACK_DAYS;
    for (since, until) in slices {
        assert_eq!(until, edge);
        assert_eq!(since - until, SLICE_DAYS);
        edge = since;
    }
    assert_eq!(edge, HALF_A_YEAR_DAYS);
}

#[test]
fn each_search_reads_another_slice() -> anyhow::Result<()> {
    let next = at(1) + TimeDelta::from_std(SEARCH_EVERY)?;
    assert_ne!(days_back(at(1)), days_back(next));
    Ok(())
}

#[test]
fn a_machine_that_is_on_for_one_hour_a_day_still_reaches_every_slice() {
    let slices: BTreeSet<(i64, i64)> = (0..SLICES).map(|day| days_back(at(day * 24))).collect();
    assert_eq!(slices.len(), usize::try_from(SLICES).unwrap_or_default());
}

fn recent_success() -> TechniqueReport {
    TechniqueReport {
        found: 1,
        drafted: 1,
        created: 1,
        ..TechniqueReport::default()
    }
}

#[tokio::test(start_paused = true)]
async fn a_slow_search_is_given_up_and_keeps_what_recent_work_gave() {
    let mut report = recent_success();
    let started = tokio::time::Instant::now();
    let found: Option<()> = in_time(&mut report, std::future::pending()).await;
    assert_eq!(found, None);
    assert_eq!(started.elapsed().as_secs(), LONGEST_SEARCH.as_secs());
    let expected = TechniqueReport {
        errors: 1,
        ..recent_success()
    };
    assert_eq!(report, expected);
}

#[tokio::test]
async fn a_failed_search_is_counted_and_an_empty_one_is_not() {
    let mut report = recent_success();
    let broken = std::future::ready(Err::<Vec<i64>, _>(anyhow::anyhow!("no connection")));
    assert_eq!(in_time(&mut report, broken).await, None);
    assert_eq!(report.errors, 1);
    let empty = std::future::ready(Ok(Vec::<i64>::new()));
    assert_eq!(in_time(&mut report, empty).await, Some(Vec::new()));
    assert_eq!(report.errors, 1);
}
