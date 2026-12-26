use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{record, seats, silent};
use crate::base_state::{BaseState, MailPush};
use crate::launch::brief_delivery::brief_reminder;
use crate::launch::fleet::decisions::stop::{COMMAND_HEAD_BYTES, still_open};
use crate::launch::fleet::decisions::stop_commands::{Overdue, overdue};
use crate::launch::fleet::decisions::{Mode, Point, stop_facts, text};
use crate::launch::fleet::definition::FleetDefinition;
use crate::launch::fleet::seated::Seated;
use crate::launch::fleet::told;
use crate::store::persistence::fleet::SeatCommand;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::workspace::QueuedLaunchBrief;
use crate::store::persistence::{PersistError, PersistHandle};
use crate::work_registry_worker::delivery::close_jobs_from_output;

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
        format!("Your background command `{command}` {what}. Still open: {open}.")
    }
}

pub(super) async fn pass(
    state: &BaseState,
    persist: &PersistHandle,
    def: &FleetDefinition,
    run: &str,
    now: DateTime<Utc>,
) {
    if state.in_force.toggles().decisions {
        wake_late_seats(state.mail_push(), persist, (def, run), now).await;
    }
}

async fn wake_late_seats(
    push: &dyn MailPush,
    persist: &PersistHandle,
    (def, run): (&FleetDefinition, &str),
    now: DateTime<Utc>,
) {
    for (task, session) in seats(def) {
        match wake(push, persist, (def, run), session, now).await {
            Ok(Some(line)) => {
                let detail = serde_json::json!({ "line": line });
                record(persist, def, run, (&task, session), detail).await;
            }
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(run, session_id = %session, %error, "fleet: a seat could not be woken after its background command");
            }
        }
    }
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
    if last.calls_a_tool || !silent(Some(last.at), now) {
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
    push: &dyn MailPush,
    persist: &PersistHandle,
    (def, run): (&FleetDefinition, &str),
    session: Uuid,
    now: DateTime<Utc>,
) -> Result<Option<String>, PersistError> {
    let Some(late) = late(persist, session, now).await? else {
        return Ok(None);
    };
    let key = late.key(session);
    if told::already(persist, run, &key).await {
        return Ok(None);
    }
    let seated = Seated::of_run(persist, run, def).await;
    if def.session_decision_mode(Point::StopCheck, &seated, session) != Mode::On {
        return Ok(None);
    }
    let Some(facts) = stop_facts::gather(persist, (def, &seated), run, session).await else {
        return Ok(None);
    };
    let Some(open) = still_open(&facts, late.command.launched_at) else {
        return Ok(None);
    };
    let line = late.line(&open);
    let sent = mail(push, persist, session, &line).await?;
    told::mark(persist, run, &[key]).await;
    Ok(sent.then_some(line))
}

async fn mail(
    push: &dyn MailPush,
    persist: &PersistHandle,
    to: Uuid,
    line: &str,
) -> Result<bool, PersistError> {
    let inserted = persist
        .launch()
        .insert_message(Uuid::new_v4(), to, None, line)
        .await?;
    let Some(inserted) = inserted else {
        return Ok(false);
    };
    let queued = QueuedLaunchBrief {
        message_uuid: inserted.message_uuid,
        body: line.to_owned(),
        queued_at: inserted.queued_at,
    };
    push.deliver_or_enqueue(to, brief_reminder(to, &queued))
        .await;
    Ok(true)
}

#[cfg(test)]
#[path = "commands_tests.rs"]
mod tests;
