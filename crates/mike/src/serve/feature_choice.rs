use std::path::Path;

use serde_json::json;

use crate::feature_presets::{
    LESSONS_SETTING, PENDING_ENV, Plan, Preset, clear_pending, pending_preset, plan,
};
use crate::feature_toggles::service::FeatureToggleService;
use crate::finding::Finding;
use crate::settings::service::SettingsService;
use crate::state::AppState;
use crate::user_config::ConfigFile;

async fn apply_via_services(
    toggles: &FeatureToggleService,
    settings: &SettingsService,
    plan: &Plan,
) -> Vec<Finding> {
    let mut failures = Vec::new();
    for (key, wanted) in &plan.toggles {
        if let Err(e) = toggles.set(key, *wanted).await {
            failures.push(Finding::failed(format!("{key}: {e}")));
        }
    }
    if let Err(e) = settings
        .set(LESSONS_SETTING, json!(plan.session_lessons))
        .await
    {
        failures.push(Finding::failed(format!("{LESSONS_SETTING}: {e}")));
    }
    if failures.is_empty() {
        vec![Finding::ok(format!(
            "Applied {} switches and the session-lessons setting.",
            plan.toggles.len()
        ))]
    } else {
        failures
    }
}

async fn apply_now(state: &AppState, preset: Preset) -> Option<Vec<Finding>> {
    let (Some(toggles), Some(settings)) =
        (state.feature_toggle_service(), state.settings_service())
    else {
        tracing::warn!(
            preset = preset.as_str(),
            "setup: the saved feature choice waits for a database, which this start does not have"
        );
        return None;
    };
    Some(apply_via_services(toggles, settings, &plan(preset)).await)
}

fn report_failures(preset: Preset, findings: &[Finding]) -> bool {
    let failures: Vec<&Finding> = findings.iter().filter(|f| !f.passed()).collect();
    for finding in &failures {
        tracing::warn!(
            preset = preset.as_str(),
            problem = %finding.text,
            "setup: could not apply the saved feature choice"
        );
    }
    !failures.is_empty()
}

fn forget_choice(config_file: &Path) {
    if let Err(e) = clear_pending(config_file) {
        tracing::warn!(error = %e, "setup: could not clear the saved feature choice");
    }
}

pub(super) async fn apply_pending_at_start(state: &AppState) {
    let config = state.config();
    let selected = ConfigFile::open(&config.config_path)
        .ok()
        .and_then(|file| file.literal(PENDING_ENV).ok().flatten());
    let Some(preset) = pending_preset(selected.as_deref()) else {
        return;
    };
    let Some(findings) = apply_now(state, preset).await else {
        return;
    };
    if report_failures(preset, &findings) {
        return;
    }
    tracing::info!(
        preset = preset.as_str(),
        "setup: applied the saved feature choice"
    );
    forget_choice(&config.config_path);
}
