use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};

use super::room::Room;
use super::{LOOKBACK_DAYS, TechniqueReport, lock, read, worked_find};
use crate::learning_audit::discovery;
use crate::lesson_proposer::{ProposerDeps, worker_lock};

const SLICE_DAYS: i64 = 3;
const SLICES: i64 = 59;
const LONGEST_SEARCH: Duration = Duration::from_secs(60);
const SEARCHING: &str = "searching a slice of older work";

pub(super) fn slice(now: DateTime<Utc>) -> (DateTime<Utc>, DateTime<Utc>) {
    let hour = now
        .timestamp()
        .div_euclid(TimeDelta::hours(1).num_seconds());
    let back = LOOKBACK_DAYS + hour.rem_euclid(SLICES) * SLICE_DAYS;
    let until = now - TimeDelta::days(back);
    (until - TimeDelta::days(SLICE_DAYS), until)
}

async fn in_time<T>(
    report: &mut TechniqueReport,
    search: impl Future<Output = anyhow::Result<T>>,
) -> Option<T> {
    match tokio::time::timeout(LONGEST_SEARCH, search).await {
        Ok(Ok(found)) => Some(found),
        Ok(Err(error)) => {
            report.failed(error, SEARCHING);
            None
        }
        Err(late) => {
            report.failed(late, SEARCHING);
            None
        }
    }
}

pub(super) async fn learn(
    deps: &ProposerDeps<'_>,
    report: &mut TechniqueReport,
    mut room: Room,
    now: DateTime<Utc>,
) {
    let (since, until) = slice(now);
    let search = discovery::discover(deps.persist, since, until);
    let Some(found) = in_time(report, search).await else {
        return;
    };
    if found.is_empty() {
        return;
    }
    report.older_found += found.len();
    let Some(lock) = lock(deps, report).await else {
        return;
    };
    let drafted = report.drafted;
    let finds = found.into_iter().map(worked_find).collect();
    read(deps, report, finds, &mut room).await;
    report.older_drafted += report.drafted - drafted;
    worker_lock::give_up(lock).await;
}

#[cfg(test)]
#[path = "older_tests.rs"]
mod tests;
