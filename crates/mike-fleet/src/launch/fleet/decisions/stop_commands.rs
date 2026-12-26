use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;

use crate::store::persistence::PersistHandle;
use crate::store::persistence::fleet::SeatCommand;
use crate::store::persistence::fleet_repo::FleetPersist as _;

const WAITS_AT_MOST: Duration = Duration::hours(1);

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

pub async fn captured_commands(persist: &PersistHandle, session: uuid::Uuid) -> Vec<SeatCommand> {
    let read = async {
        match persist.resolve_session_db_id(&session.to_string()).await? {
            Some(id) => persist.fleet().seat_commands(id).await,
            None => Ok(Vec::new()),
        }
    };
    read.await.unwrap_or_else(|error| {
        tracing::warn!(session_id = %session, %error, "fleet stop check: the seat's background commands could not be read");
        Vec::new()
    })
}

#[cfg(test)]
#[path = "stop_commands_tests.rs"]
mod tests;
