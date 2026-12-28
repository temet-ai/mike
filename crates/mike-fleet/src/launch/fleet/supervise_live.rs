use crate::store::persistence::fleet_repo::FleetPersist as _;
use chrono::Utc;
use uuid::Uuid;

use super::facts::{Observed, STOP_KILL, seat_facts};
use super::sight::{Closer, Sight, close_silent, watched_since};
use super::silence::{self, Look, ask_once, has_ended, look_again, note_for_operator};
use super::{Action, Effects, SeatFacts, SystemClock, finished_tasks, payload, run};
use crate::base_state::BaseState;
use crate::launch::fleet::definition::FleetDefinition;
use crate::launch::fleet::events::{
    EventPayload, FleetEvent, NewFleetEvent, SeatClosed, SeatFirstRequest, SeatLaunchConfirmed,
};
use crate::launch::fleet::plan::ControlSeats;
use crate::launch::fleet::seated::Seated;
use crate::launch::fleet::shutdown::{STOPPING, seat_exit};
use crate::launch::fleet::status::FleetStatus;
use crate::launch::fleet::told;
use crate::launch::kill_for_server;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::fleet::{FleetRow, UnsettledFleetLaunch};
use crate::types::SortOrder;

struct Live<'a> {
    state: &'a BaseState,
    persist: &'a PersistHandle,
    run: &'a str,
    fleet: Uuid,
    coordinator: Option<Uuid>,
}

impl Live<'_> {
    async fn record(&self, task: Option<&str>, session: Option<Uuid>, body: EventPayload) {
        let event = NewFleetEvent {
            run_id: self.run.to_string(),
            task: task.map(str::to_string),
            session_uuid: session,
            payload: body,
        };
        if let Err(err) = self.persist.fleet().append_fleet_event(&event).await {
            tracing::warn!(error = %err, run = %self.run, "fleet supervisor: an event could not be recorded");
        }
    }

    async fn close(&self, task: &str, session: Uuid, reason: &str) {
        let body = EventPayload::SeatClosed(SeatClosed {
            reason: reason.to_string(),
        });
        self.record(Some(task), Some(session), body).await;
    }

    async fn clear_seat(&self, task: &str, session: Uuid, state: String) -> Result<(), String> {
        tracing::info!(task, session_id = %session, %state, "fleet supervisor: the seat is closed in the event record; staffing seats the task again");
        Ok(())
    }

    async fn needs_you(&self, task: Option<&str>, words: &str) -> Result<(), String> {
        let Some(coordinator) = self.coordinator else {
            return Err("the run records no coordinator to hold the note".to_string());
        };
        note_for_operator(self.persist, self.fleet, coordinator, (task, words)).await
    }

    async fn exited(&self, session: Uuid, launches: &[UnsettledFleetLaunch]) -> Option<bool> {
        let config = self.state.config();
        let address = &config.inspect_listen_addr;
        let mut seen = None;
        for seat in launches
            .iter()
            .filter(|l| l.opened && l.session_uuid == Some(session))
        {
            match seat_exit::observe(self.persist, address, self.run, seat).await {
                Ok(Some(true)) => return Some(true),
                Ok(Some(false)) => seen = Some(false),
                Ok(None) | Err(_) => {}
            }
        }
        seen
    }
}

#[async_trait::async_trait]
impl Closer for Live<'_> {
    async fn has_open_request(&self, session: Uuid) -> bool {
        let session = session.to_string();
        if self.state.in_flight.is_session_busy(&session) {
            return true;
        }
        let store = self.state.store.read().await;
        store
            .requests_by_session_id(&session)
            .into_iter()
            .any(|request| self.persist.request_row_pending(request))
    }

    async fn sight(&self, session: Uuid) -> Result<Sight, String> {
        look_again(self.persist, session)
            .await
            .map_err(|err| err.to_string())
    }

    async fn close_and_see(&self, session: Uuid) -> Result<(), String> {
        let report = kill_for_server(self.state, session)
            .await
            .map_err(|err| err.to_string())?;
        let launches = self
            .persist
            .fleet()
            .unsettled_fleet_launches(self.run)
            .await
            .map_err(|err| err.to_string())?;
        if has_ended(&report, self.exited(session, &launches).await) {
            return Ok(());
        }
        Err(report
            .note
            .unwrap_or_else(|| "its process was not seen to end".to_string()))
    }

    async fn count_failed(&self, key: &str) {
        told::mark(self.persist, self.run, &[key.to_string()]).await;
    }
}

#[async_trait::async_trait]
impl Effects for Live<'_> {
    async fn apply(&self, action: &Action) -> Result<(), String> {
        match action {
            Action::KillSeat {
                session,
                must_end: Some(order),
                ..
            } => close_silent(self, *session, order).await,
            Action::KillSeat { session, .. } => kill_for_server(self.state, *session)
                .await
                .map(|_| ())
                .map_err(|err| err.to_string()),
            Action::StopKill { task, session } => {
                let killed = kill_for_server(self.state, *session).await;
                self.close(task, *session, STOP_KILL).await;
                killed.map(|_| ()).map_err(|err| err.to_string())
            }
            Action::Relaunch {
                task,
                session,
                attempt,
            } => {
                self.close(task, *session, super::RELAUNCHED).await;
                let state = format!(
                    "relaunching (attempt {attempt} of {}): the seat made no first request in time",
                    super::RELAUNCHES
                );
                self.clear_seat(task, *session, state).await
            }
            Action::Replace {
                task,
                session,
                reason,
            } => {
                self.close(task, *session, reason).await;
                self.clear_seat(task, *session, format!("replaced: {reason}"))
                    .await
            }
            Action::RouteSuspect {
                task,
                session,
                words,
            } => {
                self.close(task, *session, "launch route suspect").await;
                self.needs_you(Some(task), words).await
            }
            Action::NeedsYou { task, words } => self.needs_you(task.as_deref(), words).await,
            Action::AskAboutSeat(ask) => {
                ask_once(self.persist, (self.run, self.fleet), self.coordinator, ask).await
            }
            Action::RecordLaunchFailed { task, session, .. }
            | Action::RecordProcessGone { task, session, .. }
            | Action::RecordUnkillable { task, session } => {
                if let Some(body) = payload(action) {
                    self.record(Some(task), Some(*session), body).await;
                }
                Ok(())
            }
            Action::KillCheck { .. }
            | Action::RequeueCheck { .. }
            | Action::FailCheck { .. }
            | Action::SlotSuspect { .. } => Ok(()),
        }
    }
}

async fn observed(
    live: &Live<'_>,
    look: &Look<'_>,
    session: Uuid,
    launches: &[UnsettledFleetLaunch],
    stopping: bool,
) -> Observed {
    let has_open_request = live.has_open_request(session).await;
    let persist = live.persist;
    let db_id = persist
        .resolve_session_db_id(&session.to_string())
        .await
        .ok()
        .flatten();
    let last_seen = match db_id {
        Some(id) => persist.session_last_request_at(id).await.ok().flatten(),
        None => None,
    };
    let (unread_mail, silence) = silence::observe(look, session, has_open_request).await;
    Observed {
        last_seen,
        unread_mail,
        process_gone: live.exited(session, launches).await == Some(true),
        stopping,
        confirmed_by_request: last_seen.is_some(),
        silence,
    }
}

async fn confirm(live: &Live<'_>, seat: &SeatFacts, events: &[FleetEvent]) {
    let already = events.iter().any(|e| {
        e.session_uuid == Some(seat.session)
            && e.kind == crate::launch::fleet::events::EventKind::SeatLaunchConfirmed
    });
    if already {
        return;
    }
    let first = match live
        .persist
        .resolve_session_db_id(&seat.session.to_string())
        .await
    {
        Ok(Some(id)) => live
            .persist
            .fetch_session_request_summaries_paginated(id, 0, 1, SortOrder::Asc)
            .await
            .ok()
            .and_then(|(rows, _)| rows.first().map(|r| r.id)),
        _ => None,
    };
    let Some(request) = first else { return };
    let (task, session) = (Some(seat.task.as_str()), Some(seat.session));
    live.record(
        task,
        session,
        EventPayload::SeatFirstRequest(SeatFirstRequest {
            request_id: i64::try_from(request).unwrap_or(0),
        }),
    )
    .await;
    live.record(
        task,
        session,
        EventPayload::SeatLaunchConfirmed(SeatLaunchConfirmed {
            launch_id: seat.launch_id,
        }),
    )
    .await;
}

fn log_away(run: &str) {
    tracing::info!(
        run,
        "fleet supervisor: this machine slept or the passes stood still, so this pass decides nothing"
    );
}

pub async fn pass(
    state: &BaseState,
    persist: &PersistHandle,
    row: &FleetRow,
    def: &FleetDefinition,
    status: &FleetStatus,
) -> Vec<Action> {
    let Some(run_id) = row.run_id.as_deref() else {
        return Vec::new();
    };
    let now = Utc::now();
    let Some(watched_since) = watched_since(run_id, now, state.started_at.elapsed()) else {
        log_away(run_id);
        return Vec::new();
    };
    let finished = finished_tasks(status);
    let Ok(events) = persist.fleet().fleet_events_since(run_id, 0).await else {
        return Vec::new();
    };
    let launches = persist
        .fleet()
        .unsettled_fleet_launches(run_id)
        .await
        .unwrap_or_default();
    let live = Live {
        state,
        persist,
        run: run_id,
        fleet: row.fleet_uuid,
        coordinator: ControlSeats::recorded(def).coordinator,
    };
    let seated = Seated::from_record(def, &events, &launches);
    let told = told::load(persist, run_id).await;
    let look = Look {
        persist,
        run: run_id,
        seated: &seated,
        told: &told,
        now,
        watched_since,
    };
    let stopping = row.state == STOPPING;
    let mut seats = Vec::new();
    let mut started = Vec::new();
    for task in def.tasks.keys() {
        let Some(session) =
            crate::launch::fleet::definition::task_run(status, task).and_then(|run| run.session)
        else {
            continue;
        };
        if finished.contains(task) && !stopping {
            continue;
        }
        let seen = observed(&live, &look, session, &launches, stopping).await;
        if let Some(facts) = seat_facts(task, session, &events, &seen) {
            if seen.confirmed_by_request {
                confirm(&live, &facts, &events).await;
                started.push((task.clone(), session));
            }
            seats.push(facts);
        }
    }
    crate::launch::fleet::questions::deliver_held(persist, run_id, &started).await;
    run(&live, &SystemClock, &seats, &[], &[]).await
}
