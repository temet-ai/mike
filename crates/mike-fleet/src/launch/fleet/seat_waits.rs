use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

use super::status::{FleetStatus, LastVerdict, SeatWait};
use crate::llm::decisions::text::head_chars;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::conditions::waits::WaitRow;
use crate::store::persistence::fleet_repo::FleetPersist as _;

const TEXT_CHARS: usize = 200;

pub type Seats = BTreeMap<Uuid, String>;
pub type Waits = BTreeMap<Uuid, Vec<SeatWait>>;

fn named(session: &Value, seats: &Seats) -> String {
    let Some(uuid) = session.as_str() else {
        return "another session".to_owned();
    };
    let seat = uuid.parse().ok().and_then(|uuid: Uuid| seats.get(&uuid));
    match seat {
        Some(seat) => seat.clone(),
        None => format!("session {}", head_chars(uuid, 8)),
    }
}

fn waits_for(kind: &str, spec: &Value, seats: &Seats) -> String {
    let text = |key: &str| spec[key].as_str().unwrap_or_default().trim().to_owned();
    let session = || named(&spec["session_uuid"], seats);
    let said = match kind {
        "time" => "a set time".to_owned(),
        "session_turn_ended" => format!("the end of a turn of {}", session()),
        "session_ended" => format!("the end of {}", session()),
        "fleet_event" => match text("task").as_str() {
            "" => format!("the fleet event {}", text("kind")),
            task => format!("the fleet event {} of task {task}", text("kind")),
        },
        "sql" => format!("a query: {}", text("query")),
        "words" => format!("{}: {}", session(), text("text")),
        other => other.to_owned(),
    };
    shortened(&on_one_line(&said))
}

fn on_one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn shortened(text: &str) -> String {
    let head = head_chars(text, TEXT_CHARS);
    if head.len() == text.len() {
        text.to_owned()
    } else {
        format!("{}…", head.trim_end())
    }
}

pub fn wait(row: WaitRow, seats: &Seats) -> SeatWait {
    let last_verdict = row
        .last_verdict
        .zip(row.last_verdict_at)
        .map(|(answer, at)| LastVerdict {
            answer,
            reason: on_one_line(&row.last_verdict_reason.unwrap_or_default()),
            at,
        });
    SeatWait {
        condition: row.condition_uuid,
        waits_for: waits_for(&row.kind, &row.spec, seats),
        state: row.state,
        kind: row.kind,
        not_before: row.not_before,
        deadline: row.deadline,
        last_verdict,
    }
}

pub async fn read(persist: &PersistHandle, seats: &Seats) -> Waits {
    let sessions: Vec<Uuid> = seats.keys().copied().collect();
    let rows = persist
        .fleet()
        .waits_of_sessions(&sessions)
        .await
        .inspect_err(|error| {
            tracing::warn!(%error, "fleet status: what the seats wait for could not be read");
        })
        .unwrap_or_default();
    let mut waits = Waits::new();
    for row in rows {
        let session = row.session_uuid;
        waits.entry(session).or_default().push(wait(row, seats));
    }
    waits
}

#[derive(Debug, Serialize)]
pub struct WaitingSeat {
    pub seat: String,
    pub session: Uuid,
    pub waits: Vec<SeatWait>,
}

impl WaitingSeat {
    pub fn is(&self, session: &str) -> bool {
        self.session.to_string().eq_ignore_ascii_case(session)
    }
}

pub async fn seats_that_wait(persist: &PersistHandle, run: Option<&str>) -> Vec<WaitingSeat> {
    let Some(run) = run else {
        return Vec::new();
    };
    let rows = persist
        .fleet()
        .fleet_seat_rows(run)
        .await
        .unwrap_or_default();
    let open: BTreeSet<Uuid> = rows
        .iter()
        .filter(|row| row.closed_at.is_none())
        .filter_map(|row| row.session_uuid)
        .collect();
    let seats: Seats = rows
        .into_iter()
        .filter_map(|row| Some((row.session_uuid?, row.seat?)))
        .collect();
    let waits = read(persist, &seats).await;
    waits
        .keys()
        .filter_map(|session| {
            let waits = of_session(&waits, *session, &open);
            let seat = seats.get(session).filter(|_| !waits.is_empty())?.clone();
            Some(WaitingSeat {
                seat,
                session: *session,
                waits,
            })
        })
        .collect()
}

fn of_session(waits: &Waits, session: Uuid, open: &BTreeSet<Uuid>) -> Vec<SeatWait> {
    waits
        .get(&session)
        .into_iter()
        .flatten()
        .filter(|wait| open.contains(&session) || !wait.is_open())
        .cloned()
        .collect()
}

pub async fn add(persist: &PersistHandle, status: &mut FleetStatus) {
    let seats: Seats = status
        .seats
        .iter()
        .filter_map(|seat| Some((seat.session?, seat.seat.clone())))
        .collect();
    let open: BTreeSet<Uuid> = status
        .seats
        .iter()
        .filter(|seat| !seat.closed)
        .filter_map(|seat| seat.session)
        .collect();
    let waits = read(persist, &seats).await;
    for seat in &mut status.seats {
        seat.waits = seat
            .session
            .map(|session| of_session(&waits, session, &open))
            .unwrap_or_default();
    }
}

#[cfg(test)]
#[path = "seat_waits_tests.rs"]
mod tests;
