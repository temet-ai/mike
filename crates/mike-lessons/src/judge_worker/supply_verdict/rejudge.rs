use chrono::{DateTime, Utc};

use super::{HISTORY_BATCH_LIMIT, Judged, Pass, SupplyJudge, Write, jev, judge_one};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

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
        .supply_verdicts_to_rejudge(
            HISTORY_BATCH_LIMIT,
            &jev::current_question_sets(),
            &judge.rubric(),
            now,
        )
        .await;
    let items = match listed {
        Ok(items) => super::receipts::with_receipts(persist, items, now).await,
        Err(error) => {
            tracing::warn!(%error, "supply_verdict: could not list verdicts to judge again");
            pass.storage_failed(error.to_string());
            return;
        }
    };
    for item in items {
        if !judge.decides_without_model() {
            break;
        }
        match judge_one(persist, judge, &item, Write::Replace, now).await {
            Ok(Judged::Stored) => pass.rejudged += 1,
            Ok(Judged::Unsure) => pass.historical_unresolved += 1,
            Ok(Judged::Skipped) => pass.skipped += 1,
            Ok(Judged::Failed) => pass.historical_failed += 1,
            Ok(Judged::RateLimited(reason)) => pass.refused(reason),
            Err(error) => {
                pass.storage_failed(error);
                break;
            }
        }
    }
}
