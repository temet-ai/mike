use super::SettingsOverlay;
use super::meta_decisions::{MODEL_KEY, MODES, TIMEOUT_MS_KEY};

const SHARE_KEY: &str = "llm.budget.decision.share_pct";

fn keep_default(key: &str, value: &serde_json::Value) {
    tracing::warn!(
        key,
        "settings: unexpected value {value} for {key}; keeping default"
    );
}

pub fn apply_decisions_row(
    overlay: &mut SettingsOverlay,
    key: &str,
    value: &serde_json::Value,
) -> bool {
    read_shared_row(overlay, key, value);
    match key {
        MODEL_KEY => match value.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            Some(model) => model.clone_into(&mut overlay.decisions_model),
            None => keep_default(key, value),
        },
        TIMEOUT_MS_KEY => match value.as_i64() {
            Some(ms) => overlay.decisions_timeout_ms = ms,
            None => keep_default(key, value),
        },
        super::meta_decisions::RATE_KEY => match value.as_i64() {
            Some(n) => overlay.decisions_rate_per_minute = n,
            None => keep_default(key, value),
        },
        super::meta_decisions::HOURLY_KEY => match value.as_i64() {
            Some(n) => overlay.decisions_max_calls_per_hour = n,
            None => keep_default(key, value),
        },
        super::meta_decisions::DAILY_SPEND_KEY => match value.as_f64() {
            Some(usd) => overlay.decisions_daily_spend_ceiling_usd = usd,
            None => keep_default(key, value),
        },
        super::meta_decisions::LOCAL_POINTS_KEY => {
            text(&mut overlay.decisions_local_points, key, value);
        }
        super::meta_decisions::LOCAL_CORRECTIONS_KEY => {
            text(&mut overlay.decisions_local_corrections, key, value);
        }
        super::meta_decisions::CLAUDE_PLAN_SHARE_KEY => match value.as_i64() {
            Some(pct) => overlay.decisions_claude_plan_share_pct = pct,
            None => keep_default(key, value),
        },
        super::meta_decisions::JEV_POINTS_KEY => {
            text(&mut overlay.decisions_jev_points, key, value)
        }
        SHARE_KEY => match value.as_i64() {
            Some(pct) => overlay.llm_budget_decision_share_pct = pct,
            None => keep_default(key, value),
        },
        other => return apply_point_mode(overlay, other, value),
    }
    true
}

fn read_shared_row(overlay: &mut SettingsOverlay, key: &str, value: &serde_json::Value) {
    match key {
        super::meta_decisions::LOCAL_URL_KEY => text(&mut overlay.decisions_local_url, key, value),
        super::meta_decisions::LOCAL_MODEL_KEY => {
            text(&mut overlay.decisions_local_model, key, value);
        }
        crate::analysis::embeddings::egress::ALLOW_REMOTE_SETTING => {
            overlay.semantic_allow_remote_embedding = value.as_bool().unwrap_or(false);
        }
        _ => {}
    }
}

fn text(field: &mut String, key: &str, value: &serde_json::Value) {
    match value.as_str().map(str::trim).filter(|s| !s.is_empty()) {
        Some(given) => given.clone_into(field),
        None => keep_default(key, value),
    }
}

fn apply_point_mode(overlay: &mut SettingsOverlay, key: &str, value: &serde_json::Value) -> bool {
    let Some(point) = super::meta_decisions::point_setting(key) else {
        return false;
    };
    match value.as_str().filter(|m| MODES.contains(m)) {
        Some(mode) => {
            overlay
                .decisions_point_modes
                .insert(point.point.to_owned(), mode.to_owned());
        }
        None => keep_default(key, value),
    }
    true
}
