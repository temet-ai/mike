use std::collections::HashMap;
use std::path::Path;

use chrono::{DateTime, Utc};
use sqlx::{Postgres, Transaction};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::place::{Repoint, adopt_project, move_session};
use super::refresh::RECONCILE_EVERY;
use crate::store::persistence::{PLACEMENT_WAIT, PersistError, PersistHandle};
use crate::workspace::git_repo::repo_identity_bounded;
use crate::workspace::git_repo_folder::repository_folder_bounded;
use crate::workspace::home_folder::is_transient;

const PLACED_LATE: &str = "mike_sessions_placed_late_total";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissedSession {
    pub id: i64,
    pub session_uuid: Uuid,
    pub machine_uuid: Uuid,
    pub cwd: String,
}

#[derive(Debug, Clone, Copy)]
enum Target {
    Location(Uuid),
    Project(i64),
}

async fn placeable_from_disk(cwd: &str) -> bool {
    let cwd = Path::new(cwd);
    let Some(repository) = repo_identity_bounded(cwd).await else {
        return repository_folder_bounded(cwd).await.is_some();
    };
    let linked_worktree = repository.checkout_root != repository.main_root;
    linked_worktree || (repository.origin_url.is_some() && !is_transient(&repository.checkout_root))
}

impl PersistHandle {
    pub async fn missed_sessions(
        &self,
        seen_since: Option<DateTime<Utc>>,
    ) -> Result<Vec<MissedSession>, PersistError> {
        let Some(machine) = self.host_machine() else {
            return Ok(vec![]);
        };
        let unplaced = sqlx::query!(
            r#"WITH unplaced AS MATERIALIZED (
                 SELECT s.id, s.session_uuid, s.cwd
                   FROM sessions.sessions s
                   LEFT JOIN workspace.session_registrations r ON r.session_id = s.id
                  WHERE s.machine_uuid = $1
                    AND s.location_uuid IS NULL
                    AND s.project_resolution = 'unresolved'
                    AND NULLIF(s.cwd, '') IS NOT NULL
                    AND ($2::timestamptz IS NULL OR s.last_seen >= $2)
                    AND GREATEST(s.first_seen, r.registered_at) < now() - make_interval(secs => $3)
               ), folders AS MATERIALIZED (
                 SELECT f.cwd, projects.deepest_location($1, f.cwd) IS NOT NULL AS located
                   FROM (SELECT DISTINCT cwd FROM unplaced) f
               )
               SELECT u.id AS "id!", u.session_uuid AS "session_uuid!", u.cwd AS "cwd!",
                      f.located AS "located!"
                 FROM unplaced u JOIN folders f ON f.cwd = u.cwd
                ORDER BY u.id"#,
            machine,
            seen_since,
            PLACEMENT_WAIT.as_secs_f64(),
        )
        .fetch_all(self.pool())
        .await?;
        let mut placeable: HashMap<String, bool> = HashMap::new();
        let mut missed = Vec::new();
        for row in unplaced {
            let known = match placeable.get(&row.cwd) {
                Some(known) => *known,
                None => {
                    let known = row.located || placeable_from_disk(&row.cwd).await;
                    placeable.insert(row.cwd.clone(), known);
                    known
                }
            };
            if known {
                missed.push(MissedSession {
                    id: row.id,
                    session_uuid: row.session_uuid,
                    machine_uuid: machine,
                    cwd: row.cwd,
                });
            }
        }
        Ok(missed)
    }

    pub async fn place_missed_session(&self, missed: &MissedSession) -> Result<bool, PersistError> {
        if self.session_is_being_placed(missed.session_uuid) {
            return Ok(false);
        }
        let Some(target) = self.missed_target(missed).await? else {
            return Ok(false);
        };
        let mut tx = self.pool().begin().await?;
        if !self.lock_still_missed(&mut tx, missed).await? {
            return Ok(false);
        }
        let placed = match target {
            Target::Location(location) => {
                move_session(&mut tx, missed.id, None, Some(location)).await?
            }
            Target::Project(project) => {
                adopt_project(&mut tx, missed.id, project, Repoint::Repair).await?
            }
        };
        tx.commit().await?;
        if placed {
            self.refresh_committed_place(missed.session_uuid).await;
        }
        Ok(placed)
    }

    async fn missed_target(&self, missed: &MissedSession) -> Result<Option<Target>, PersistError> {
        let (session, machine, cwd) = (missed.session_uuid, missed.machine_uuid, &missed.cwd);
        if let Some(expected) = self.expected_location(session, machine, cwd).await? {
            return Ok(Some(Target::Location(expected.location)));
        }
        Ok(self
            .project_without_location(session, machine, cwd)
            .await?
            .map(|(project, _)| Target::Project(project)))
    }

    async fn lock_still_missed(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        missed: &MissedSession,
    ) -> Result<bool, PersistError> {
        let locked = sqlx::query_scalar!(
            "SELECT id FROM sessions.sessions
              WHERE id = $1 AND machine_uuid = $2 AND cwd = $3
                AND location_uuid IS NULL AND project_resolution = 'unresolved'
                FOR NO KEY UPDATE SKIP LOCKED",
            missed.id,
            missed.machine_uuid,
            missed.cwd,
        )
        .fetch_optional(&mut **tx)
        .await?;
        if locked.is_none() {
            return Ok(false);
        }
        let just_registered = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM workspace.session_registrations
                               WHERE session_id = $1
                                 AND registered_at >= now() - make_interval(secs => $2)) AS "just!""#,
            missed.id,
            PLACEMENT_WAIT.as_secs_f64(),
        )
        .fetch_one(&mut **tx)
        .await?;
        Ok(!just_registered && !self.session_is_being_placed(missed.session_uuid))
    }

    pub async fn place_missed_sessions(
        &self,
        seen_since: Option<DateTime<Utc>>,
    ) -> Result<usize, PersistError> {
        let mut placed = 0;
        let mut failed = None;
        for missed in self.missed_sessions(seen_since).await? {
            match self.place_missed_session(&missed).await {
                Ok(true) => placed += 1,
                Ok(false) => {}
                Err(error) => {
                    warn_not_placed(&missed, &error);
                    failed = Some(error);
                }
            }
        }
        if placed > 0 {
            metrics::counter!(PLACED_LATE).increment(placed as u64);
            tracing::info!(
                placed,
                "placed sessions their registration left without a project"
            );
        }
        failed.map_or(Ok(placed), Err)
    }
}

pub(super) async fn place_missed_until(persist: PersistHandle, shutdown: CancellationToken) {
    shutdown
        .run_until_cancelled(place_missed_repeatedly(persist.background()))
        .await;
}

async fn place_missed_repeatedly(persist: PersistHandle) {
    metrics::counter!(PLACED_LATE).increment(0);
    let mut history_done = false;
    loop {
        let joined = persist.host_machine().is_some();
        let seen_since = history_done.then(|| Utc::now() - chrono::Duration::hours(24));
        match persist.place_missed_sessions(seen_since).await {
            Ok(_) => history_done |= joined,
            Err(error) => warn_pass_failed(&error),
        }
        tokio::time::sleep(RECONCILE_EVERY).await;
    }
}

fn warn_pass_failed(error: &PersistError) {
    tracing::warn!(%error, "the pass over sessions without a project failed; it runs again");
}

fn warn_not_placed(missed: &MissedSession, error: &PersistError) {
    tracing::warn!(
        session_id = %missed.session_uuid,
        cwd = missed.cwd,
        %error,
        "a session left without a project could not be placed; the next pass tries again"
    );
}
