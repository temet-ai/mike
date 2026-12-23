use std::collections::HashMap;

use serde::Serialize;
use uuid::Uuid;

use super::place::{PlacementSource, move_session};
use crate::store::persistence::{PersistError, PersistHandle};

pub const BATCH_REQUEST_ROWS: i64 = 2_000;
pub const BATCH_SESSIONS: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Move {
    pub session_id: i64,
    pub expected: Option<Uuid>,
    pub winner: Option<Uuid>,
    pub request_rows: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ReplaceReport {
    pub proposed: usize,
    pub moved: usize,
    pub unresolved: usize,
    pub transactions: usize,
}

pub fn batches(moves: Vec<Move>) -> Vec<Vec<Move>> {
    let mut out: Vec<Vec<Move>> = Vec::new();
    let mut rows = 0_i64;
    for next in moves {
        let full = out.last().is_none_or(|batch| {
            batch.len() >= BATCH_SESSIONS
                || (!batch.is_empty() && rows + next.request_rows > BATCH_REQUEST_ROWS)
        });
        if full {
            out.push(Vec::new());
            rows = 0;
        }
        rows += next.request_rows;
        if let Some(batch) = out.last_mut() {
            batch.push(next);
        }
    }
    out
}

struct Candidate {
    id: i64,
    location_uuid: Option<Uuid>,
}

impl PersistHandle {
    pub async fn replace_under_location(
        &self,
        location: Uuid,
    ) -> Result<ReplaceReport, PersistError> {
        let Some(machine) = self.host_machine() else {
            return Ok(ReplaceReport::default());
        };
        let owned = sqlx::query_scalar!(
            "SELECT machine_uuid = $2 AS \"owned!\" FROM projects.locations WHERE location_uuid = $1",
            location,
            machine,
        )
        .fetch_optional(self.pool())
        .await?;
        if owned != Some(true) {
            return Ok(ReplaceReport::default());
        }
        let report = self.replace_sessions_under(location, machine).await?;
        sqlx::query!(
            "UPDATE projects.locations SET replacement_done_at = now() WHERE location_uuid = $1",
            location
        )
        .execute(self.pool())
        .await?;
        Ok(report)
    }

    async fn replace_sessions_under(
        &self,
        location: Uuid,
        machine: Uuid,
    ) -> Result<ReplaceReport, PersistError> {
        let candidates = self.candidates_under(location, machine).await?;
        let moves = self
            .with_request_rows(
                candidates
                    .into_iter()
                    .map(|c| (c.id, c.location_uuid, Some(location)))
                    .collect(),
            )
            .await?;
        self.apply_moves(moves).await
    }

    async fn candidates_under(
        &self,
        location: Uuid,
        machine: Uuid,
    ) -> Result<Vec<Candidate>, PersistError> {
        Ok(sqlx::query_as!(
            Candidate,
            r#"WITH target AS (
                 SELECT rtrim(l.root_path, '/') AS root, COALESCE(p.merged_into_id, p.id) AS project_id
                   FROM projects.locations l JOIN projects.projects p ON p.id = l.project_id
                  WHERE l.location_uuid = $1
               ), candidates AS MATERIALIZED (
               SELECT s.id, s.location_uuid, s.cwd
                 FROM sessions.sessions s, target t
                WHERE s.machine_uuid = $2
                  AND projects.session_is_automatic(s.project_resolution, s.location_uuid)
                  AND s.cwd IS NOT NULL
                  AND (rtrim(s.cwd, '/') = t.root OR starts_with(rtrim(s.cwd, '/'), t.root || '/'))
                  AND (s.location_uuid IS DISTINCT FROM $1 OR s.project_id IS DISTINCT FROM t.project_id)
               ), folders AS MATERIALIZED (
                 SELECT DISTINCT cwd FROM candidates
               ), held AS MATERIALIZED (
                 SELECT cwd FROM folders WHERE projects.deepest_location($2, cwd) = $1
               )
               SELECT c.id AS "id!", c.location_uuid AS "location_uuid?"
                 FROM candidates c JOIN held h ON h.cwd = c.cwd
                ORDER BY c.id"#,
            location,
            machine,
        )
        .fetch_all(self.pool())
        .await?)
    }

    pub(crate) async fn with_request_rows(
        &self,
        planned: Vec<(i64, Option<Uuid>, Option<Uuid>)>,
    ) -> Result<Vec<Move>, PersistError> {
        let ids: Vec<i64> = planned.iter().map(|(id, _, _)| *id).collect();
        let counts: HashMap<i64, i64> = sqlx::query!(
            r#"SELECT session_id AS "session_id!", count(*) AS "rows!"
                 FROM requests.requests WHERE session_id = ANY($1) GROUP BY session_id"#,
            &ids,
        )
        .fetch_all(self.pool())
        .await?
        .into_iter()
        .map(|row| (row.session_id, row.rows))
        .collect();
        Ok(planned
            .into_iter()
            .map(|(session_id, expected, winner)| Move {
                session_id,
                expected,
                winner,
                request_rows: counts.get(&session_id).copied().unwrap_or(0),
            })
            .collect())
    }

    pub(crate) async fn apply_moves(
        &self,
        moves: Vec<Move>,
    ) -> Result<ReplaceReport, PersistError> {
        let mut report = ReplaceReport {
            proposed: moves.len(),
            ..ReplaceReport::default()
        };
        for batch in batches(moves) {
            let mut tx = self.pool().begin().await?;
            for planned in &batch {
                if move_session(
                    &mut tx,
                    planned.session_id,
                    planned.expected,
                    planned.winner,
                )
                .await?
                {
                    report.moved += 1;
                    report.unresolved += usize::from(planned.winner.is_none());
                }
            }
            tx.commit().await?;
            report.transactions += 1;
        }
        if report.moved > 0 {
            sqlx::query_scalar!(r#"SELECT work.threads_follow_sessions() AS "threads!""#)
                .fetch_one(self.pool())
                .await?;
        }
        Ok(report)
    }

    pub async fn resume_pending_replacements(&self) -> Result<usize, PersistError> {
        let Some(machine) = self.host_machine() else {
            return Ok(0);
        };
        let mut done = 0;
        loop {
            let mut claim = self.pool().begin().await?;
            let pending = sqlx::query_scalar!(
                "SELECT location_uuid FROM projects.locations
                  WHERE machine_uuid = $1 AND replacement_done_at IS NULL
                  ORDER BY created_at
                  LIMIT 1 FOR NO KEY UPDATE SKIP LOCKED",
                machine,
            )
            .fetch_optional(&mut *claim)
            .await?;
            let Some(location) = pending else {
                claim.commit().await?;
                return Ok(done);
            };
            self.replace_sessions_under(location, machine).await?;
            sqlx::query!(
                "UPDATE projects.locations SET replacement_done_at = now() WHERE location_uuid = $1",
                location
            )
            .execute(&mut *claim)
            .await?;
            claim.commit().await?;
            done += 1;
        }
    }

    pub async fn replace_local_sessions(
        &self,
        execute: bool,
    ) -> Result<ReplaceReport, PersistError> {
        let Some(machine) = self.host_machine() else {
            return Ok(ReplaceReport::default());
        };
        let stale = self.stale_placements(machine).await?;
        let mut planned = Vec::with_capacity(stale.len());
        for row in &stale {
            let winner = match row.expected {
                Some(location) => Some(location),
                None if execute => {
                    self.fresh_expected(row.session_uuid, machine, row.cwd.as_deref())
                        .await?
                }
                None => None,
            };
            planned.push((row.id, row.location_uuid, winner));
        }
        if !execute {
            return Ok(ReplaceReport {
                proposed: planned.len(),
                unresolved: planned
                    .iter()
                    .filter(|(_, _, winner)| winner.is_none())
                    .count(),
                ..ReplaceReport::default()
            });
        }
        let moves = self.with_request_rows(planned).await?;
        let report = self.apply_moves(moves).await?;
        sqlx::query!(
            "UPDATE projects.locations SET replacement_done_at = now()
              WHERE machine_uuid = $1 AND replacement_done_at IS NULL",
            machine
        )
        .execute(self.pool())
        .await?;
        Ok(report)
    }

    async fn fresh_expected(
        &self,
        session: Uuid,
        machine: Uuid,
        cwd: Option<&str>,
    ) -> Result<Option<Uuid>, PersistError> {
        let Some(cwd) = cwd else {
            return Ok(None);
        };
        Ok(self
            .expected_location(session, machine, cwd)
            .await?
            .filter(|expected| expected.source != PlacementSource::Operator)
            .map(|expected| expected.location))
    }
}

#[cfg(test)]
#[path = "replace_tests.rs"]
mod tests;
