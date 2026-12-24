use chrono::{DateTime, Duration, Utc};

use super::Tick;
use crate::lesson_use::{Refit, refit};
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

const FIT_EVERY_HOURS: i64 = 24;

pub(super) async fn refresh(persist: &PersistHandle, tick: &mut Tick, now: DateTime<Utc>) {
    let Tick::Ran(pass) = tick else {
        return;
    };
    if let Err(error) = refit_if_due(persist, now).await {
        tracing::warn!(%error, "supply_verdict: the probability of use was not fitted");
        pass.storage_failed(error.to_string());
    }
}

async fn refit_if_due(persist: &PersistHandle, now: DateTime<Utc>) -> Result<(), PersistError> {
    let lessons = persist.lessons();
    let newest = lessons.newest_use_fit_at().await?;
    if newest.is_some_and(|at| now - at < Duration::hours(FIT_EVERY_HOURS)) {
        return Ok(());
    }
    let judged = lessons.judged_lesson_supplies().await?;
    let in_force = lessons.adopted_use_calibration().await?.unwrap_or_default();
    let Some(found) = refit(&judged, &in_force) else {
        tracing::debug!(
            judged = judged.len(),
            "supply_verdict: too few used lessons to fit the probability of use"
        );
        return Ok(());
    };
    let id = lessons.record_use_fit(&found).await?;
    log_fit(id, &found);
    Ok(())
}

fn log_fit(id: i64, found: &Refit) {
    tracing::info!(
        id,
        adopted = found.adopted,
        floor = found.floor,
        held_out_log_loss = found.held_out_log_loss,
        in_force_log_loss = found.in_force_log_loss,
        "supply_verdict: probability of use fitted"
    );
}

#[cfg(test)]
#[path = "use_fit_tests.rs"]
mod tests;
