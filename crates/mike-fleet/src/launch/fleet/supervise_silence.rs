use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{Action, SILENT_AFTER, SeatFacts, WAKE_GRACE, passed};
use crate::launch::KillReport;
use crate::launch::fleet::decisions::{stop_commands, stop_facts};
use crate::launch::fleet::seated::Seated;
use crate::launch::fleet::told::{self, Told};
use crate::launch::fleet::wake::{since, unread_mail};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::session_notes::NewSessionNote;

pub const KILL_TRIES: usize = 3;
const STILL_SILENT: &str = "silent with unread mail after a wake";
const ARMED: &str = "armed";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Silence {
    pub is_working: bool,
    pub is_waiting: bool,
    pub has_failed: bool,
    pub answered_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    pub wake_delivered_at: Option<DateTime<Utc>>,
    pub failed_kills: usize,
    pub has_asked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub task: String,
    pub session: Uuid,
    pub key: String,
    pub words: String,
}

pub fn decide(seat: &SeatFacts, now: DateTime<Utc>) -> Vec<Action> {
    let quiet = &seat.silence;
    let (Some(seen), Some(woken)) = (seat.last_seen, seat.woken_at) else {
        return Vec::new();
    };
    if quiet.is_working || quiet.has_asked || !passed(seen, now, SILENT_AFTER) {
        return Vec::new();
    }
    if quiet.has_failed {
        return still_failing(seat, woken, now);
    }
    if !seat.unread_mail || quiet.is_waiting || woken <= seen {
        return Vec::new();
    }
    unanswered(seat, woken, now)
}

fn still_failing(seat: &SeatFacts, woken: DateTime<Utc>, now: DateTime<Utc>) -> Vec<Action> {
    let answered_since = seat.silence.answered_at.is_some_and(|at| woken <= at);
    if answered_since || !passed(woken, now, WAKE_GRACE) {
        return Vec::new();
    }
    vec![ask(
        seat,
        "its last request ended in an API error and a wake did not get it going again. mike does not replace it, because a new seat would meet the same error. Once the API answers, tell it to carry on, or close it and mike opens a new seat for the task",
    )]
}

fn unanswered(seat: &SeatFacts, woken: DateTime<Utc>, now: DateTime<Utc>) -> Vec<Action> {
    let quiet = &seat.silence;
    let Some(delivered) = quiet.wake_delivered_at else {
        if !passed(woken, now, SILENT_AFTER) {
            return Vec::new();
        }
        return vec![ask(
            seat,
            "it is silent with unread mail, and mike's wake could not be delivered to it either. Look at its terminal, or close it and mike opens a new seat for the task",
        )];
    };
    let quiet_since = quiet
        .ended_at
        .map_or(delivered, |ended| ended.max(delivered));
    if !passed(quiet_since, now, WAKE_GRACE) {
        return Vec::new();
    }
    if quiet.failed_kills >= KILL_TRIES {
        return vec![ask(
            seat,
            "it did not react to a wake, and mike tried to close it but did not see it end, so no second seat was started beside it. Close it yourself and mike opens a new seat for the task",
        )];
    }
    vec![
        Action::KillSeat {
            task: seat.task.clone(),
            session: seat.session,
            must_end: Some(format!(
                "{}{}",
                kill_prefix(seat.session, quiet.answered_at),
                quiet.failed_kills + 1
            )),
        },
        Action::Replace {
            task: seat.task.clone(),
            session: seat.session,
            reason: STILL_SILENT.to_string(),
        },
    ]
}

fn ask(seat: &SeatFacts, why: &str) -> Action {
    Action::AskAboutSeat(Ask {
        task: seat.task.clone(),
        session: seat.session,
        key: ask_key(seat.session, seat.silence.answered_at),
        words: format!("task {}, session {}: {why}.", seat.task, seat.session),
    })
}

fn ask_key(session: Uuid, answered_at: Option<DateTime<Utc>>) -> String {
    format!("silent-needs-you:{session}:{}", since(answered_at))
}

fn kill_prefix(session: Uuid, answered_at: Option<DateTime<Utc>>) -> String {
    format!("silent-kill-failed:{session}:{}:", since(answered_at))
}

pub fn has_ended(report: &KillReport, exited: Option<bool>) -> bool {
    match (report.process_exited, exited) {
        (Some(true), _) | (_, Some(true)) => true,
        (None, None) => report.closed,
        _ => false,
    }
}

pub struct Look<'a> {
    pub persist: &'a PersistHandle,
    pub run: &'a str,
    pub seated: &'a Seated,
    pub told: &'a Told,
    pub now: DateTime<Utc>,
}

pub async fn observe(look: &Look<'_>, session: Uuid, has_open_request: bool) -> (bool, Silence) {
    match read(look, session, has_open_request).await {
        Ok(found) => found,
        Err(error) => {
            log_unread(look.run, session, &error);
            let unknown = Silence {
                is_working: true,
                ..Silence::default()
            };
            (false, unknown)
        }
    }
}

fn log_unread(run: &str, session: Uuid, error: &anyhow::Error) {
    tracing::warn!(run, session_id = %session, %error, "fleet supervisor: what a seat is doing could not be read, so it is left alone this pass");
}

async fn read(
    look: &Look<'_>,
    session: Uuid,
    has_open_request: bool,
) -> anyhow::Result<(bool, Silence)> {
    let persist = look.persist;
    let Some(id) = persist.resolve_session_db_id(&session.to_string()).await? else {
        return Ok((false, Silence::default()));
    };
    let last = persist.fleet().seat_last_step(id).await?;
    let unread = unread_mail(persist, id, look.now).await?;
    let was_woken = unread.is_some_and(|mail| mail.last_wake.is_some());
    let answered_at = last.and_then(|step| step.answered_at);
    let silence = Silence {
        is_working: has_open_request || last.is_some_and(|step| step.is_working),
        is_waiting: was_woken && waits(look, session, id).await?,
        has_failed: last.is_some_and(|step| step.has_failed),
        answered_at,
        ended_at: last.map(|step| step.ended_at),
        wake_delivered_at: unread.and_then(|mail| mail.wake_delivered_at),
        failed_kills: look.told.count(&kill_prefix(session, answered_at)),
        has_asked: look.told.already(&ask_key(session, answered_at)),
    };
    Ok((unread.is_some(), silence))
}

async fn waits(look: &Look<'_>, session: Uuid, session_db_id: i64) -> anyhow::Result<bool> {
    let conditions = look.persist.fleet().waits_of_sessions(&[session]).await?;
    if conditions.iter().any(|wait| wait.state == ARMED) {
        return Ok(true);
    }
    let commands = look.persist.fleet().seat_commands(session_db_id).await?;
    if stop_commands::has_one_to_wait_for(&commands, look.now) {
        return Ok(true);
    }
    let Some(seat) = look.seated.seat(session) else {
        return Ok(false);
    };
    Ok(stop_facts::awaits_own_check(look.persist, look.run, (&seat.name, session)).await)
}

pub async fn note_for_operator(
    persist: &PersistHandle,
    fleet: Uuid,
    holder: Uuid,
    (task, words): (Option<&str>, &str),
) -> Result<(), String> {
    let title = super::needs_you_title(task);
    let tags = [format!("fleet:{fleet}")];
    let note = NewSessionNote {
        kind: Some("note"),
        title: &title,
        body: Some(words),
        status: Some("operator"),
        tags: Some(&tags),
        data: None,
    };
    persist
        .fleet()
        .create_session_note(holder, note)
        .await
        .map(|_| ())
        .map_err(|err| err.to_string())
}

pub async fn ask_once(
    persist: &PersistHandle,
    (run, fleet): (&str, Uuid),
    coordinator: Option<Uuid>,
    ask: &Ask,
) -> Result<(), String> {
    let holder = coordinator.unwrap_or(ask.session);
    note_for_operator(persist, fleet, holder, (Some(&ask.task), &ask.words)).await?;
    told::mark(persist, run, std::slice::from_ref(&ask.key)).await;
    Ok(())
}
