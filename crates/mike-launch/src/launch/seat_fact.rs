use crate::store::persistence::launch_repo::LaunchPersist as _;
use std::sync::LazyLock;
use std::time::Duration;

use uuid::Uuid;

use super::seat::TEMPLATE_SEAT_PREFIX;
use crate::base_state::BaseState;
use crate::bounded_map::BoundedMap;
use crate::session_state::kind::{SeatRole as KindSeatRole, SessionKind};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::launch::launches_read::SessionSeatRow;

const CACHED_SESSIONS_CAP: usize = 4096;
const MISS_READ_BUDGET: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeatRole {
    Plain,
    Template,
    Fork,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeatFact {
    pub fleet_seat: bool,
    pub role: SeatRole,
}

impl SeatFact {
    pub const OUTSIDE_ANY_FLEET: SeatFact = SeatFact {
        fleet_seat: false,
        role: SeatRole::Plain,
    };

    pub fn from_launch(run_id: Option<&str>, seat: Option<&str>, template_id: Option<i64>) -> Self {
        Self {
            fleet_seat: run_id.is_some_and(|run| !run.trim().is_empty()),
            role: role_from_launch(seat, template_id),
        }
    }
}

static FACTS: LazyLock<BoundedMap<String, SeatFact>> =
    LazyLock::new(|| BoundedMap::new(CACHED_SESSIONS_CAP));

pub fn role_from_launch(seat: Option<&str>, template_id: Option<i64>) -> SeatRole {
    if seat.is_some_and(|s| s.starts_with(TEMPLATE_SEAT_PREFIX)) {
        SeatRole::Template
    } else if template_id.is_some() {
        SeatRole::Fork
    } else {
        SeatRole::Plain
    }
}

pub async fn seat_fact(persist: &PersistHandle, session: Uuid) -> SeatFact {
    let key = session.to_string();
    if let Some(known) = FACTS.get(&key) {
        return known;
    }
    let read = persist.launch().session_seat_row(session).await;
    learned(key, session, read)
}

async fn seat_fact_within_budget(persist: &PersistHandle, session: Uuid) -> SeatFact {
    let key = session.to_string();
    if let Some(known) = FACTS.get(&key) {
        return known;
    }
    let read =
        tokio::time::timeout(MISS_READ_BUDGET, persist.launch().session_seat_row(session)).await;
    let Ok(read) = read else {
        warn_slow_launch_row(session);
        return SeatFact::OUTSIDE_ANY_FLEET;
    };
    learned(key, session, read)
}

fn learned(
    key: String,
    session: Uuid,
    read: Result<Option<SessionSeatRow>, crate::store::persistence::PersistError>,
) -> SeatFact {
    match read {
        Ok(row) => {
            let (fact, settled) = fact_of(row.as_ref());
            if settled {
                remember(key, fact);
            }
            fact
        }
        Err(err) => {
            warn_launch_row_failed(session, &err);
            SeatFact::OUTSIDE_ANY_FLEET
        }
    }
}

fn role_of(row: &SessionSeatRow) -> SeatRole {
    match row.seat_role.as_deref().and_then(KindSeatRole::parse) {
        Some(KindSeatRole::Template) => SeatRole::Template,
        Some(KindSeatRole::Fork) => SeatRole::Fork,
        Some(KindSeatRole::Plain) => SeatRole::Plain,
        None => role_from_launch(row.seat.as_deref(), row.template_id),
    }
}

pub fn fact_of(row: Option<&SessionSeatRow>) -> (SeatFact, bool) {
    let Some(row) = row else {
        return (SeatFact::OUTSIDE_ANY_FLEET, false);
    };
    let in_run = row
        .run_id
        .as_deref()
        .is_some_and(|run| !run.trim().is_empty());
    match row.kind.as_deref().and_then(SessionKind::parse) {
        Some(kind) => (
            SeatFact {
                fleet_seat: in_run || kind == SessionKind::FleetSeat,
                role: role_of(row),
            },
            true,
        ),
        None => (
            SeatFact::from_launch(row.run_id.as_deref(), row.seat.as_deref(), row.template_id),
            false,
        ),
    }
}

#[cfg(any(test, feature = "test-seams"))]
pub async fn learn_seat_for_test(
    persist: &PersistHandle,
    session: Uuid,
) -> Result<SeatFact, crate::store::persistence::PersistError> {
    let row = persist.launch().session_seat_row(session).await?;
    let (fact, _) = fact_of(row.as_ref());
    remember(session.to_string(), fact);
    Ok(fact)
}

fn warn_slow_launch_row(session: Uuid) {
    tracing::warn!(session_id = %session, "the launch row of this session did not arrive within 50 ms; treating it as a session outside any fleet for this call");
}

fn warn_launch_row_failed(session: Uuid, err: &impl std::fmt::Display) {
    tracing::warn!(error = %err, session_id = %session, "could not read the launch row of this session; treating it as a session outside any fleet for this call");
}

pub async fn is_fleet_seat(persist: &PersistHandle, session: Uuid) -> bool {
    seat_fact(persist, session).await.fleet_seat
}

pub async fn seat_role(state: &BaseState, session_id: &str) -> SeatRole {
    if let Some(known) = FACTS.get(&session_id.to_owned()) {
        return known.role;
    }
    let (Some(persist), Ok(session)) = (state.persist(), session_id.parse::<Uuid>()) else {
        return SeatRole::Plain;
    };
    seat_fact_within_budget(persist, session).await.role
}

fn remember(key: String, fact: SeatFact) {
    FACTS.insert(key, fact);
}

#[cfg(any(test, feature = "test-seams"))]
pub fn remember_for_test(session_id: &str, role: SeatRole) {
    remember(
        session_id.to_owned(),
        SeatFact {
            fleet_seat: role != SeatRole::Plain,
            role,
        },
    );
}

#[cfg(test)]
pub fn remember_fact_for_test(session: Uuid, fact: SeatFact) {
    remember(session.to_string(), fact);
}

#[cfg(test)]
#[path = "seat_fact_db_tests.rs"]
mod db_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_launch_whose_seat_begins_template_is_a_template() {
        assert_eq!(
            role_from_launch(Some("template-rust-developer"), None),
            SeatRole::Template
        );
    }

    #[test]
    fn a_launch_with_a_template_id_is_a_fork() {
        assert_eq!(
            role_from_launch(Some("rust-developer-T3"), Some(4)),
            SeatRole::Fork
        );
    }

    #[test]
    fn a_launch_with_neither_is_plain() {
        assert_eq!(role_from_launch(None, None), SeatRole::Plain);
        assert_eq!(role_from_launch(Some("coordinator"), None), SeatRole::Plain);
    }

    #[test]
    fn only_a_launch_with_a_run_is_a_fleet_seat() {
        assert!(SeatFact::from_launch(Some("fleet-x-1"), Some("coordinator"), None).fleet_seat);
        assert!(SeatFact::from_launch(Some("fleet-x-1"), Some("template-db-dev"), None).fleet_seat);
        assert!(SeatFact::from_launch(Some("fleet-x-1"), Some("db-dev-T1"), Some(4)).fleet_seat);
        assert!(!SeatFact::from_launch(None, Some("dawid"), None).fleet_seat);
        assert!(!SeatFact::from_launch(Some("  "), None, None).fleet_seat);
        assert!(!SeatFact::from_launch(None, None, None).fleet_seat);
    }

    #[test]
    fn a_remembered_fact_answers_without_the_ledger() {
        let session = Uuid::new_v4();
        remember_fact_for_test(
            session,
            SeatFact {
                fleet_seat: true,
                role: SeatRole::Fork,
            },
        );
        let known = FACTS
            .get(&session.to_string())
            .unwrap_or(SeatFact::OUTSIDE_ANY_FLEET);
        assert_eq!(
            known,
            SeatFact {
                fleet_seat: true,
                role: SeatRole::Fork
            }
        );
    }
}
