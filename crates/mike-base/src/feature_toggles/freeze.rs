use std::collections::BTreeMap;
use std::sync::Arc;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::{ResolvedToggles, SessionToggleCache};
use crate::mike_state::SettingsInForce;
use crate::settings::FeatureOverlays;
use crate::settings::registry::apply_overlay_row;
use crate::store::persistence::state::freezes::FreezeRow;
use crate::store::persistence::{PersistError, PersistHandle};

pub const KEEP_DAYS: i64 = 30;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FrozenToggles {
    pub reminders: bool,
    pub recall_injector: bool,
    pub weasel_intercept: bool,
    pub agent_lessons: bool,
    pub workspace_capture_registration: bool,
    pub self_identity_reminder: bool,
    pub workspace_briefing: bool,
    pub repeated_notices: bool,
    pub feature_rows: BTreeMap<String, Value>,
}

pub fn feature_rows(rows: &BTreeMap<String, Value>) -> BTreeMap<String, Value> {
    let mut scratch = FeatureOverlays::default();
    rows.iter()
        .filter(|(key, value)| apply_overlay_row(&mut scratch, key, value))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

pub fn frozen_of(in_force: &SettingsInForce) -> FrozenToggles {
    let toggles = &in_force.toggles;
    FrozenToggles {
        reminders: toggles.reminders,
        recall_injector: toggles.recall_injector,
        weasel_intercept: toggles.weasel_intercept,
        agent_lessons: toggles.agent_lessons,
        workspace_capture_registration: toggles.workspace_capture_registration,
        self_identity_reminder: toggles.self_identity_reminder,
        workspace_briefing: toggles.workspace_briefing,
        repeated_notices: toggles.repeated_notices,
        feature_rows: feature_rows(&in_force.rows),
    }
}

pub fn resolved_of(frozen: &FrozenToggles, version: Option<i64>) -> ResolvedToggles {
    let mut features = FeatureOverlays::default();
    for (key, value) in &frozen.feature_rows {
        apply_overlay_row(&mut features, key, value);
    }
    ResolvedToggles {
        reminders: frozen.reminders,
        recall_injector: frozen.recall_injector,
        weasel_intercept: frozen.weasel_intercept,
        agent_lessons: frozen.agent_lessons,
        workspace_capture_registration: frozen.workspace_capture_registration,
        self_identity_reminder: frozen.self_identity_reminder,
        workspace_briefing: frozen.workspace_briefing,
        repeated_notices: frozen.repeated_notices,
        features,
        version,
    }
}

pub fn resolved_of_row(row: &FreezeRow) -> Option<ResolvedToggles> {
    let frozen: FrozenToggles = serde_json::from_value(row.toggles.clone()).ok()?;
    Some(resolved_of(&frozen, row.version))
}

pub async fn load_into(
    persist: &PersistHandle,
    machine: Uuid,
    cache: &SessionToggleCache,
) -> Result<usize, PersistError> {
    let since = Utc::now() - chrono::TimeDelta::days(KEEP_DAYS);
    let rows = persist.load_toggle_freezes(machine, since).await?;
    let loaded = rows
        .iter()
        .filter_map(|row| Some((row.session_uuid, resolved_of_row(row)?)))
        .map(|(session, resolved)| {
            cache.insert(session.to_string(), Arc::new(resolved));
        })
        .count();
    Ok(loaded)
}

pub fn freeze_row(session: Uuid, machine: Uuid, in_force: &SettingsInForce) -> Option<FreezeRow> {
    Some(FreezeRow {
        session_uuid: session,
        machine_uuid: machine,
        boot_id: crate::mike_state::current_boot(),
        version: in_force.version,
        toggles: serde_json::to_value(frozen_of(in_force)).ok()?,
        frozen_at: crate::worker_state::record::now_micros(),
    })
}

#[cfg(test)]
#[path = "freeze_tests.rs"]
mod tests;
