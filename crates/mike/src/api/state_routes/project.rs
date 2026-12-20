use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{Duration, Utc};
use serde::Serialize;
use sqlx::PgPool;
use uuid::Uuid;

use super::project_review::{ProjectReview, project_review};
use super::project_work::{ProjectWork, project_work};
use crate::state::AppState;
use crate::store::persistence::project_state::{ProjectState, Selection};

const SESSION_WINDOW_DAYS: i64 = 30;

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub(crate) struct LocationSessions {
    pub location_uuid: Uuid,
    pub sessions: i64,
    pub live_sessions: i64,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct BreakdownRow {
    pub bucket: String,
    pub reason: String,
    pub sessions: i64,
}

#[derive(Debug, Serialize)]
pub(crate) struct MachineBreakdown {
    pub machine_uuid: Uuid,
    pub machine_name: String,
    pub rows: Vec<BreakdownRow>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ProjectStateAnswer {
    pub project: ProjectState,
    pub sessions_by_location: Vec<LocationSessions>,
    pub window_days: i64,
    pub placement_by_machine: Vec<MachineBreakdown>,
    pub work: Vec<ProjectWork>,
    pub review: ProjectReview,
}

async fn sessions_by_location(
    pool: &PgPool,
    locations: &[Uuid],
) -> sqlx::Result<Vec<LocationSessions>> {
    sqlx::query_as(
        "SELECT s.location_uuid AS location_uuid, count(*) AS sessions,
                count(*) FILTER (WHERE l.lifecycle <> 'ended') AS live_sessions
           FROM sessions.sessions s
           JOIN sessions.session_lifecycle l ON l.session_id = s.id
          WHERE s.location_uuid = ANY($1) AND s.last_seen > now() - make_interval(days => $2)
          GROUP BY s.location_uuid ORDER BY s.location_uuid",
    )
    .bind(locations)
    .bind(SESSION_WINDOW_DAYS as i32)
    .fetch_all(pool)
    .await
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct MachineRow {
    machine_uuid: Uuid,
    bucket: String,
    reason: String,
    sessions: i64,
}

async fn placement(
    pool: &PgPool,
    machines: BTreeMap<Uuid, String>,
) -> sqlx::Result<Vec<MachineBreakdown>> {
    let until = Utc::now();
    let since = until - Duration::days(SESSION_WINDOW_DAYS);
    let ids: Vec<Uuid> = machines.keys().copied().collect();
    let rows: Vec<MachineRow> = sqlx::query_as(
        "SELECT m.machine_uuid, b.bucket, b.reason, b.sessions
           FROM unnest($1::uuid[]) AS m(machine_uuid),
                LATERAL projects.unresolved_breakdown(m.machine_uuid, $2, $3) AS b
          ORDER BY m.machine_uuid, b.bucket, b.reason",
    )
    .bind(&ids)
    .bind(since)
    .bind(until)
    .fetch_all(pool)
    .await?;
    Ok(machines
        .into_iter()
        .map(|(machine_uuid, machine_name)| MachineBreakdown {
            machine_uuid,
            machine_name,
            rows: rows
                .iter()
                .filter(|row| row.machine_uuid == machine_uuid)
                .map(|row| BreakdownRow {
                    bucket: row.bucket.clone(),
                    reason: row.reason.clone(),
                    sessions: row.sessions,
                })
                .collect(),
        })
        .collect())
}

fn refused(selection: Selection) -> Response {
    match selection {
        Selection::Unknown { near } => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "near": near })),
        )
            .into_response(),
        Selection::Ambiguous { candidates } => (
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "candidates": candidates })),
        )
            .into_response(),
        Selection::Db(error) => {
            tracing::warn!(%error, "get_project_state: select_project failed");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

pub(crate) async fn get_project_state(
    State(state): State<AppState>,
    Path(selector): Path<String>,
) -> Response {
    let Some(persist) = state.persist() else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let project = match persist
        .select_project(&selector, persist.host_machine())
        .await
    {
        Ok(project) => project,
        Err(selection) => return refused(selection),
    };
    let live: Vec<_> = project
        .locations
        .iter()
        .filter(|l| l.gone_at.is_none())
        .collect();
    let location_ids: Vec<Uuid> = project.locations.iter().map(|l| l.location_uuid).collect();
    let machines: BTreeMap<Uuid, String> = live
        .iter()
        .map(|l| (l.machine_uuid, l.machine_name.clone()))
        .collect();
    let pool = persist.pool();
    let read: sqlx::Result<_> = tokio::try_join!(
        sessions_by_location(pool, &location_ids),
        placement(pool, machines),
        project_work(pool, project.id),
        project_review(pool, project.id)
    );
    match read {
        Ok((sessions_by_location, placement_by_machine, work, review)) => {
            Json(ProjectStateAnswer {
                project,
                sessions_by_location,
                window_days: SESSION_WINDOW_DAYS,
                placement_by_machine,
                work,
                review,
            })
            .into_response()
        }
        Err(error) => {
            tracing::warn!(%error, "get_project_state: read failed");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}
