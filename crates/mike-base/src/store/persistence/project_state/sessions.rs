use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionLine {
    pub session_uuid: Uuid,
    pub last_seen: DateTime<Utc>,
    pub cwd: Option<String>,
    pub resolution: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocationSessions {
    pub location_uuid: Option<Uuid>,
    pub machine: Option<String>,
    pub root: Option<String>,
    pub total: i64,
    pub recent: Vec<SessionLine>,
}

struct Row {
    location_uuid: Option<Uuid>,
    machine: Option<String>,
    root: Option<String>,
    total: i64,
    session_uuid: Uuid,
    last_seen: DateTime<Utc>,
    cwd: Option<String>,
    resolution: String,
}

impl PersistHandle {
    pub async fn sessions_by_location(
        &self,
        project_id: i64,
        per_location: i64,
    ) -> Result<Vec<LocationSessions>, PersistError> {
        let rows = sqlx::query_as!(
            Row,
            r#"WITH ranked AS (
                 SELECT s.location_uuid, s.session_uuid, s.last_seen, s.cwd,
                        s.project_resolution AS resolution,
                        count(*) OVER (PARTITION BY s.location_uuid) AS total,
                        row_number() OVER (PARTITION BY s.location_uuid ORDER BY s.last_seen DESC) AS n
                   FROM sessions.sessions s
                  WHERE s.project_id = $1
               )
               SELECT r.location_uuid, m.name AS "machine?", l.root_path AS "root?",
                      r.total AS "total!", r.session_uuid, r.last_seen, r.cwd, r.resolution
                 FROM ranked r
                 LEFT JOIN projects.locations l ON l.location_uuid = r.location_uuid
                 LEFT JOIN projects.machines m ON m.machine_uuid = l.machine_uuid
                WHERE r.n <= $2
                ORDER BY l.root_path NULLS LAST, r.location_uuid, r.last_seen DESC"#,
            project_id,
            per_location,
        )
        .fetch_all(self.pool())
        .await?;
        let mut groups: Vec<LocationSessions> = Vec::new();
        for row in rows {
            let line = SessionLine {
                session_uuid: row.session_uuid,
                last_seen: row.last_seen,
                cwd: row.cwd,
                resolution: row.resolution,
            };
            match groups.last_mut() {
                Some(group) if group.location_uuid == row.location_uuid => group.recent.push(line),
                _ => groups.push(LocationSessions {
                    location_uuid: row.location_uuid,
                    machine: row.machine,
                    root: row.root,
                    total: row.total,
                    recent: vec![line],
                }),
            }
        }
        Ok(groups)
    }
}
