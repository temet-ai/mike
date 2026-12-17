use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;

use crate::mike_state::alerts::FLAGGED_ROLE_STATUSES;
use crate::mike_state::{Alerts, Fact, MikeState, SettingsInForce, feed, listener};
use crate::store::persistence::state::mike_now::WorkerRoleRow;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SettingsSection {
    pub version: Option<i64>,
    pub loaded_at: Option<DateTime<Utc>>,
    pub generation_now: Option<i64>,
    pub behind: Option<bool>,
    pub restart_pending: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ListenerSection {
    pub state: Option<&'static str>,
    pub since: Option<DateTime<Utc>>,
    pub last_notice_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FeedSection {
    pub state: Option<&'static str>,
    pub since: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LedgerSection {
    pub binary_max: Option<i64>,
    pub ledger_max: Option<i64>,
    pub ahead: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FlaggedRole {
    pub role: String,
    pub status: String,
    pub holder_machine: Option<uuid::Uuid>,
    pub skip_detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RolesSection {
    pub known: bool,
    pub read_at: Option<DateTime<Utc>>,
    pub counts: Option<Value>,
    pub flagged: Option<Vec<FlaggedRole>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WorkerSection {
    pub worker: String,
    pub role: Option<String>,
    pub status: &'static str,
    pub reason: Option<String>,
    pub skip_detail: Option<String>,
    pub last_finished_at: Option<DateTime<Utc>>,
}

pub fn worker_status(row: &crate::store::persistence::state::workers::WorkerRow) -> &'static str {
    let off = row
        .last_skip
        .as_deref()
        .is_some_and(|skip| skip == "toggle_off" || skip == "disabled_setting");
    let refused = row
        .last_refusal()
        .is_some_and(|refusal| refusal.skip.is_admission_refusal());
    match row.last_outcome.as_deref() {
        Some("declined") => "declined",
        Some("skipped") if off => "off",
        Some("skipped") if refused => "not_admitted",
        Some("started") => "running",
        Some("failed") => "failing",
        _ => "idle",
    }
}

fn workers() -> Vec<WorkerSection> {
    let mut found: Vec<WorkerSection> = crate::worker_state::hours::live_records()
        .iter()
        .map(|record| {
            let row = record.row();
            WorkerSection {
                status: worker_status(&row),
                worker: row.worker,
                role: row.role,
                reason: row.last_skip,
                skip_detail: row.skip_detail,
                last_finished_at: row.last_finished_at,
            }
        })
        .collect();
    found.sort_by(|a, b| a.worker.cmp(&b.worker));
    found.dedup_by(|a, b| a.worker == b.worker);
    found
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StateSection {
    pub read_at: Option<DateTime<Utc>>,
    pub settings: SettingsSection,
    pub listener: ListenerSection,
    pub feed: FeedSection,
    pub ledger: LedgerSection,
    pub links: Value,
    pub dependencies: Value,
    pub roles: RolesSection,
    pub workers: Vec<WorkerSection>,
    pub alerts: Vec<Fact>,
    pub notices: Vec<Fact>,
}

fn flagged(roles: &[WorkerRoleRow]) -> Vec<FlaggedRole> {
    roles
        .iter()
        .filter(|role| FLAGGED_ROLE_STATUSES.contains(&role.status.as_str()))
        .map(|role| FlaggedRole {
            role: role.role.clone(),
            status: role.status.clone(),
            holder_machine: role.holder_machine,
            skip_detail: role.skip_detail.clone(),
        })
        .collect()
}

fn roles_section(state: &MikeState, now: DateTime<Utc>) -> RolesSection {
    let roles = state.roles_at(now).known();
    let counts = || {
        state
            .this_machine()
            .map_or(Value::Object(Default::default()), |row| {
                row.role_counts.clone()
            })
    };
    RolesSection {
        known: roles.is_some(),
        read_at: state.read_at,
        counts: roles.map(|_| counts()),
        flagged: roles.map(flagged),
    }
}

pub fn build(
    settings: &SettingsInForce,
    state: &MikeState,
    alerts: &Alerts,
    now: DateTime<Utc>,
) -> StateSection {
    let row = state.this_machine();
    let generation_now = row.and_then(|row| row.generation_now);
    let listener = listener::current();
    let feed = feed::current();
    StateSection {
        read_at: state.read_at,
        settings: SettingsSection {
            version: settings.version,
            loaded_at: settings.loaded_at,
            generation_now,
            behind: settings.version.zip(generation_now).map(|(v, now)| v < now),
            restart_pending: settings.restart_pending(),
        },
        listener: ListenerSection {
            state: listener.map(|fact| fact.state.as_str()),
            since: listener.map(|fact| fact.since),
            last_notice_at: listener.and_then(|fact| fact.last_notice_at),
        },
        feed: FeedSection {
            state: feed.map(|fact| fact.state.as_str()),
            since: feed.map(|fact| fact.since),
        },
        ledger: LedgerSection {
            binary_max: row.and_then(|row| row.binary_migration_max),
            ledger_max: row.and_then(|row| row.ledger_max),
            ahead: row.and_then(|row| row.ledger_ahead),
        },
        links: row.map_or(Value::Array(Vec::new()), |row| row.links.clone()),
        dependencies: row.map_or(Value::Array(Vec::new()), |row| row.dependencies.clone()),
        roles: roles_section(state, now),
        workers: workers(),
        alerts: alerts.alerts.clone(),
        notices: alerts.notices.clone(),
    }
}
