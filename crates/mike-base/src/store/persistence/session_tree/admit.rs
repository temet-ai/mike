use sqlx::PgConnection;
use uuid::Uuid;

use crate::session_state::FirstSight;
use crate::store::persistence::flow_capture_admission::{
    FLOW_HOOK_EVENT_NAME, FLOW_PRODUCER, FLOW_START_SOURCE_LIVE, capture_admits,
};
use crate::store::persistence::session_state::first_sight::{self, AdmittedFacts};
use crate::store::persistence::{PersistError, PersistHandle};
use crate::workspace::RegisteredVia;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SightedVia {
    Capture,
    Snapshot,
    Registration(RegisteredVia),
    Runtime,
    Notebook,
    Dispatch,
    ClientReport,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sighting {
    pub session_uuid: Uuid,
    pub machine_uuid: Uuid,
    pub project_id: Option<i64>,
    pub cwd: Option<String>,
    pub via: SightedVia,
    pub admits: bool,
    pub first: FirstSight,
}

impl Sighting {
    #[must_use]
    pub fn with_cwd(mut self, cwd: Option<&str>) -> Self {
        self.cwd = cwd.filter(|cwd| !cwd.trim().is_empty()).map(str::to_owned);
        self
    }

    #[must_use]
    pub fn with_project(mut self, project_id: Option<i64>) -> Self {
        self.project_id = project_id;
        self
    }

    #[must_use]
    pub fn with_first_sight(mut self, first: FirstSight) -> Self {
        self.first = first;
        self
    }

    #[must_use]
    pub fn with_message_count(mut self, message_count: Option<i32>) -> Self {
        self.admits = capture_admits(message_count);
        self
    }
}

#[must_use]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Admission {
    pub(crate) placement_revision: i64,
    pub(crate) canonical_project: Option<i64>,
    pub session_id: i64,
    pub project_id: i64,
    pub machine_uuid: Option<Uuid>,
    pub location_uuid: Option<Uuid>,
    pub root_path: Option<String>,
    pub resolution: String,
    pub created: bool,
}

impl Admission {
    pub fn ids(&self) -> (i64, i64) {
        (self.session_id, self.project_id)
    }

    pub fn needs_placement(&self) -> bool {
        self.resolution != "operator"
    }
}

impl PersistHandle {
    pub fn session_machine(&self, session: Uuid) -> Result<Uuid, PersistError> {
        self.host_machine()
            .ok_or(PersistError::HostMachineNotJoined(session))
    }

    pub fn sighting(&self, session: Uuid, via: SightedVia) -> Result<Sighting, PersistError> {
        Ok(Sighting {
            session_uuid: session,
            machine_uuid: self.session_machine(session)?,
            project_id: None,
            cwd: None,
            via,
            admits: false,
            first: FirstSight::default(),
        })
    }

    pub fn sighting_of(&self, session: &str, via: SightedVia) -> Result<Sighting, PersistError> {
        let uuid = session
            .parse::<Uuid>()
            .map_err(|_| PersistError::InvalidSessionId(session.to_owned()))?;
        self.sighting(uuid, via)
    }
}

struct Existing {
    placement_revision: i64,
    canonical_project: Option<i64>,
    id: i64,
    project_id: i64,
    machine_uuid: Option<Uuid>,
    location_uuid: Option<Uuid>,
    root_path: Option<String>,
    project_resolution: String,
    cwd: Option<String>,
    kind_rule: Option<String>,
    launcher_rule: Option<String>,
    seat_role: Option<String>,
    client: Option<String>,
    client_version: Option<String>,
    permission_mode: Option<String>,
    parent_session_id: Option<i64>,
}

impl Existing {
    fn facts(&self) -> AdmittedFacts {
        AdmittedFacts {
            cwd: self.cwd.clone(),
            kind_rule: self.kind_rule.clone(),
            launcher_rule: self.launcher_rule.clone(),
            seat_role: self.seat_role.clone(),
            client: self.client.clone(),
            client_version: self.client_version.clone(),
            permission_mode: self.permission_mode.clone(),
            parent_session_id: self.parent_session_id,
        }
    }

    fn admission(self, created: bool) -> Admission {
        Admission {
            session_id: self.id,
            placement_revision: self.placement_revision,
            canonical_project: self.canonical_project,
            project_id: self.project_id,
            machine_uuid: self.machine_uuid,
            location_uuid: self.location_uuid,
            root_path: self.root_path,
            resolution: self.project_resolution,
            created,
        }
    }
}

pub async fn admit(
    conn: &mut PgConnection,
    sighting: &Sighting,
) -> Result<Admission, PersistError> {
    if let Some(existing) = existing(conn, sighting.session_uuid).await? {
        return complete(conn, existing, sighting).await;
    }
    if insert(conn, sighting).await? {
        let created = existing(conn, sighting.session_uuid)
            .await?
            .ok_or_else(|| {
                PersistError::DataInvariant(
                    "an admitted session row vanished in its own transaction".into(),
                )
            })?;
        let facts = created.facts();
        let admission = created.admission(true);
        first_sight::apply(conn, &admission, &facts, sighting).await?;
        return Ok(admission);
    }
    let raced = existing(conn, sighting.session_uuid)
        .await?
        .ok_or_else(|| {
            PersistError::DataInvariant("a concurrent session sighting left no row".into())
        })?;
    complete(conn, raced, sighting).await
}

pub(super) async fn read_admission(
    persist: &PersistHandle,
    session: Uuid,
    created: bool,
) -> Result<Option<Admission>, PersistError> {
    let mut conn = persist.pool().acquire().await?;
    Ok(existing(&mut conn, session)
        .await?
        .map(|row| row.admission(created)))
}

async fn existing(
    conn: &mut PgConnection,
    session: Uuid,
) -> Result<Option<Existing>, PersistError> {
    Ok(sqlx::query_as!(
        Existing,
        r#"SELECT s.id, s.project_id, s.machine_uuid, s.location_uuid, s.placement_revision,
                  CASE WHEN p.project_path <> $2 THEN COALESCE(p.merged_into_id,p.id) END AS canonical_project,
                  l.root_path AS "root_path?", s.project_resolution,
                  s.cwd, s.kind_rule, s.launcher_rule, s.seat_role, s.client, s.client_version, s.permission_mode,
                  s.parent_session_id
             FROM sessions.sessions s
             JOIN projects.projects p ON p.id = s.project_id
             LEFT JOIN projects.locations l ON l.location_uuid = s.location_uuid
            WHERE s.session_uuid = $1"#,
        session,
        crate::store::persistence::SENTINEL_PROJECT_PATH,
    )
    .fetch_optional(conn)
    .await?)
}

async fn insert(conn: &mut PgConnection, sighting: &Sighting) -> Result<bool, PersistError> {
    let inserted = sqlx::query_scalar!(
        r#"INSERT INTO sessions.sessions
                (session_uuid, project_id, machine_uuid, cwd, first_seen, last_seen,
                 flow_capture_version, flow_admitted_at, flow_producer,
                 flow_hook_event_name, flow_start_source)
           VALUES ($1, COALESCE($2, projects.sentinel_id()), $3, $4, NOW(), NOW(),
                   CASE WHEN $5 THEN 1 END,
                   CASE WHEN $5 THEN clock_timestamp() END,
                   CASE WHEN $5 THEN $6 END,
                   CASE WHEN $5 THEN $7 END,
                   CASE WHEN $5 THEN $8 END)
           ON CONFLICT (session_uuid) DO NOTHING
           RETURNING id"#,
        sighting.session_uuid,
        sighting.project_id,
        sighting.machine_uuid,
        sighting.cwd.as_deref(),
        sighting.admits,
        FLOW_PRODUCER,
        FLOW_HOOK_EVENT_NAME,
        FLOW_START_SOURCE_LIVE,
    )
    .fetch_optional(conn)
    .await?;
    Ok(inserted.is_some())
}

async fn complete(
    conn: &mut PgConnection,
    mut row: Existing,
    sighting: &Sighting,
) -> Result<Admission, PersistError> {
    let fills_cwd = row.cwd.is_none() && sighting.cwd.is_some();
    if row.machine_uuid.is_none() || fills_cwd {
        sqlx::query_scalar!(
            "UPDATE sessions.sessions s
                SET machine_uuid = COALESCE(s.machine_uuid,
                                            (SELECT l.machine_uuid FROM projects.locations l
                                              WHERE l.location_uuid = s.location_uuid),
                                            $2),
                    cwd = COALESCE(s.cwd, $3)
              WHERE s.id = $1
                AND (s.machine_uuid IS NULL OR (s.cwd IS NULL AND $3::text IS NOT NULL))
          RETURNING s.machine_uuid",
            row.id,
            sighting.machine_uuid,
            sighting.cwd.as_deref(),
        )
        .fetch_optional(&mut *conn)
        .await?;
        row = existing(conn, sighting.session_uuid)
            .await?
            .ok_or_else(|| {
                PersistError::DataInvariant(
                    "session disappeared during placement completion".into(),
                )
            })?;
    }
    let facts = row.facts();
    let admission = row.admission(false);
    first_sight::apply(conn, &admission, &facts, sighting).await?;
    Ok(admission)
}
