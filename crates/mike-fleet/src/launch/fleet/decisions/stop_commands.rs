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

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BackgroundAgent {
    pub id: String,
    #[serde(default)]
    pub description: String,
}

impl BackgroundAgent {
    fn is(&self, started: &SeatCommand) -> bool {
        self.id == started.task_id
            || (!self.description.is_empty() && self.description == started.command)
    }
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
    let commands = || known.iter().filter(|item| !item.is_agent);
    commands()
        .find(|command| command.task_id == running.id)
        .or_else(|| {
            commands()
                .find(|command| !running.command.is_empty() && command.command == running.command)
        })
}

pub fn awaited_agent<'a>(
    running: &[BackgroundAgent],
    known: &'a [SeatCommand],
    (last_report, now): (Option<DateTime<Utc>>, DateTime<Utc>),
) -> Option<&'a SeatCommand> {
    known
        .iter()
        .filter(|item| item.is_agent && item.finished_at.is_none())
        .filter(|agent| now < waited_for_until(agent))
        .filter(|agent| last_report.is_none_or(|at| agent.launched_at > at))
        .find(|agent| running.iter().any(|listed| listed.is(agent)))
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

pub fn has_one_to_wait_for(known: &[SeatCommand], now: DateTime<Utc>) -> bool {
    known
        .iter()
        .any(|command| command.finished_at.is_none() && now < waited_for_until(command))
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
    if has_one_to_wait_for(known, now) {
        return None;
    }
    known
        .iter()
        .filter(|command| command.finished_at.is_none())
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

pub async fn agent_waited_for(
    persist: &PersistHandle,
    session: Uuid,
    running: &[BackgroundAgent],
    last_report: Option<DateTime<Utc>>,
) -> Option<String> {
    if running.is_empty() {
        return None;
    }
    let known = captured_commands(persist, session)
        .await
        .inspect_err(|error| {
            tracing::warn!(session_id = %session, %error, "fleet stop check: the seat's agents could not be read");
        })
        .ok()?;
    awaited_agent(running, &known, (last_report, Utc::now())).map(|agent| agent.command.clone())
}

#[cfg(test)]
#[path = "stop_commands_tests.rs"]
mod tests;
