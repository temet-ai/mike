use std::time::Duration;

use uuid::Uuid;

use super::commit_paths::Ownership;
use super::commit_verify::Verifier;
use super::events::{CommitLanded, EventPayload, NewFleetEvent};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::fleet_repo::FleetPersist as _;

const RECORD_WITHIN: Duration = Duration::from_secs(5);

pub async fn record(
    persist: &PersistHandle,
    run: &str,
    (task, session): (&str, Uuid),
    landed: CommitLanded,
) -> Result<(), String> {
    let event = NewFleetEvent {
        run_id: run.to_string(),
        task: Some(task.to_string()),
        session_uuid: Some(session),
        payload: EventPayload::CommitLanded(landed),
    };
    let fleet = persist.fleet();
    match tokio::time::timeout(RECORD_WITHIN, fleet.append_fleet_event(&event)).await {
        Ok(written) => written.map(|_| ()).map_err(|err| err.to_string()),
        Err(_) => Err(format!(
            "the database gave no answer within {} seconds",
            RECORD_WITHIN.as_secs()
        )),
    }
}

pub struct Landing<'a> {
    pub verifier: Verifier<'a>,
    pub owner: &'a Ownership,
    pub session: Uuid,
    pub verified: &'a str,
}

impl Landing<'_> {
    pub async fn record(&self, sha: &str) -> Result<(), String> {
        let Some(persist) = self.verifier.persist else {
            return Ok(());
        };
        let landed = CommitLanded {
            sha: sha.to_string(),
            seat: Some(self.owner.seat.clone()),
            verified: Some(self.verified.to_string()),
        };
        let made_by = (self.owner.task.as_str(), self.session);
        record(persist, self.verifier.run, made_by, landed).await
    }

    pub async fn record_late(&self, sha: &str) -> Option<String> {
        let why = self.record(sha).await.err()?;
        tracing::warn!(error = %why, task = %self.owner.task, sha, "fleet commit: could not record who made the landed commit");
        Some(format!(
            "the commit landed, but mike could not record who made it ({why}); the change record, the commit's check and the gate cannot tie {sha} to {}, so name the SHA in your report",
            self.owner.seat
        ))
    }
}

#[cfg(test)]
#[path = "commit_landed_tests.rs"]
pub mod tests;
