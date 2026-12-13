use std::path::Path;

use serde::Serialize;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::locate::location_project;
use super::sentinel_project_id;
use crate::store::persistence::session_parent::scratchpad_parent_session;
use crate::store::persistence::session_projects::{
    repoint_placed_requests, repoint_project_copies, repoint_requests,
};
use crate::store::persistence::{PersistError, PersistHandle};
use crate::workspace::checkouts::project_or_new;
use crate::workspace::git_repo::{RepoIdentity, repo_identity_bounded};
use crate::workspace::home_folder::machine_home_location;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlacementSource {
    Parent,
    Location,
    Repo,
    Home,
    ParentProject,
    Operator,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Placement {
    pub project_id: i64,
    pub location_uuid: Option<Uuid>,
    pub source: PlacementSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Expected {
    pub location: Uuid,
    pub source: PlacementSource,
}

struct SessionRow {
    id: i64,
    project_id: i64,
    location_uuid: Option<Uuid>,
    project_resolution: String,
    machine_uuid: Option<Uuid>,
}

impl SessionRow {
    fn automatic(&self) -> bool {
        self.project_resolution != "operator"
    }
}

impl PersistHandle {
    pub async fn place_session(
        &self,
        session: Uuid,
        cwd: &str,
    ) -> Result<Option<Placement>, PersistError> {
        self.place_session_with(session, cwd, Repoint::Placement)
            .await
    }

    pub(crate) async fn place_passive_session(
        &self,
        session: Uuid,
        cwd: &str,
    ) -> Result<Option<Placement>, PersistError> {
        self.place_session_with(session, cwd, Repoint::Passive(cwd))
            .await
    }

    async fn place_session_with(
        &self,
        session: Uuid,
        cwd: &str,
        how: Repoint<'_>,
    ) -> Result<Option<Placement>, PersistError> {
        let Some(machine) = self.host_machine() else {
            return Ok(None);
        };
        let Some(row) = self.session_row(session).await? else {
            return Ok(None);
        };
        if !row.automatic() {
            return Ok(Some(Placement {
                project_id: row.project_id,
                location_uuid: None,
                source: PlacementSource::Operator,
            }));
        }
        if row.machine_uuid.is_some_and(|owner| owner != machine) {
            return Ok(None);
        }
        if let Some(expected) = self.expected_location(session, machine, cwd).await? {
            return self.settle(&row, expected, how).await;
        }
        let row = self.leave_location(row, how).await?;
        self.adopt_parent_project(&row, session, cwd, how).await
    }

    async fn leave_location(
        &self,
        row: SessionRow,
        how: Repoint<'_>,
    ) -> Result<SessionRow, PersistError> {
        if row.location_uuid.is_none() {
            return Ok(row);
        }
        let mut tx = self.pool().begin().await?;
        let moved = move_session_with(&mut tx, row.id, (row.location_uuid, None), how).await?;
        tx.commit().await?;
        if !moved {
            return Ok(row);
        }
        Ok(self.session_row_by_id(row.id).await?.unwrap_or(row))
    }

    pub async fn place_session_at(
        &self,
        session: Uuid,
        location: Uuid,
    ) -> Result<Option<Placement>, PersistError> {
        let _placing = self.placing_session(session);
        let Some(row) = self.session_row(session).await? else {
            return Ok(None);
        };
        let placed = self
            .settle(
                &row,
                Expected {
                    location,
                    source: PlacementSource::Location,
                },
                Repoint::Placement,
            )
            .await?;
        self.refresh_committed_place(session).await;
        Ok(placed)
    }

    pub async fn bound_to_other_project(
        &self,
        session: Uuid,
        location: Uuid,
    ) -> Result<bool, PersistError> {
        Ok(sqlx::query_scalar!(
            r#"SELECT EXISTS (
                 SELECT 1 FROM sessions.sessions s
                   JOIN projects.locations cur ON cur.location_uuid = s.location_uuid
                   JOIN projects.projects pc ON pc.id = cur.project_id
                   JOIN projects.locations target ON target.location_uuid = $2
                   JOIN projects.projects pt ON pt.id = target.project_id
                  WHERE s.session_uuid = $1
                    AND COALESCE(pc.merged_into_id, pc.id) <> COALESCE(pt.merged_into_id, pt.id)
               ) AS "bound!""#,
            session,
            location,
        )
        .fetch_one(self.pool())
        .await?)
    }

    async fn settle(
        &self,
        row: &SessionRow,
        expected: Expected,
        how: Repoint<'_>,
    ) -> Result<Option<Placement>, PersistError> {
        let mut tx = self.pool().begin().await?;
        move_session_with(
            &mut tx,
            row.id,
            (row.location_uuid, Some(expected.location)),
            how,
        )
        .await?;
        tx.commit().await?;
        let Some(located) = location_project(self.pool(), expected.location).await? else {
            return Ok(None);
        };
        Ok(Some(Placement {
            project_id: located.project_id,
            location_uuid: Some(expected.location),
            source: expected.source,
        }))
    }

    async fn session_row_by_id(&self, id: i64) -> Result<Option<SessionRow>, PersistError> {
        Ok(sqlx::query_as!(
            SessionRow,
            "SELECT id, project_id, location_uuid, project_resolution, machine_uuid
               FROM sessions.sessions WHERE id = $1",
            id,
        )
        .fetch_optional(self.pool())
        .await?)
    }

    async fn session_row(&self, session: Uuid) -> Result<Option<SessionRow>, PersistError> {
        Ok(sqlx::query_as!(
            SessionRow,
            "SELECT id, project_id, location_uuid, project_resolution, machine_uuid
               FROM sessions.sessions WHERE session_uuid = $1",
            session,
        )
        .fetch_optional(self.pool())
        .await?)
    }

    pub async fn expected_location(
        &self,
        session: Uuid,
        machine: Uuid,
        cwd: &str,
    ) -> Result<Option<Expected>, PersistError> {
        if let Some(location) = self.parent_location(session, cwd).await? {
            return Ok(Some(Expected {
                location,
                source: PlacementSource::Parent,
            }));
        }
        let identity = repo_identity_bounded(Path::new(cwd)).await;
        if let Some(found) = self
            .checkout_location(machine, cwd, identity.as_ref())
            .await?
        {
            return Ok(Some(found));
        }
        Ok(machine_home_location(self, machine, cwd)
            .await?
            .map(|location| Expected {
                location,
                source: PlacementSource::Home,
            }))
    }

    async fn checkout_location(
        &self,
        machine: Uuid,
        cwd: &str,
        identity: Option<&RepoIdentity>,
    ) -> Result<Option<Expected>, PersistError> {
        let floor = identity.map(|identity| identity.main_root.to_string_lossy().into_owned());
        let located = |source| {
            move |found: super::LocatedPath| Expected {
                location: found.location_uuid,
                source,
            }
        };
        if let Some(found) = self
            .locate_path_within(machine, cwd, floor.as_deref())
            .await?
        {
            return Ok(Some(located(PlacementSource::Location)(found)));
        }
        let Some(identity) = identity else {
            return Ok(None);
        };
        if self.add_repo_location(machine, identity).await?
            && let Some(found) = self
                .locate_path_within(machine, cwd, floor.as_deref())
                .await?
        {
            return Ok(Some(located(PlacementSource::Repo)(found)));
        }
        Ok(self
            .locate_path(machine, cwd)
            .await?
            .map(located(PlacementSource::Location)))
    }

    async fn add_repo_location(
        &self,
        machine: Uuid,
        identity: &RepoIdentity,
    ) -> Result<bool, PersistError> {
        let Some(project) = project_or_new(self, machine, identity).await? else {
            return Ok(false);
        };
        let root = identity.checkout_root.to_string_lossy();
        let Some(location) = self.add_location(project, machine, &root).await?.location() else {
            return Ok(false);
        };
        if let Some(origin) = identity.origin_url.as_deref() {
            self.set_location_origin(location, origin).await?;
        }
        Ok(true)
    }

    async fn parent_location(
        &self,
        session: Uuid,
        cwd: &str,
    ) -> Result<Option<Uuid>, PersistError> {
        let Some(parent) = scratchpad_parent_session(cwd).filter(|parent| *parent != session)
        else {
            return Ok(None);
        };
        Ok(sqlx::query_scalar!(
            "SELECT s.location_uuid AS \"location!\" FROM sessions.sessions s
               JOIN projects.locations l ON l.location_uuid = s.location_uuid
              WHERE s.session_uuid = $1 AND l.gone_at IS NULL",
            parent,
        )
        .fetch_optional(self.pool())
        .await?)
    }

    async fn adopt_parent_project(
        &self,
        row: &SessionRow,
        session: Uuid,
        cwd: &str,
        how: Repoint<'_>,
    ) -> Result<Option<Placement>, PersistError> {
        let Some(parent) = scratchpad_parent_session(cwd).filter(|parent| *parent != session)
        else {
            return Ok(None);
        };
        let project = sqlx::query_scalar!(
            r#"SELECT COALESCE(p.merged_into_id, p.id) AS "project!"
                 FROM sessions.sessions s JOIN projects.projects p ON p.id = s.project_id
                WHERE s.session_uuid = $1 AND s.project_resolution <> 'unresolved'
                  AND p.project_path <> $2"#,
            parent,
            super::SENTINEL_PATH,
        )
        .fetch_optional(self.pool())
        .await?;
        let Some(project) = project.filter(|_| row.location_uuid.is_none()) else {
            return Ok(None);
        };
        let mut tx = self.pool().begin().await?;
        let adopted = adopt_project(&mut tx, row.id, project, how).await?;
        tx.commit().await?;
        Ok(adopted.then_some(Placement {
            project_id: project,
            location_uuid: None,
            source: PlacementSource::ParentProject,
        }))
    }
}

struct LockedSession {
    project_id: i64,
    location_uuid: Option<Uuid>,
    project_resolution: String,
}

async fn lock_session(
    tx: &mut Transaction<'_, Postgres>,
    session_id: i64,
    how: Repoint<'_>,
) -> Result<Option<LockedSession>, PersistError> {
    let locked = sqlx::query_as!(
        LockedSession,
        "SELECT project_id, location_uuid, project_resolution
           FROM sessions.sessions WHERE id = $1 FOR NO KEY UPDATE",
        session_id,
    )
    .fetch_optional(&mut **tx)
    .await?;
    if let Repoint::Passive(cwd) = how
        && sqlx::query_scalar!(
            "SELECT session_id FROM workspace.session_registrations
              WHERE session_id = $1 AND registered_via = 'passive' AND cwd = $2
                AND released_at IS NULL FOR UPDATE",
            session_id,
            cwd,
        )
        .fetch_optional(&mut **tx)
        .await?
        .is_none()
    {
        return Ok(None);
    }
    Ok(locked)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Repoint<'a> {
    Placement,
    Passive(&'a str),
    Repair,
}

async fn repoint(
    tx: &mut Transaction<'_, Postgres>,
    session_id: i64,
    project_id: i64,
    how: Repoint<'_>,
) -> Result<(), PersistError> {
    match how {
        Repoint::Placement | Repoint::Passive(_) => {
            repoint_placed_requests(tx, session_id, project_id).await?;
        }
        Repoint::Repair => repoint_requests(tx, session_id, project_id).await?,
    }
    repoint_project_copies(tx, session_id, project_id).await?;
    Ok(())
}

pub async fn move_session(
    tx: &mut Transaction<'_, Postgres>,
    session_id: i64,
    expected: Option<Uuid>,
    winner: Option<Uuid>,
) -> Result<bool, PersistError> {
    move_session_with(tx, session_id, (expected, winner), Repoint::Repair).await
}

async fn move_session_with(
    tx: &mut Transaction<'_, Postgres>,
    session_id: i64,
    (expected, winner): (Option<Uuid>, Option<Uuid>),
    how: Repoint<'_>,
) -> Result<bool, PersistError> {
    let Some(locked) = lock_session(tx, session_id, how).await? else {
        return Ok(false);
    };
    let automatic = locked.project_resolution != "operator";
    if !automatic || locked.location_uuid != expected {
        return Ok(false);
    }
    let (project_id, resolution) = match winner {
        Some(location) => match location_project(&mut **tx, location).await? {
            Some(found) => (found.project_id, "location"),
            None => return Ok(false),
        },
        None => (sentinel_project_id(&mut **tx).await?, "unresolved"),
    };
    if locked.location_uuid == winner
        && locked.project_id == project_id
        && locked.project_resolution == resolution
    {
        return Ok(false);
    }
    if let Some(location) = winner {
        crate::store::persistence::session_tree::place::take_location_machine(
            tx, session_id, location,
        )
        .await?;
    }
    sqlx::query!(
        "UPDATE sessions.sessions SET location_uuid = $2, project_id = $3, project_resolution = $4
          WHERE id = $1",
        session_id,
        winner,
        project_id,
        resolution,
    )
    .execute(&mut **tx)
    .await?;
    if locked.project_id != project_id {
        repoint(tx, session_id, project_id, how).await?;
    }
    Ok(true)
}

async fn adopt_project(
    tx: &mut Transaction<'_, Postgres>,
    session_id: i64,
    project_id: i64,
    how: Repoint<'_>,
) -> Result<bool, PersistError> {
    let Some(locked) = lock_session(tx, session_id, how).await? else {
        return Ok(false);
    };
    if locked.project_resolution == "operator" || locked.location_uuid.is_some() {
        return Ok(false);
    }
    if locked.project_id == project_id {
        return Ok(true);
    }
    sqlx::query!(
        "UPDATE sessions.sessions SET project_id = $2, project_resolution = 'git' WHERE id = $1",
        session_id,
        project_id,
    )
    .execute(&mut **tx)
    .await?;
    repoint(tx, session_id, project_id, how).await?;
    Ok(true)
}
