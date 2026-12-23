use chrono::{DateTime, Utc};
use sqlx::PgPool;
use uuid::Uuid;

use super::{ProjectDetailHead, ProjectListRow};
use crate::store::persistence::PersistError;

#[derive(Debug)]
pub struct ProjectLocationRow {
    pub location_uuid: Uuid,
    pub machine_uuid: Uuid,
    pub machine_name: String,
    pub root_path: String,
    pub last_seen: DateTime<Utc>,
}

pub async fn find_project_id_by_uuid(
    pool: &PgPool,
    project_uuid: Uuid,
) -> Result<Option<i64>, PersistError> {
    let id = sqlx::query_scalar!(
        "SELECT id FROM projects.projects WHERE project_uuid = $1 AND id <> projects.sentinel_id()",
        project_uuid,
    )
    .fetch_optional(pool)
    .await?;
    Ok(id)
}

pub async fn fetch_project_row(
    pool: &PgPool,
    project_id: i64,
) -> Result<Option<ProjectDetailHead>, PersistError> {
    let row = sqlx::query!(
        r#"SELECT
             p.id AS "project_id!",
             p.project_uuid AS "project_uuid!",
             p.project_path AS "project_path!",
             COALESCE(sess_agg.session_count, 0) AS "session_count!",
             COALESCE(req_agg.request_count, 0)  AS "request_count!",
             p.first_seen AS "first_seen!",
             p.last_seen AS "last_seen!",
             p.pinned AS "pinned!",
             p.ttl_override,
             p.pin_created_at,
             p.ttl_override_set_at,
             p.custom_name,
             p.display_name AS "display_name!",
             place.root_path AS "root_path?",
             COALESCE(home.name, place.machine_name) AS "machine_name?",
             home.machine_uuid AS "home_of?"
         FROM projects.projects p
         LEFT JOIN projects.machines home ON p.project_path = 'machine:' || home.machine_uuid
         LEFT JOIN (
             SELECT l.project_id, l.root_path, m.name AS machine_name
             FROM projects.locations l
             JOIN projects.machines m ON m.machine_uuid = l.machine_uuid
             WHERE l.project_id = $1
             ORDER BY l.gone_at IS NOT NULL, l.parent_location_uuid IS NOT NULL,
                      l.last_seen DESC, l.location_uuid
             LIMIT 1
         ) place ON place.project_id = p.id
         LEFT JOIN (
             SELECT project_id, COUNT(*) AS session_count
             FROM sessions.sessions
             WHERE project_id = $1
             GROUP BY project_id
         ) sess_agg ON sess_agg.project_id = p.id
         LEFT JOIN (
             SELECT s.project_id, COUNT(r.id) AS request_count
             FROM sessions.sessions s
             JOIN requests.requests r ON r.session_id = s.id
             WHERE s.project_id = $1
             GROUP BY s.project_id
         ) req_agg ON req_agg.project_id = p.id
         WHERE p.id = $1 AND p.id <> projects.sentinel_id()"#,
        project_id,
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| ProjectDetailHead {
        project: ProjectListRow {
            project_id: r.project_id,
            project_uuid: r.project_uuid,
            project_path: r.project_path,
            first_seen: r.first_seen,
            last_seen: r.last_seen,
            pinned: r.pinned,
            ttl_override: r.ttl_override,
            pin_created_at: r.pin_created_at,
            ttl_override_set_at: r.ttl_override_set_at,
            custom_name: r.custom_name,
            display_name: r.display_name,
            root_path: r.root_path,
            machine_name: r.machine_name,
            home_of: r.home_of,
        },
        session_count: r.session_count,
        request_count: r.request_count,
    }))
}

pub async fn list_project_location_rows(
    pool: &PgPool,
    project_id: i64,
) -> Result<Vec<ProjectLocationRow>, PersistError> {
    let rows = sqlx::query_as!(
        ProjectLocationRow,
        "SELECT l.location_uuid, l.machine_uuid, m.name AS machine_name, l.root_path, l.last_seen
         FROM projects.locations l
         JOIN projects.machines m ON m.machine_uuid = l.machine_uuid
         WHERE l.project_id = $1
         ORDER BY m.name, l.root_path, l.location_uuid",
        project_id,
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}
