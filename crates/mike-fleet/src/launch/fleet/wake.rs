use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

mod commands;

use super::definition::FleetDefinition;
use super::seated::Seated;
use super::told;
use crate::base_state::{BaseState, MailPush};
use crate::change_record::types::{ChangeKind, NewChangeEvent};
use crate::launch::brief_delivery::brief_reminder;
use crate::store::persistence::workspace::QueuedLaunchBrief;
use crate::store::persistence::{PersistError, PersistHandle};

const SILENT_SECONDS: i64 = 300;
const WAKE_AGAIN_SECONDS: i64 = 900;
pub const SEAT_WOKEN: &str = "seat_woken";

const WAKE_OPENING: &str = "You have been silent for five minutes with";

struct Run<'a> {
    push: &'a dyn MailPush,
    persist: &'a PersistHandle,
    def: &'a FleetDefinition,
    seated: &'a Seated,
    id: &'a str,
}

pub async fn pass(state: &BaseState, persist: &PersistHandle, def: &FleetDefinition, run: &str) {
    let now = Utc::now();
    let seated = Seated::of_run(persist, run, def).await;
    let run = Run {
        push: state.mail_push(),
        persist,
        def,
        seated: &seated,
        id: run,
    };
    if state.in_force.toggles().decisions {
        commands::wake_late_seats(&run, now).await;
    }
    wake_silent_seats(&run, now).await;
}

async fn wake_silent_seats(run: &Run<'_>, now: DateTime<Utc>) {
    for (task, session) in run.seated.workers() {
        match wake_silent(run, session, now).await {
            Ok(Some(unread)) => {
                let detail = serde_json::json!({ "unread": unread });
                record(run, (task, session), detail).await;
            }
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(run = run.id, session_id = %session, %error, "fleet: a silent seat could not be woken");
            }
        }
    }
}

async fn wake_silent(
    run: &Run<'_>,
    session: Uuid,
    now: DateTime<Utc>,
) -> Result<Option<i64>, PersistError> {
    let persist = run.persist;
    let Some(id) = persist.resolve_session_db_id(&session.to_string()).await? else {
        return Ok(None);
    };
    let long_ago = now - Duration::seconds(SILENT_SECONDS);
    let unread = persist
        .fleet()
        .seat_unread_mail(id, WAKE_OPENING, long_ago)
        .await?;
    let Some(unread) = unread else {
        return Ok(None);
    };
    let last = persist.fleet().seat_last_step(id).await?;
    let last_at = last.as_ref().map(|step| step.at);
    if last.is_some_and(|step| step.is_working) || !silent(last_at, now) {
        return Ok(None);
    }
    if just_woken(unread.last_wake, last_at, now) {
        return Ok(None);
    }
    let key = wake_key(session, unread.newest);
    if told::already(persist, run.id, &key).await {
        return Ok(None);
    }
    let sent = mail(run, session, &wake_line(unread.count)).await?;
    told::mark(persist, run.id, &[key]).await;
    Ok(sent.then_some(unread.count))
}

async fn mail(run: &Run<'_>, to: Uuid, line: &str) -> Result<bool, PersistError> {
    let inserted = run
        .persist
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
    run.push
        .deliver_or_enqueue(to, brief_reminder(to, &queued))
        .await;
    Ok(true)
}

pub fn silent(last: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
    last.is_none_or(|at| now - at >= Duration::seconds(SILENT_SECONDS))
}

pub fn wake_key(session: Uuid, newest_unread: i64) -> String {
    format!("wake:{session}:{newest_unread}")
}

fn just_woken(
    woken: Option<DateTime<Utc>>,
    last_step: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> bool {
    woken.is_some_and(|at| {
        last_step.is_none_or(|step| step <= at) && now - at < Duration::seconds(WAKE_AGAIN_SECONDS)
    })
}

fn wake_line(unread: i64) -> String {
    format!(
        "{WAKE_OPENING} {unread} unread mike message(s). Read your mailbox with workspace_heartbeat or get_session_messages, then carry on with your task."
    )
}

#[cfg(test)]
#[path = "wake_tests.rs"]
mod tests;

async fn record(run: &Run<'_>, (task, session): (&str, Uuid), mut detail: serde_json::Value) {
    detail["session"] = session.to_string().into();
    let (persist, def, run) = (run.persist, run.def, run.id);
    let Ok(Some(project_id)) = persist
        .fleet()
        .find_fleet_by_run(run)
        .await
        .map(|row| row.and_then(|row| row.project_id))
    else {
        return;
    };
    let session_id = persist
        .resolve_session_db_id(&session.to_string())
        .await
        .ok()
        .flatten();
    let event = NewChangeEvent {
        project_id,
        checkout: def.repo.clone(),
        at: Utc::now(),
        kind: ChangeKind::Mail,
        session_id,
        run_id: Some(run.to_string()),
        task: Some(task.to_string()),
        paths: Vec::new(),
        subject: SEAT_WOKEN.to_string(),
        detail,
        before_sha: None,
        after_sha: None,
    };
    if let Err(err) = persist.fleet().insert_change_events(&[event]).await {
        tracing::warn!(%run, error = %err, "mike could not record a seat wake in the change record");
    }
}
