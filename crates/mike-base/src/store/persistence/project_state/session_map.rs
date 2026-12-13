use std::sync::Arc;
use std::sync::atomic::Ordering;

use tokio::sync::{OnceCell, OwnedSemaphorePermit, Semaphore};
use tokio::time::{Instant, timeout_at};
use uuid::Uuid;

use crate::store::persistence::PersistHandle;
use crate::store::persistence::session_tree::{Admission, RequestPlace};

mod projection;
mod storage;
use projection::Snapshot;
use storage::{CAPACITY, Storage};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Resolved(RequestPlace),
    Unresolved,
    Absent,
    Unknown(Unknown),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unknown {
    Invalidated,
    Unavailable,
    Overload,
    Timeout,
    InvalidSession,
}

impl Placement {
    fn admitted(admission: &Admission) -> Self {
        match admission.canonical_project {
            Some(project_id) if admission.resolution != "unresolved" => {
                Self::Resolved(RequestPlace {
                    project_id,
                    location_uuid: admission.location_uuid,
                })
            }
            _ => Self::Unresolved,
        }
    }

    pub fn place(self) -> Option<RequestPlace> {
        match self {
            Self::Resolved(place) => Some(place),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Resolved(_) => "resolved",
            Self::Unresolved => "unresolved",
            Self::Absent => "absent",
            Self::Unknown(Unknown::Invalidated) => "invalidated",
            Self::Unknown(Unknown::Unavailable) => "unavailable",
            Self::Unknown(Unknown::Overload) => "overload",
            Self::Unknown(Unknown::Timeout) => "timeout",
            Self::Unknown(Unknown::InvalidSession) => "invalid_session",
        }
    }
}

#[derive(Debug)]
struct Flight {
    token: u64,
    loaded: OnceCell<Option<u64>>,
    entries: std::sync::Weak<Storage>,
    id: Uuid,
    _permit: OwnedSemaphorePermit,
}

impl Drop for Flight {
    fn drop(&mut self) {
        if let Some(entries) = self.entries.upgrade()
            && let Some(entry) = entries.shard(self.id).find(self.id)
            && entry.token == self.token
        {
            entry.loading = std::sync::Weak::new();
        }
        metrics::gauge!("mike_placement_inflight").decrement(1.0);
    }
}

#[derive(Debug, Clone)]
pub struct SessionPlaceMap {
    entries: Arc<Storage>,
    reads: Arc<Semaphore>,
}

impl Default for SessionPlaceMap {
    fn default() -> Self {
        Self {
            entries: Arc::default(),
            reads: Arc::new(Semaphore::new(2)),
        }
    }
}

impl SessionPlaceMap {
    pub(crate) fn registration_needs_refresh(
        &self,
        id: Uuid,
        admission: &Admission,
        previous_revision: i64,
    ) -> bool {
        let changed = admission.created || admission.placement_revision != previous_revision;
        let mut shard = self.entries.shard(id);
        let Some(entry) = shard.find(id) else {
            return changed;
        };
        if entry.revision >= 0 && entry.revision != admission.placement_revision {
            return entry.revision < admission.placement_revision;
        }
        entry
            .available()
            .map_or(changed, |cached| cached != Placement::admitted(admission))
    }

    pub fn get(&self, session: &str) -> Option<i64> {
        self.place(session).map(|place| place.project_id)
    }

    pub fn place(&self, session: &str) -> Option<RequestPlace> {
        let id = Uuid::parse_str(session).ok()?;
        self.entries.shard(id).touch(id)?.available()?.place()
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub fn set(&self, session: String, project_id: i64) {
        self.set_place(
            session,
            RequestPlace {
                project_id,
                location_uuid: None,
            },
        );
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub fn set_place(&self, session: String, place: RequestPlace) {
        if let Ok(id) = Uuid::parse_str(&session) {
            self.entries
                .shard(id)
                .replace(id, &self.entries.count)
                .finish(Placement::Resolved(place));
        }
    }

    pub fn forget(&self, session: &str) {
        if let Ok(id) = Uuid::parse_str(session) {
            self.entries.shard(id).invalidate(id);
        }
    }

    pub fn len(&self) -> usize {
        self.entries.count.load(Ordering::Relaxed)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn resident_bytes(&self) -> usize {
        self.entries.bytes() + size_of::<Semaphore>() + 4 * size_of::<usize>()
    }

    fn current(&self, id: Uuid, token: u64) -> Placement {
        self.entries
            .shard(id)
            .find(id)
            .filter(|entry| entry.token == token)
            .and_then(|entry| entry.available())
            .unwrap_or(Placement::Unknown(Unknown::Invalidated))
    }

    fn finish(&self, id: Uuid, token: u64, result: Snapshot) -> Option<u64> {
        let mut shard = self.entries.shard(id);
        let current = shard.find(id)?;
        if current.token != token
            || (current.available().is_some() && result.revision <= current.revision)
            || (result.revision >= 0 && result.revision < current.revision)
        {
            return None;
        }
        let entry = shard.advance(id)?;
        entry.revision = entry.revision.max(result.revision);
        entry.finish(result.placement);
        Some(entry.token)
    }

    fn begin(&self, id: Uuid) -> Result<Arc<Flight>, Placement> {
        let mut shard = self.entries.shard(id);
        if let Some(entry) = shard.touch(id) {
            if let Some(value) = entry.available() {
                return Err(value);
            }
            if let Some(flight) = entry.loading.upgrade() {
                return Ok(flight);
            }
        }
        let permit = self
            .reads
            .clone()
            .try_acquire_owned()
            .map_err(|_| Placement::Unknown(Unknown::Overload))?;
        let entry = match shard.advance(id) {
            Some(entry) => entry,
            None => shard.replace(id, &self.entries.count),
        };
        self.report();
        metrics::gauge!("mike_placement_inflight").increment(1.0);
        let flight = Arc::new(Flight {
            id,
            entries: Arc::downgrade(&self.entries),
            token: entry.token,
            loaded: OnceCell::new(),
            _permit: permit,
        });
        entry.loading = Arc::downgrade(&flight);
        Ok(flight)
    }

    pub async fn resolve(
        &self,
        persist: Option<&PersistHandle>,
        session: &str,
        deadline: Instant,
    ) -> Placement {
        let start = std::time::Instant::now();
        let Ok(id) = Uuid::parse_str(session) else {
            return Placement::Unknown(Unknown::InvalidSession);
        };
        let (result, path) = match self.begin(id) {
            Err(Placement::Unknown(Unknown::Overload)) => {
                (Placement::Unknown(Unknown::Overload), "miss")
            }
            Err(value) => (value, "hit"),
            Ok(flight) => (self.load(persist, id, flight, deadline).await, "miss"),
        };
        metrics::counter!("mike_placement_lookups_total", "path" => path, "result" => result.label()).increment(1);
        metrics::histogram!("mike_placement_lookup_seconds", "path" => path)
            .record(start.elapsed().as_secs_f64());
        result
    }

    async fn load(
        &self,
        persist: Option<&PersistHandle>,
        id: Uuid,
        flight: Arc<Flight>,
        deadline: Instant,
    ) -> Placement {
        if Instant::now() >= deadline {
            return Placement::Unknown(Unknown::Timeout);
        }
        let Some(persist) = persist else {
            return Placement::Unknown(Unknown::Unavailable);
        };
        let read = flight.loaded.get_or_init(|| async {
            let result = match persist.placement_snapshots(&[id]).await {
                Ok(rows) => projection::result(&rows, id),
                Err(error) => {
                    tracing::debug!(%error, "session placement read failed");
                    Snapshot::missing(Placement::Unknown(Unknown::Unavailable))
                }
            };
            (Instant::now() < deadline)
                .then(|| self.finish(id, flight.token, result))
                .flatten()
        });
        match timeout_at(deadline, read).await {
            Ok(Some(token)) if Instant::now() < deadline => self.current(id, *token),
            Ok(None) if Instant::now() < deadline => Placement::Unknown(Unknown::Invalidated),
            _ => Placement::Unknown(Unknown::Timeout),
        }
    }
}

impl PersistHandle {
    pub fn session_place_map(&self) -> SessionPlaceMap {
        SessionPlaceMap::clone(&self.memo::<SessionPlaceMap>())
    }

    pub(crate) fn admission_ticket(&self, id: Uuid) -> u64 {
        let map = self.session_place_map();
        let mut shard = map.entries.shard(id);
        match shard.find(id) {
            Some(entry) => entry.epoch,
            None => shard.replace(id, &map.entries.count).epoch,
        }
    }

    pub(crate) fn publish_admitted_place(&self, session: &str, ticket: u64, admission: &Admission) {
        let Ok(id) = Uuid::parse_str(session) else {
            return;
        };
        let map = self.session_place_map();
        let mut shard = map.entries.shard(id);
        let Some(current) = shard.find(id) else {
            return;
        };
        let revision = admission.placement_revision;
        if revision < current.revision {
            return;
        }
        if current.epoch != ticket {
            if revision > current.revision {
                current.revision = revision;
                if current.available().is_some() {
                    shard.invalidate(id);
                }
            }
            return;
        }
        let result = Placement::admitted(admission);
        if current.revision == revision && current.available().is_some() {
            if current.status != result {
                shard.invalidate(id);
            }
            return;
        }
        current.revision = revision;
        current.finish(result);
    }
}

#[cfg(test)]
mod tests;
