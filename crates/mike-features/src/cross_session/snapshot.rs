use crate::store::persistence::steerer_repo::SteererPersist as _;
use chrono::{DateTime, Utc};

use crate::features_settings::cross_session::CrossSessionSettings;
use crate::store::models::RowChangedTable;
use crate::store::persistence::cross_session::{RollupRef, ThresholdRow};
use crate::store::persistence::{PersistError, PersistHandle};

const THRESHOLDS_LOADED: &str = "cross_session.thresholds";
const GUARD_THRESHOLDS: &[RowChangedTable] = &[RowChangedTable::GuardThresholds];
const ROLLUP_LOADED: &str = "cross_session.rollup";
const EVAL_ROLLUPS: &[RowChangedTable] = &[RowChangedTable::EvalRollups];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CrossSessionSnapshot {
    pub rollup: Option<RollupRef>,
    pub fire_thresholds: Vec<ThresholdRow>,
    pub settings: CrossSessionSettings,
}

impl CrossSessionSnapshot {
    pub async fn load_now(persist: &PersistHandle) -> Result<Self, PersistError> {
        Self::load(persist, None).await
    }

    pub async fn load_after(
        persist: &PersistHandle,
        previous: &Self,
    ) -> Result<Self, PersistError> {
        Self::load(persist, Some(previous)).await
    }

    async fn load(persist: &PersistHandle, previous: Option<&Self>) -> Result<Self, PersistError> {
        let rows = persist.fetch_settings().await?;
        let settings = CrossSessionSettings::from_rows(
            rows.iter()
                .filter(|(k, _)| CrossSessionSettings::is_ours(k))
                .map(|(k, v)| (k.as_str(), v)),
        );
        let now = Utc::now();
        Ok(Self {
            rollup: load_rollup(persist, now, previous).await?,
            fire_thresholds: load_thresholds(persist, now, previous).await?,
            settings,
        })
    }
}

async fn load_thresholds(
    persist: &PersistHandle,
    now: DateTime<Utc>,
    previous: Option<&CrossSessionSnapshot>,
) -> Result<Vec<ThresholdRow>, PersistError> {
    if let Some(previous) = previous
        && persist.is_fresh(THRESHOLDS_LOADED, GUARD_THRESHOLDS, now)
    {
        return Ok(previous.fire_thresholds.clone());
    }
    let ticket = persist.fresh_ticket();
    let thresholds = persist.steerer().fire_thresholds_in_force(now).await?;
    if previous.is_some() {
        persist.mark_fresh(THRESHOLDS_LOADED, ticket, None);
    }
    Ok(thresholds)
}

async fn load_rollup(
    persist: &PersistHandle,
    now: DateTime<Utc>,
    previous: Option<&CrossSessionSnapshot>,
) -> Result<Option<RollupRef>, PersistError> {
    if let Some(previous) = previous
        && persist.is_fresh(ROLLUP_LOADED, EVAL_ROLLUPS, now)
    {
        return Ok(previous.rollup);
    }
    let ticket = persist.fresh_ticket();
    let rollup = persist.steerer().rollup_as_of(now).await?;
    if previous.is_some() {
        persist.mark_fresh(ROLLUP_LOADED, ticket, None);
    }
    Ok(rollup)
}

#[cfg(test)]
#[path = "snapshot_tests.rs"]
mod snapshot_tests;
