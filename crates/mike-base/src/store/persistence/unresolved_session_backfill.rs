use std::collections::BTreeMap;

use serde::Serialize;
use uuid::Uuid;

use super::project_state::place::move_session;
use super::{PersistError, PersistHandle};

#[derive(Debug, Clone, Serialize)]
pub struct UnplacedSession {
    pub id: i64,
    pub session_uuid: Uuid,
    pub cwd: Option<String>,
    pub wright_location: Option<Uuid>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct BackfillReport {
    pub candidates: usize,
    pub placed: usize,
    pub by_source: BTreeMap<String, usize>,
    pub examples: Vec<(Uuid, String, String)>,
}

impl PersistHandle {
    pub async fn unplaced_local_sessions(
        &self,
        wright_project: Option<i64>,
    ) -> Result<Vec<UnplacedSession>, PersistError> {
        let Some(machine) = self.host_machine() else {
            return Ok(vec![]);
        };
        Ok(sqlx::query_as!(
            UnplacedSession,
            r#"SELECT s.id, s.session_uuid, s.cwd, main.location_uuid AS "wright_location?"
                 FROM sessions.sessions s
                 LEFT JOIN wright.investigations i ON i.session_uuid = s.session_uuid AND $2::bigint IS NOT NULL
                 LEFT JOIN LATERAL (
                   SELECT l.location_uuid FROM projects.locations l
                    WHERE l.project_id = $2::bigint AND l.machine_uuid = $1
                      AND l.parent_location_uuid IS NULL AND l.gone_at IS NULL
                    ORDER BY length(l.root_path), l.location_uuid
                    LIMIT 1
                 ) main ON i.session_uuid IS NOT NULL
                WHERE s.machine_uuid = $1
                  AND s.location_uuid IS NULL
                  AND s.project_resolution <> 'operator'
                  AND (NULLIF(s.cwd, '') IS NOT NULL OR main.location_uuid IS NOT NULL)
                ORDER BY s.id"#,
            machine,
            wright_project,
        )
        .fetch_all(self.pool())
        .await?)
    }

    pub async fn backfill_local_sessions(
        &self,
        wright_project: Option<i64>,
        execute: bool,
        examples: usize,
    ) -> Result<BackfillReport, PersistError> {
        let candidates = self.unplaced_local_sessions(wright_project).await?;
        let mut report = BackfillReport {
            candidates: candidates.len(),
            ..BackfillReport::default()
        };
        for session in &candidates {
            let Some((source, project)) = self.backfill_one(session, execute).await? else {
                continue;
            };
            report.placed += 1;
            *report.by_source.entry(source.clone()).or_default() += 1;
            if report.examples.len() < examples {
                let cwd = session.cwd.clone().unwrap_or_default();
                report.examples.push((session.session_uuid, cwd, project));
            }
        }
        Ok(report)
    }

    async fn backfill_one(
        &self,
        session: &UnplacedSession,
        execute: bool,
    ) -> Result<Option<(String, String)>, PersistError> {
        if let Some(main) = session.wright_location {
            if execute {
                let mut tx = self.pool().begin().await?;
                move_session(&mut tx, session.id, None, Some(main)).await?;
                tx.commit().await?;
            }
            return Ok(Some(("wright_engineer".to_string(), main.to_string())));
        }
        let Some(cwd) = session.cwd.as_deref() else {
            return Ok(None);
        };
        if execute {
            let placed = self.place_session(session.session_uuid, cwd).await?;
            return Ok(placed
                .filter(|placement| placement.location_uuid.is_some())
                .map(|placement| {
                    (
                        format!("{:?}", placement.source),
                        placement.project_id.to_string(),
                    )
                }));
        }
        let Some(machine) = self.host_machine() else {
            return Ok(None);
        };
        Ok(self
            .locate_path(machine, cwd)
            .await?
            .map(|found| ("location".to_string(), found.name)))
    }
}
