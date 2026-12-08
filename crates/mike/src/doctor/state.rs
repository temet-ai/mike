use super::Check;
use crate::config::ProxyConfig;
use crate::store::persistence::state::mike_now::MikeNowRow;

#[derive(Debug, Clone, Default)]
pub(crate) struct StateFacts {
    pub(crate) machine: Option<MikeNowRow>,
    pub(crate) flagged_roles: Vec<(String, String)>,
    pub(crate) worker_problems: Vec<(String, String)>,
}

pub(super) async fn observe(config: &ProxyConfig) -> Option<Result<StateFacts, String>> {
    let url = config
        .database_url
        .as_deref()
        .filter(|url| !url.trim().is_empty())?;
    if !config.persist_enabled {
        return None;
    }
    let machine = crate::machine_identity::load_default()
        .await
        .ok()?
        .machine_uuid;
    Some(
        crate::mike_state::report::read(url, machine)
            .await
            .map(|report| StateFacts {
                machine: report.machine,
                flagged_roles: report.flagged_roles,
                worker_problems: report.worker_problems,
            }),
    )
}

fn listed(items: &[(String, String)]) -> String {
    items
        .iter()
        .map(|(a, b)| format!("{a} {b}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn machine_checks(row: &MikeNowRow) -> Vec<Check> {
    let mut checks = Vec::new();
    match row.listener.as_deref() {
        Some("connected") | None => {}
        Some(other) => checks.push(Check::warn(
            "state_listener",
            "Config listener",
            format!("The config listener is {other}; setting changes are polled every 30 s until it reconnects"),
            None,
        )),
    }
    if row.settings_behind == Some(true) {
        checks.push(Check::warn(
            "state_settings_behind",
            "Settings in force",
            "This machine's loaded settings are behind the current generation",
            None,
        ));
    }
    if let Some(keys) = row.restart_pending.as_ref().filter(|keys| !keys.is_empty()) {
        checks.push(Check::warn(
            "state_restart_pending",
            "Restart pending",
            format!(
                "Settings that apply on restart changed: {}",
                keys.join(", ")
            ),
            None,
        ));
    }
    if row.ledger_ahead == Some(true) {
        checks.push(Check::warn(
            "state_ledger_ahead",
            "Migration ledger",
            "The shared database's migration ledger is ahead of this build; deploy the newest build",
            None,
        ));
    }
    checks
}

pub(super) fn checks(facts: Option<&Result<StateFacts, String>>) -> Vec<Check> {
    let Some(facts) = facts else {
        return Vec::new();
    };
    let facts = match facts {
        Ok(facts) => facts,
        Err(error) => {
            return vec![Check::warn("state", "Mike state", error.clone(), None)];
        }
    };
    let mut checks = facts
        .machine
        .as_ref()
        .map(machine_checks)
        .unwrap_or_default();
    if !facts.flagged_roles.is_empty() {
        checks.push(Check::warn(
            "state_roles",
            "Worker roles",
            format!("Roles that need a look: {}", listed(&facts.flagged_roles)),
            None,
        ));
    }
    if !facts.worker_problems.is_empty() {
        checks.push(Check::warn(
            "state_workers",
            "Worker records",
            format!(
                "Expected workers without a record from this boot, or records nobody expects: {}",
                listed(&facts.worker_problems)
            ),
            None,
        ));
    }
    if checks.is_empty() {
        checks.push(Check::ok(
            "state",
            "Mike state",
            "Listener connected, settings current, no flagged roles or missing workers",
        ));
    }
    checks
}
