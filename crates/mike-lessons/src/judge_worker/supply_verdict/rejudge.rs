use chrono::{DateTime, Utc};

use super::{Judged, Pass, SupplyJudge, Write, deferred, jev, judge_one};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

pub(super) const REJUDGE_BATCH: i64 = 50;

pub(super) async fn rejudge(
    persist: &PersistHandle,
    judge: &impl SupplyJudge,
    now: DateTime<Utc>,
    pass: &mut Pass,
) {
    if !judge.decides_without_model() {
        return;
    }
    let listed = persist
        .lessons()
        .supply_verdicts_to_rejudge(REJUDGE_BATCH.saturating_mul(2), jev::QUESTION_SET)
        .await;
    let items = match listed {
        Ok(items) => items,
        Err(error) => {
            tracing::warn!(%error, "supply_verdict: could not list verdicts to judge again");
            pass.database_failed = true;
            return;
        }
    };
    let mut reloaded = deferred::Reloaded::default();
    let ready = deferred::ready(items, &mut reloaded, now, REJUDGE_BATCH).await;
    for item in ready.items {
        if !judge.decides_without_model() {
            break;
        }
        match judge_one(persist, judge, &item, Write::Replace).await {
            Ok(Judged::Stored) => pass.rejudged += 1,
            Ok(Judged::Failed) => {
                pass.failed += 1;
                deferred::defer(&item, now);
            }
            Ok(Judged::RateLimited) => {
                pass.rate_limited = true;
                deferred::defer(&item, now);
            }
            Err(()) => {
                pass.database_failed = true;
                break;
            }
        }
    }
}
