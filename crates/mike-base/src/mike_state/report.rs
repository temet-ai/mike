use uuid::Uuid;

use crate::store::persistence::PersistHandle;
use crate::store::persistence::state::mike_now::MikeNowRow;

#[derive(Debug, Clone, Default)]
pub struct Report {
    pub machine: Option<MikeNowRow>,
    pub flagged_roles: Vec<(String, String)>,
    pub worker_problems: Vec<(String, String)>,
}

pub async fn read(url: &str, machine: Uuid) -> Result<Report, String> {
    let persist = PersistHandle::connect_read_only(url)
        .await
        .map_err(|error| error.to_string())?;
    let rows = persist.read_mike_now(Some(machine)).await;
    let roles = persist.read_worker_roles().await;
    let problems = persist.expected_worker_problems(machine).await;
    persist.pool().close().await;
    let rows = rows.map_err(|error| format!("state.mike_now could not be read: {error}"))?;
    Ok(Report {
        machine: rows.into_iter().next(),
        flagged_roles: roles
            .unwrap_or_default()
            .into_iter()
            .filter(|role| super::alerts::FLAGGED_ROLE_STATUSES.contains(&role.status.as_str()))
            .map(|role| (role.role, role.status))
            .collect(),
        worker_problems: problems.unwrap_or_default(),
    })
}
