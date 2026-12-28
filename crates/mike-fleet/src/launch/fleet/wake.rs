use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

mod commands;

use super::definition::FleetDefinition;
use super::events::{EventPayload, NewFleetEvent, SeatWoken};
use super::seated::Seated;
use super::told;
use crate::base_state::{BaseState, MailPush};
use crate::change_record::types::{ChangeKind, NewChangeEvent};
use crate::launch::brief_delivery::brief_reminder;
use crate::store::models::SystemReminder;
use crate::store::persistence::fleet::{LastStep, UnreadMail};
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
        match wake_silent(run, (task, session), now).await {
            Ok(Some(detail)) => record(run, (task, session), detail).await,
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(run = run.id, session_id = %session, %error, "fleet: a silent seat could not be woken");
            }
        }
    }
}

async fn wake_silent(
    run: &Run<'_>,
    (task, session): (&str, Uuid),
    now: DateTime<Utc>,
) -> Result<Option<serde_json::Value>, PersistError> {
    let persist = run.persist;
    let Some(id) = persist.resolve_session_db_id(&session.to_string()).await? else {
        return Ok(None);
    };
    let unread = unread_mail(persist, id, now).await?;
    let last = persist.fleet().seat_last_step(id).await?;
    let reasons = reasons(unread, last, now);
    if reasons.is_empty() {
        return Ok(None);
    }
    let told = told::load(persist, run.id).await;
    let new = |reason: &Reason| !told.already(&reason.key(session));
    let Some(reason) = reasons.into_iter().find(new) else {
        return Ok(None);
    };
    let written = write(run, session, &reason.line()).await?;
    if written.is_some() {
        record_woken(run, (task, session)).await?;
    }
    told::mark(persist, run.id, &[reason.key(session)]).await;
    let Some(reminder) = written else {
        return Ok(None);
    };
    run.push.deliver_or_enqueue(session, reminder).await;
    Ok(Some(reason.detail()))
}

pub async fn unread_mail(
    persist: &PersistHandle,
    session_db_id: i64,
    now: DateTime<Utc>,
) -> Result<Option<UnreadMail>, PersistError> {
    let long_ago = now - Duration::seconds(SILENT_SECONDS);
    persist
        .fleet()
        .seat_unread_mail(session_db_id, WAKE_OPENING, long_ago)
        .await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reason {
    Unread(UnreadMail),
    ApiError(LastStep),
}

impl Reason {
    fn key(&self, session: Uuid) -> String {
        match self {
            Self::Unread(mail) => wake_key(session, mail.newest),
            Self::ApiError(step) => {
                format!("wake-api-error:{session}:{}", since(step.answered_at))
            }
        }
    }

    fn line(&self) -> String {
        match self {
            Self::Unread(mail) => wake_line(mail.count),
            Self::ApiError(_) => format!(
                "{WAKE_OPENING} a last request that ended in an API error. Carry on with your task from where you were."
            ),
        }
    }

    fn detail(&self) -> serde_json::Value {
        match self {
            Self::Unread(mail) => serde_json::json!({ "unread": mail.count }),
            Self::ApiError(_) => serde_json::json!({ "api_error": true }),
        }
    }
}

fn reasons(unread: Option<UnreadMail>, last: Option<LastStep>, now: DateTime<Utc>) -> Vec<Reason> {
    let last_at = last.map(|step| step.at);
    if last.is_some_and(|step| step.is_working)
        || !silent(last_at, now)
        || just_woken(unread.and_then(|mail| mail.last_wake), last_at, now)
    {
        return Vec::new();
    }
    let failed = last.filter(|step| step.has_failed);
    let unread = unread.map(Reason::Unread);
    unread
        .into_iter()
        .chain(failed.map(Reason::ApiError))
        .collect()
}

pub fn since(answered_at: Option<DateTime<Utc>>) -> String {
    answered_at.map_or_else(|| "never answered".to_owned(), |at| at.to_rfc3339())
}

async fn write(
    run: &Run<'_>,
    to: Uuid,
    line: &str,
) -> Result<Option<SystemReminder>, PersistError> {
    let inserted = run
        .persist
        .launch()
        .insert_message(Uuid::new_v4(), to, None, line)
        .await?;
    Ok(inserted.map(|inserted| {
        let queued = QueuedLaunchBrief {
            message_uuid: inserted.message_uuid,
            body: line.to_owned(),
            queued_at: inserted.queued_at,
        };
        brief_reminder(to, &queued)
    }))
}

async fn mail(run: &Run<'_>, to: Uuid, line: &str) -> Result<bool, PersistError> {
    let Some(reminder) = write(run, to, line).await? else {
        return Ok(false);
    };
    run.push.deliver_or_enqueue(to, reminder).await;
    Ok(true)
}

async fn record_woken(run: &Run<'_>, (task, session): (&str, Uuid)) -> Result<(), PersistError> {
    let event = NewFleetEvent {
        run_id: run.id.to_owned(),
        task: Some(task.to_owned()),
        session_uuid: Some(session),
        payload: EventPayload::SeatWoken(SeatWoken {
            via: "mail".to_owned(),
        }),
    };
    run.persist.fleet().append_fleet_event(&event).await?;
    Ok(())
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
pub mod tests;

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
