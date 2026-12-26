use std::sync::LazyLock;

use chrono::{DateTime, Duration, Utc};
use dashmap::DashMap;
use serde::Deserialize;
use uuid::Uuid;

use crate::store::persistence::fleet::SeatCommand;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

const WAITS_AT_MOST: Duration = Duration::hours(1);
const CAPTURED_WITHIN: Duration = Duration::minutes(1);
const FORGOTTEN_AFTER: Duration = Duration::days(1);

static UNCAPTURED: LazyLock<DashMap<(Uuid, String), DateTime<Utc>>> = LazyLock::new(DashMap::new);

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BackgroundCommand {
    pub id: String,
    #[serde(default)]
    pub command: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overdue<'a> {
    Ended(&'a SeatCommand),
    PastItsHour(&'a SeatCommand),
}

fn waited_for_until(command: &SeatCommand) -> DateTime<Utc> {
    command.launched_at + WAITS_AT_MOST
}

fn captured<'a>(running: &BackgroundCommand, known: &'a [SeatCommand]) -> Option<&'a SeatCommand> {
    known
        .iter()
        .find(|command| command.task_id == running.id)
        .or_else(|| {
            known
                .iter()
                .find(|command| !running.command.is_empty() && command.command == running.command)
        })
}

pub fn awaited<'a>(
    running: &'a [BackgroundCommand],
    known: &[SeatCommand],
    now: DateTime<Utc>,
) -> Option<&'a BackgroundCommand> {
    running.iter().find(|command| {
        captured(command, known).is_some_and(|command| now < waited_for_until(command))
    })
}

pub fn overdue(
    known: &[SeatCommand],
    last_request: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Option<Overdue<'_>> {
    let unheard = |command: &&SeatCommand| command.finished_at.is_some_and(|at| at > last_request);
    if let Some(command) = known.iter().find(unheard) {
        return Some(Overdue::Ended(command));
    }
    let running = || known.iter().filter(|command| command.finished_at.is_none());
    if running().any(|command| now < waited_for_until(command)) {
        return None;
    }
    running()
        .find(|command| waited_for_until(command) > last_request)
        .map(Overdue::PastItsHour)
}

async fn captured_commands(
    persist: &PersistHandle,
    session: Uuid,
) -> Result<Vec<SeatCommand>, PersistError> {
    match persist.resolve_session_db_id(&session.to_string()).await? {
        Some(id) => persist.fleet().seat_commands(id).await,
        None => Ok(Vec::new()),
    }
}

fn first_seen(session: Uuid, id: &str, now: DateTime<Utc>) -> DateTime<Utc> {
    UNCAPTURED.retain(|_, seen| now - *seen < FORGOTTEN_AFTER);
    *UNCAPTURED.entry((session, id.to_owned())).or_insert(now)
}

fn may_be_captured_yet<'a>(
    session: Uuid,
    running: &'a [BackgroundCommand],
    known: &[SeatCommand],
    now: DateTime<Utc>,
) -> Option<&'a BackgroundCommand> {
    running
        .iter()
        .filter(|command| captured(command, known).is_none())
        .find(|command| now - first_seen(session, &command.id, now) < CAPTURED_WITHIN)
}

pub async fn waited_for<'a>(
    persist: &PersistHandle,
    session: Uuid,
    running: &'a [BackgroundCommand],
) -> Option<&'a BackgroundCommand> {
    let first = running.first()?;
    let now = Utc::now();
    match captured_commands(persist, session).await {
        Ok(known) => awaited(running, &known, now)
            .or_else(|| may_be_captured_yet(session, running, &known, now)),
        Err(error) => {
            tracing::warn!(session_id = %session, %error, "fleet stop check: the seat's background commands could not be read");
            Some(first)
        }
    }
}

#[cfg(test)]
#[path = "stop_commands_tests.rs"]
mod tests;
