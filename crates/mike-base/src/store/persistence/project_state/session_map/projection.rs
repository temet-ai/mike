use std::time::Instant;

use uuid::Uuid;

use super::{CAPACITY, Placement, RequestPlace, SessionPlaceMap};
use crate::store::persistence::{PersistError, PersistHandle};

type Row = (Uuid, Option<RequestPlace>);
type Ticket = (Uuid, u64);

#[derive(Clone, Copy)]
pub(super) struct Snapshot {
    pub revision: i64,
    pub placement: Placement,
}

impl Snapshot {
    pub fn missing(placement: Placement) -> Self {
        Self {
            revision: -1,
            placement,
        }
    }
}

pub(super) fn result(rows: &[(Uuid, Snapshot)], id: Uuid) -> Snapshot {
    rows.iter()
        .find(|row| row.0 == id)
        .map(|row| row.1)
        .unwrap_or_else(|| Snapshot::missing(Placement::Absent))
}

impl PersistHandle {
    pub async fn session_projects_of(&self, sessions: &[Uuid]) -> Result<Vec<Row>, PersistError> {
        Ok(self
            .placement_snapshots(sessions)
            .await?
            .into_iter()
            .map(|(id, snapshot)| (id, snapshot.placement.place()))
            .collect())
    }

    pub(super) async fn placement_snapshots(
        &self,
        sessions: &[Uuid],
    ) -> Result<Vec<(Uuid, Snapshot)>, PersistError> {
        Ok(sqlx::query!(
            r#"SELECT s.session_uuid, s.placement_revision,
                      CASE WHEN p.project_path = $2 OR s.project_resolution = 'unresolved' THEN NULL
                           ELSE COALESCE(p.merged_into_id, p.id) END AS project_id,
                      s.location_uuid
                 FROM sessions.sessions s JOIN projects.projects p ON p.id = s.project_id
                WHERE s.session_uuid = ANY($1)"#,
            sessions,
            super::super::SENTINEL_PATH,
        )
        .fetch_all(self.pool())
        .await?
        .into_iter()
        .map(|row| {
            let placement = row.project_id.map_or(Placement::Unresolved, |project_id| {
                Placement::Resolved(RequestPlace {
                    project_id,
                    location_uuid: row.location_uuid,
                })
            });
            (
                row.session_uuid,
                Snapshot {
                    revision: row.placement_revision,
                    placement,
                },
            )
        })
        .collect())
    }

    async fn recent_sessions(&self) -> Result<Vec<Uuid>, PersistError> {
        let machine = self.host_machine().ok_or_else(|| {
            PersistError::DataInvariant("placement seed awaits machine join".into())
        })?;
        Ok(sqlx::query_scalar!(
            "SELECT session_uuid FROM sessions.sessions
              WHERE machine_uuid = $1 AND last_seen >= now() - interval '24 hours'
              ORDER BY last_seen DESC, id LIMIT $2",
            machine,
            CAPACITY as i64,
        )
        .fetch_all(self.background_pool())
        .await?)
    }

    pub(crate) async fn refresh_committed_place(&self, id: Uuid) {
        let map = self.session_place_map();
        map.forget(&id.to_string());
        let deadline = tokio::time::Instant::now() + crate::state_store::REQUEST_PRIME_BUDGET;
        map.resolve(Some(self), &id.to_string(), deadline).await;
    }
}

impl SessionPlaceMap {
    pub(in super::super) async fn seed(&self, persist: &PersistHandle) -> Result<(), PersistError> {
        let started = Instant::now();
        let ids = persist.recent_sessions().await?;
        let mut tickets = Vec::with_capacity(ids.len());
        for id in ids {
            let mut shard = self.entries.shard(id);
            if shard.find(id).is_none() && shard.has_space() {
                tickets.push((id, shard.replace(id, &self.entries.count).token));
            }
        }
        self.refresh(&persist.background(), &tickets).await?;
        metrics::gauge!("mike_placement_seed_seconds").set(started.elapsed().as_secs_f64());
        metrics::gauge!("mike_placement_storage_bytes").set(self.resident_bytes() as f64);
        self.report();
        Ok(())
    }

    pub(in super::super) fn invalidate(&self, sessions: &[String]) -> Vec<Ticket> {
        sessions
            .iter()
            .filter_map(|session| {
                let key = Uuid::parse_str(session).ok()?;
                self.entries
                    .shard(key)
                    .invalidate(key)
                    .map(|token| (key, token))
            })
            .collect()
    }

    pub(in super::super) fn invalidate_all(&self) -> Vec<Ticket> {
        self.entries.invalidate_all()
    }

    pub(in super::super) async fn refresh(
        &self,
        persist: &PersistHandle,
        tickets: &[Ticket],
    ) -> Result<(), PersistError> {
        for batch in tickets.chunks(64) {
            let keys: Vec<_> = batch.iter().map(|(key, _)| *key).collect();
            let rows = persist.placement_snapshots(&keys).await?;
            for &(key, token) in batch {
                self.finish(key, token, result(&rows, key));
            }
        }
        self.report();
        Ok(())
    }

    pub(super) fn report(&self) {
        metrics::gauge!("mike_placement_entries").set(self.len() as f64);
    }
}
