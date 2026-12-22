use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sqlx::PgConnection;
use tokio::sync::Notify;
use uuid::Uuid;

use super::session_tree::Admission;
use super::{PersistError, PersistHandle};
use crate::extract::request::entrypoint::CLAUDE_CODE_CLIENT;
use crate::session_state::FirstSight;
use crate::store::models::InterceptedRequest;

pub const PLACEMENT_WAIT: Duration = Duration::from_secs(60);

fn registers_its_sessions(req: &InterceptedRequest) -> bool {
    FirstSight::of_request(req).client.as_deref() == Some(CLAUDE_CODE_CLIENT)
}

#[derive(Default)]
struct Signal {
    placing: usize,
    watchers: usize,
    notify: Arc<Notify>,
}

#[derive(Default)]
pub struct PlacementSignals {
    sessions: Mutex<HashMap<Uuid, Signal>>,
}

impl PlacementSignals {
    fn with<T>(&self, f: impl FnOnce(&mut HashMap<Uuid, Signal>) -> T) -> T {
        let mut guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut guard)
    }

    fn is_placing(&self, session: Uuid) -> bool {
        self.with(|sessions| sessions.get(&session).is_some_and(|s| s.placing > 0))
    }

    fn tidy(sessions: &mut HashMap<Uuid, Signal>, session: Uuid) {
        if sessions
            .get(&session)
            .is_some_and(|s| s.placing == 0 && s.watchers == 0)
        {
            sessions.remove(&session);
        }
    }
}

#[must_use]
pub struct Placing {
    signals: Arc<PlacementSignals>,
    session: Uuid,
}

impl Drop for Placing {
    fn drop(&mut self) {
        self.signals.with(|sessions| {
            if let Some(signal) = sessions.get_mut(&self.session) {
                signal.placing = signal.placing.saturating_sub(1);
                signal.notify.notify_waiters();
            }
            PlacementSignals::tidy(sessions, self.session);
        });
    }
}

pub struct PlacementWatch {
    signals: Arc<PlacementSignals>,
    session: Uuid,
    notify: Arc<Notify>,
}

impl PlacementWatch {
    pub fn notify(&self) -> &Notify {
        &self.notify
    }
}

impl Drop for PlacementWatch {
    fn drop(&mut self) {
        self.signals.with(|sessions| {
            if let Some(signal) = sessions.get_mut(&self.session) {
                signal.watchers = signal.watchers.saturating_sub(1);
            }
            PlacementSignals::tidy(sessions, self.session);
        });
    }
}

#[derive(Default)]
struct PlacementWaitSetting(Mutex<Option<Duration>>);

impl PersistHandle {
    fn placement_signals(&self) -> Arc<PlacementSignals> {
        self.memo::<PlacementSignals>()
    }

    pub fn hold_unplaced_requests(&self, wait: Duration) {
        let setting = self.memo::<PlacementWaitSetting>();
        *setting.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(wait);
    }

    pub fn unplaced_request_wait(&self) -> Option<Duration> {
        let setting = self.memo::<PlacementWaitSetting>();
        let wait = *setting.0.lock().unwrap_or_else(|e| e.into_inner());
        wait.filter(|wait| !wait.is_zero())
    }

    pub fn placing_session(&self, session: Uuid) -> Placing {
        let signals = self.placement_signals();
        signals.with(|sessions| sessions.entry(session).or_default().placing += 1);
        Placing { signals, session }
    }

    pub(crate) fn session_is_being_placed(&self, session: Uuid) -> bool {
        self.placement_signals().is_placing(session)
    }

    pub fn watch_placement(&self, session: Uuid) -> PlacementWatch {
        let signals = self.placement_signals();
        let notify = signals.with(|sessions| {
            let signal = sessions.entry(session).or_default();
            signal.watchers += 1;
            signal.notify.clone()
        });
        PlacementWatch {
            signals,
            session,
            notify,
        }
    }

    pub(super) async fn placement_wait(
        &self,
        conn: &mut PgConnection,
        req: &InterceptedRequest,
        admission: &Admission,
    ) -> Result<Option<Instant>, PersistError> {
        let Some(wait) = self.unplaced_request_wait() else {
            return Ok(None);
        };
        if admission.resolution != "unresolved" || !registers_its_sessions(req) {
            return Ok(None);
        }
        let row = sqlx::query!(
            r#"SELECT EXTRACT(EPOCH FROM (s.first_seen + make_interval(secs => $2)
                                         - clock_timestamp()))::float8 AS "left!",
                      EXISTS (SELECT 1 FROM workspace.session_registrations r
                               WHERE r.session_id = s.id) AS "registered!"
                 FROM sessions.sessions s
                WHERE s.id = $1"#,
            admission.session_id,
            wait.as_secs_f64(),
        )
        .fetch_optional(conn)
        .await?;
        let Some(row) = row.filter(|row| row.left > 0.0) else {
            return Ok(None);
        };
        let placing = req
            .session_id
            .parse::<Uuid>()
            .is_ok_and(|uuid| self.session_is_being_placed(uuid));
        if row.registered && !placing {
            return Ok(None);
        }
        let left = Duration::try_from_secs_f64(row.left).unwrap_or(wait);
        Ok(Some(Instant::now() + left.min(wait)))
    }
}
