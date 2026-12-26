use std::sync::LazyLock;

use chrono::{DateTime, Duration, Utc};
use dashmap::DashMap;
use uuid::Uuid;

use super::{Run, mail, record, silent};
use crate::launch::fleet::decisions::stop::{COMMAND_HEAD_BYTES, still_open};
use crate::launch::fleet::decisions::stop_commands::{Overdue, overdue};
use crate::launch::fleet::decisions::{Mode, Point, stop_facts, text};
use crate::launch::fleet::fold::fold;
use crate::launch::fleet::told;
use crate::store::persistence::fleet::SeatCommand;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};
use crate::work_registry_worker::delivery::close_jobs_from_output;

const PAUSE: Duration = Duration::minutes(5);

static PAUSED_UNTIL: LazyLock<DashMap<Uuid, DateTime<Utc>>> = LazyLock::new(DashMap::new);

struct Late {
    command: SeatCommand,
    has_ended: bool,
    last_request: DateTime<Utc>,
}

impl Late {
    fn key(&self, session: Uuid) -> String {
        let since = self.last_request.to_rfc3339();
        format!("command:{session}:{}:{since}", self.command.task_id)
    }

    fn line(&self, open: &str) -> String {
        let command = text::head(&self.command.command, COMMAND_HEAD_BYTES);
        let what = if self.has_ended {
            "has ended"
        } else {
            "has run for over an hour without an end, so your stops no longer wait for it"
        };
        let kind = if self.command.is_agent {
            "agent"
        } else {
            "background command"
        };
        format!("Your {kind} `{command}` {what}. Still open: {open}.")
    }
}

pub(super) async fn wake_late_seats(run: &Run<'_>, now: DateTime<Utc>) {
    for (task, session) in run.seated.workers() {
        if is_paused(session, now) {
            continue;
        }
        match wake(run, (task, session), now).await {
            Ok(Some(line)) => {
                let detail = serde_json::json!({ "line": line });
                record(run, (task, session), detail).await;
            }
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(run = run.id, session_id = %session, %error, "fleet: a seat could not be woken after its background command");
            }
        }
    }
}

fn is_paused(session: Uuid, now: DateTime<Utc>) -> bool {
    PAUSED_UNTIL.get(&session).is_some_and(|until| now < *until)
}

fn pause(session: Uuid, now: DateTime<Utc>) {
    PAUSED_UNTIL.retain(|_, until| now < *until);
    PAUSED_UNTIL.insert(session, now + PAUSE);
}

async fn late(
    persist: &PersistHandle,
    session: Uuid,
    now: DateTime<Utc>,
) -> Result<Option<Late>, PersistError> {
    let Some(id) = persist.resolve_session_db_id(&session.to_string()).await? else {
        return Ok(None);
    };
    let Some(last) = persist.fleet().seat_last_step(id).await? else {
        return Ok(None);
    };
    if last.is_working || !silent(Some(last.at), now) {
        return Ok(None);
    }
    close_jobs_from_output(persist, id).await?;
    let commands = persist.fleet().seat_commands(id).await?;
    let (command, has_ended) = match overdue(&commands, last.at, now) {
        Some(Overdue::Ended(command)) => (command.clone(), true),
        Some(Overdue::PastItsHour(command)) => (command.clone(), false),
        None => return Ok(None),
    };
    Ok(Some(Late {
        command,
        has_ended,
        last_request: last.at,
    }))
}

async fn wake(
    run: &Run<'_>,
    (task, session): (&str, Uuid),
    now: DateTime<Utc>,
) -> Result<Option<String>, PersistError> {
    let Some(late) = late(run.persist, session, now).await? else {
        return Ok(None);
    };
    pause(session, now);
    let key = late.key(session);
    if told::already(run.persist, run.id, &key).await {
        return Ok(None);
    }
    let Some(open) = open_work(run, (task, session), late.command.launched_at).await? else {
        return Ok(None);
    };
    let line = late.line(&open);
    let sent = mail(run, session, &line).await?;
    told::mark(run.persist, run.id, &[key]).await;
    Ok(sent.then_some(line))
}

async fn open_work(
    run: &Run<'_>,
    (task, session): (&str, Uuid),
    since: DateTime<Utc>,
) -> Result<Option<String>, PersistError> {
    let mode = run
        .def
        .session_decision_mode(Point::StopCheck, run.seated, session);
    if mode != Mode::On {
        return Ok(None);
    }
    let facts = stop_facts::gather(run.persist, (run.def, run.seated), run.id, session).await;
    let Some(facts) = facts else {
        return Ok(None);
    };
    let events = run
        .persist
        .fleet()
        .fleet_events_for_task(run.id, task)
        .await?;
    let accepted = fold(&events, DateTime::<Utc>::MAX_UTC).done_tasks(run.def);
    if facts.uncommitted.is_empty() && accepted.contains(task) {
        return Ok(None);
    }
    Ok(still_open(&facts, since))
}

#[cfg(test)]
#[path = "commands_tests.rs"]
mod tests;
