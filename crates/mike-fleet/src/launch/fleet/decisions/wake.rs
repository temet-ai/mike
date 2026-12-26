use std::collections::BTreeMap;

use serde_json::{Value, json};
use uuid::Uuid;

use super::config::{Mode, Point};
use super::wake_rules::{Dependency, dependency, must_wake};
use super::{FleetDecisions, text};
use crate::base_state::BaseState;
use crate::launch::fleet::definition::FleetDefinition;
use crate::launch::fleet::learned::outcome::{self, acting_on, by_rule, came_to, done, picked};
use crate::launch::fleet::learned::{self, learning};
use crate::launch::fleet::seated::Seated;
use crate::launch::seat_fact::is_fleet_seat;
use crate::llm::decisions::Question;
use crate::llm::decisions::point::{Asked, Decider, choice};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{ItemEffect, passed_over};
use crate::session_state::actors::{self, Policy, SEATS};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::launch_repo::LaunchPersist as _;

pub const POLICY: Policy = Policy::new("fleet_wake_check", SEATS).skipping_ended();

pub const QUESTION_SET: &str = "fleet_wake_check_v2";
pub const HOLD_ABOVE: f64 = 0.6;
const MESSAGE_TAIL_BYTES: usize = 1500;
const BRIEF_HEAD_BYTES: usize = 600;
const FILES_SHOWN: usize = 30;
const CLIENT_DELIVERS: &str = "the_client_delivers_the_mail";
pub const WAKE_QUESTION: &str = "wake";

#[derive(Debug, Clone)]
pub struct Mail<'a> {
    pub to: Uuid,
    pub from: Option<Uuid>,
    pub in_reply_to_id: Option<i64>,
    pub body: &'a str,
    pub sender_label: Option<&'a str>,
    pub message_uuid: Option<Uuid>,
}

pub struct SeatContext {
    pub def: FleetDefinition,
    pub seat: String,
    pub task: String,
    pub mode: Mode,
    pub fleet_id: i64,
    pub run: String,
    pub sender_task: Option<String>,
}

pub fn questions() -> BTreeMap<String, Question> {
    BTreeMap::from([(
        WAKE_QUESTION.to_owned(),
        choice(
            "Should this message wake the seat now, or can it wait for the seat's next turn?",
            &[
                (
                    "wake",
                    "The seat must see this now: it asks the seat for something, answers it, changes what the seat is doing, or concerns the files the seat owns.",
                ),
                (
                    "not_yet",
                    "The message is about this fleet's work but not about the seat's task, so the seat can read it with its next turn.",
                ),
                (
                    "unrelated",
                    "The message is not about the seat's task or files at all.",
                ),
            ],
        ),
    )])
}

fn comes_after(def: &FleetDefinition, later: &str, earlier: &str) -> bool {
    def.tasks
        .get(later)
        .is_some_and(|task| task.after.iter().any(|before| before == earlier))
}

pub fn state(seat: &SeatContext, mail: &Mail<'_>, dependency: &Dependency) -> Value {
    let task = seat.def.tasks.get(&seat.task);
    let sender = seat.sender_task.as_deref();
    let files: Vec<&String> = task
        .map(|t| t.files.iter().take(FILES_SHOWN).collect())
        .unwrap_or_default();
    json!({
        "seat_task": task.map(|t| t.name.as_str()),
        "seat_task_brief": task.map(|t| text::head(&t.brief, BRIEF_HEAD_BYTES)),
        "seat_owned_files": files,
        "message_from": mail.sender_label,
        "sender_task": sender.and_then(|id| seat.def.tasks.get(id)).map(|t| t.name.as_str()),
        "sender_task_waits_for_the_seats_task": sender.is_some_and(|id| comes_after(&seat.def, id, &seat.task)),
        "seat_task_waits_for_the_senders_task": sender.is_some_and(|id| comes_after(&seat.def, &seat.task, id)),
        "seat_is_working": dependency.is_working,
        "minutes_since_the_seats_last_step": dependency.idle_minutes,
        "unread_messages": dependency.unread,
        "same_message_sent_before": dependency.sent_before,
        "message": text::tail(mail.body, MESSAGE_TAIL_BYTES),
    })
}

pub fn compose(asked: &Asked) -> (bool, f64) {
    if asked.failed() {
        return (false, 1.0);
    }
    match asked.choice(WAKE_QUESTION) {
        Some((key, p)) if key != "wake" && p >= HOLD_ABOVE => (true, p),
        Some((_, p)) => (false, p),
        None => (false, 1.0),
    }
}

pub async fn seat_context(
    persist: &PersistHandle,
    to: Uuid,
    from: Option<Uuid>,
) -> Option<SeatContext> {
    if !is_fleet_seat(persist, to).await {
        return None;
    }
    let row = persist.fleet().find_fleet_for_session(to).await.ok()??;
    if row.state != "running" {
        return None;
    }
    let run = row.run_id.clone()?;
    let def = FleetDefinition::from_value(&row.definition).ok()?;
    let seated = Seated::of_run(persist, &run, &def).await;
    let task = seated.task_of(to)?.to_owned();
    let seat = seated.seat(to)?.name.clone();
    let mode = def.session_decision_mode(Point::WakeCheck, &seated, to);
    Some(SeatContext {
        def,
        seat,
        task,
        mode,
        fleet_id: row.id,
        run,
        sender_task: from
            .and_then(|from| seated.task_of(from))
            .map(str::to_owned),
    })
}

fn from_fleet_control(def: &FleetDefinition, from: Uuid) -> bool {
    let named = [&def.coordinator, &def.acceptance]
        .into_iter()
        .filter_map(|seat| seat.session.as_deref()?.trim().parse::<Uuid>().ok());
    let mut control = named;
    control.any(|session| session == from)
}

async fn answers_own_message(persist: &PersistHandle, mail: &Mail<'_>) -> bool {
    let Some(reply_to) = mail.in_reply_to_id else {
        return false;
    };
    let Ok(Some(to_id)) = persist.resolve_session_db_id(&mail.to.to_string()).await else {
        return false;
    };
    persist
        .launch()
        .reply_answers_session(reply_to, to_id)
        .await
        .unwrap_or(true)
}

pub struct HoldCandidate {
    decider: Decider,
    seat: SeatContext,
    dependency: Dependency,
}

impl HoldCandidate {
    pub fn applies(&self) -> bool {
        self.decider.applies()
    }

    pub async fn decide(&self, persist: &PersistHandle, mail: &Mail<'_>) -> bool {
        judge(&self.decider, (&self.seat, &self.dependency), mail, persist).await
    }
}

pub async fn hold_candidate(state: &BaseState, mail: &Mail<'_>) -> Option<HoldCandidate> {
    let persist = state.persist()?;
    hold_candidate_with(persist, FleetDecisions::from_state(state).as_ref(), mail).await
}

pub async fn hold_candidate_with(
    persist: &PersistHandle,
    decisions: Option<&FleetDecisions>,
    mail: &Mail<'_>,
) -> Option<HoldCandidate> {
    let from = mail.from?;
    if crate::client_stages::serves(&mail.to.to_string(), crate::client_stages::MAIL) {
        if is_fleet_seat(persist, mail.to).await {
            passed_over(persist, Point::WakeCheck.name(), CLIENT_DELIVERS, 1);
        }
        return None;
    }
    let seat = seat_context(persist, mail.to, Some(from)).await?;
    if from_fleet_control(&seat.def, from) {
        return None;
    }
    let decider = decisions.and_then(|d| d.decider(Point::WakeCheck, seat.mode))?;
    if answers_own_message(persist, mail).await {
        return None;
    }
    let dependency = dependency(persist, &seat, mail, from).await?;
    if let Some(rule) = must_wake(&seat, mail, &dependency) {
        keep_what_the_rule_said(&decider, (&seat, &dependency), mail, rule).await;
        return None;
    }
    Some(HoldCandidate {
        decider,
        seat,
        dependency,
    })
}

fn subject_of(seat: &SeatContext, mail: &Mail<'_>, session_id: Option<i64>) -> DecisionSubject {
    DecisionSubject {
        session_id,
        fleet_run_id: Some(seat.fleet_id),
        seat: Some(seat.seat.clone()),
        message_uuid: mail.message_uuid,
        ..DecisionSubject::default()
    }
}

pub fn acted_on(asked: &Asked, held: bool) -> Option<String> {
    let (picked, _) = asked.choice(WAKE_QUESTION)?;
    Some(if held { picked } else { "wake" }.to_owned())
}

fn effect(mail: &Mail<'_>, action: &str) -> ItemEffect {
    let message = mail
        .message_uuid
        .map_or_else(String::new, |uuid| format!("message:{uuid}"));
    came_to(WAKE_QUESTION, (outcome::MAIL, message), action)
}

async fn keep_what_the_rule_said(
    decider: &Decider,
    (seat, dependency): (&SeatContext, &Dependency),
    mail: &Mail<'_>,
    rule: &'static str,
) {
    let asked = decider.settled_by_rule(
        QUESTION_SET,
        &state(seat, mail, dependency),
        &questions(),
        &subject_of(seat, mail, None),
        by_rule(rule, [(WAKE_QUESTION, picked("wake"))]),
    );
    let applied = done(decider, "sent");
    decider
        .mark_items(
            &asked,
            json!({"rule": rule}),
            applied,
            &[acting_on(Some("wake".to_owned()), effect(mail, applied))],
        )
        .await;
}

async fn judge(
    decider: &Decider,
    (seat, dependency): (&SeatContext, &Dependency),
    mail: &Mail<'_>,
    persist: &PersistHandle,
) -> bool {
    let session_id = persist
        .resolve_session_db_id(&mail.to.to_string())
        .await
        .ok()
        .flatten();
    if let Some(session_id) = session_id
        && actors::decide_one(persist, &POLICY, session_id)
            .await
            .skip()
            .is_some()
    {
        return false;
    }
    let subject = subject_of(seat, mail, session_id);
    let facts = state(seat, mail, dependency);
    let known = BTreeMap::from([(WAKE_QUESTION.to_owned(), learned::wake::features(&facts))]);
    let asked = decider
        .ask(
            QUESTION_SET,
            learning(facts, known),
            questions(),
            subject,
            json!({"hold_above": HOLD_ABOVE}),
        )
        .await;
    let (held, score) = compose(&asked);
    let held = held && decider.applies();
    let applied = if held {
        "held"
    } else if decider.applies() && !asked.failed() {
        "sent"
    } else {
        "none"
    };
    decider
        .mark_items(
            &asked,
            asked.composed(json!({"score": score})),
            applied,
            &[acting_on(acted_on(&asked, held), effect(mail, applied))],
        )
        .await;
    held
}

pub async fn counts_document(persist: &PersistHandle, fleet_id: i64) -> Value {
    let rows = crate::llm::decisions::store(persist)
        .applied_counts_by_seat(fleet_id, Point::WakeCheck.name())
        .await
        .unwrap_or_default();
    let mut seats: BTreeMap<String, BTreeMap<String, i64>> = BTreeMap::new();
    for row in rows {
        seats
            .entry(row.seat)
            .or_default()
            .insert(row.applied, row.count);
    }
    json!({
        "basis": "wake checks answered by the decision model, per seat: `held` waited for the seat's next turn, `sent` woke the seat; mail from the operator or the system, replies to the seat's own messages and mail from the fleet's control seats are never held and are not counted",
        "by_seat": seats,
    })
}

pub async fn honouring(state: &BaseState, session: Uuid) -> bool {
    let Some(persist) = state.persist() else {
        return false;
    };
    honouring_with(persist, state.in_force.toggles().decisions, session).await
}

pub async fn honouring_with(persist: &PersistHandle, layer_on: bool, session: Uuid) -> bool {
    if !layer_on {
        return false;
    }
    seat_context(persist, session, None)
        .await
        .is_some_and(|seat| seat.mode == Mode::On)
}

#[cfg(test)]
#[path = "wake_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "wake_db_tests.rs"]
mod db_tests;
