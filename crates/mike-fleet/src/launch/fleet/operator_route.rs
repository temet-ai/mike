use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use super::definition::FleetDefinition;
use super::learned::outcome::{self, acting_on, by_rule, came_to, done, overruled, yes};
use super::learned::{self, learning};
use super::leaves::tell_seat;
use super::operator_rules::{asked_before, only_the_operator};
use crate::base_state::BaseState;
use crate::llm::decisions::Question;
use crate::llm::decisions::point::{Asked, Decider, noul};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::text::tail_chars;
use crate::llm::decisions::trace::Trace;
use crate::session_state::actors::{self, Policy, SEATS};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::session_notes::{
    NoteOrder, SessionNoteFilter, SessionNoteRow, SessionNoteUpdate,
};

pub const POINT: &str = "needs_operator";
pub const QUESTION_SET: &str = "needs_operator_v2";
pub const TAG: &str = "routed-to-coordinator";
pub const ROUTE_BELOW: f64 = 0.3;
pub const NEEDS: &str = "needs_operator";
pub const ROUTED_FOR: Duration = Duration::minutes(30);
const COORDINATOR: Policy = Policy::new("needs_operator", SEATS)
    .skipping_ended()
    .uncounted();
const BODY_CHARS: usize = 1500;
const TASK_CHARS: usize = 400;
const NOTES_READ: i64 = 20;

#[derive(Default)]
pub struct Asking<'a> {
    pub source: &'static str,
    pub seat: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    pub task: Option<&'a str>,
    pub fleet_rules: &'a [String],
    pub earlier_decisions: &'a [String],
}

pub struct Judged {
    pub asked: Asked,
    pub needs: Option<f64>,
}

pub fn questions() -> BTreeMap<String, Question> {
    BTreeMap::from([(
        NEEDS.to_owned(),
        noul(
            "A seat of a fleet raised a question for the operator, the person who owns the fleet. Does the question need the operator, or could the fleet's coordinator answer it?",
            "Only the operator can answer it: it asks for a decision about scope, priorities, money, credentials, access or a ruling the fleet's rules reserve to the operator.",
            "The coordinator can answer it: it asks about the fleet's own tasks, files, seats or order of work, or about something the fleet's rules and the repository already settle.",
        ),
    )])
}

pub fn state(asking: &Asking<'_>) -> Value {
    json!({
        "raised_through": asking.source,
        "seat": asking.seat,
        "title": asking.title,
        "seat_task": asking.task.map(|task| tail_chars(task, TASK_CHARS)),
        "fleet_rules": asking.fleet_rules,
        "decisions_already_tried": asking.earlier_decisions,
        "body_tail": tail_chars(asking.body, BODY_CHARS),
    })
}

pub fn still_with_the_coordinator(since: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    now - since < ROUTED_FOR
}

pub fn compose(asked: &Asked) -> Option<f64> {
    if asked.failed() {
        return None;
    }
    asked.noul(NEEDS)
}

pub fn routes_to_coordinator(needs: Option<f64>) -> bool {
    needs.is_some_and(|p| p < ROUTE_BELOW)
}

pub async fn ask(decider: &Decider, asking: &Asking<'_>, subject: DecisionSubject) -> Judged {
    let facts = state(asking);
    let known = BTreeMap::from([(NEEDS.to_owned(), learned::needs_operator::features(&facts))]);
    let asked = decider
        .ask(
            QUESTION_SET,
            learning(facts, known),
            questions(),
            subject,
            json!({"route_below": ROUTE_BELOW}),
        )
        .await;
    let needs = compose(&asked);
    Judged { asked, needs }
}

impl Judged {
    pub fn will_route(&self, decider: &Decider) -> bool {
        decider.applies() && routes_to_coordinator(self.needs)
    }

    pub async fn finish(&self, decider: &Decider, routed: bool, of: String) {
        let applied = match (self.needs, routed) {
            (None, _) => "none",
            (Some(_), true) => "sent",
            (Some(_), false) => "let_through",
        };
        let score = self.needs.map_or(1.0, |p| if routed { 1.0 - p } else { p });
        let untold = !routed && self.will_route(decider);
        let effect = overruled(
            untold.then_some("the_coordinator_was_not_told"),
            acting_on(
                self.needs.map(|_| (!routed).to_string()),
                came_to(NEEDS, (outcome::OPERATOR, of), applied),
            ),
        );
        decider
            .mark_items(
                &self.asked,
                self.asked.composed(json!({"score": score})),
                applied,
                &[effect],
            )
            .await;
    }
}

async fn keep_what_the_rule_said(
    decider: &Decider,
    asking: &Asking<'_>,
    subject: DecisionSubject,
    (rule, of): (&'static str, String),
) {
    let asked = decider.settled_by_rule(
        QUESTION_SET,
        &state(asking),
        &questions(),
        &subject,
        by_rule(rule, [(NEEDS, yes(true))]),
    );
    let applied = done(decider, "let_through");
    let effect = came_to(NEEDS, (outcome::OPERATOR, of), applied);
    decider
        .mark_items(&asked, json!({"rule": rule}), applied, &[effect])
        .await;
}

struct Fleet {
    id: i64,
    def: FleetDefinition,
    coordinator: Uuid,
}

async fn fleet_of(persist: &PersistHandle, session: Uuid) -> Option<Fleet> {
    let row = persist
        .fleet()
        .find_fleet_for_session(session)
        .await
        .ok()
        .flatten()?;
    let def = FleetDefinition::from_value(&row.definition).ok()?;
    let coordinator = coordinator_session(&def)?;
    Some(Fleet {
        id: row.id,
        def,
        coordinator,
    })
}

async fn can_answer(persist: &PersistHandle, coordinator: Uuid) -> bool {
    let Ok(Some(id)) = persist
        .resolve_session_db_id(&coordinator.to_string())
        .await
    else {
        return false;
    };
    actors::decide_one(persist, &COORDINATOR, id)
        .await
        .skip()
        .is_none()
}

async fn was_routed_before(persist: &PersistHandle, session: Uuid, note: &SessionNoteRow) -> bool {
    let filter = SessionNoteFilter {
        kind: None,
        status: None,
        tag: Some(TAG),
        q: None,
        order: NoteOrder::NewestFirst,
        limit: NOTES_READ,
        offset: 0,
    };
    let Ok(routed) = persist.launch().fetch_session_notes(session, filter).await else {
        return true;
    };
    routed.iter().any(|earlier| {
        earlier.note_uuid == note.note_uuid || asked_before(&earlier.title, &note.title)
    })
}

fn named(of: &str) -> Trace {
    Trace {
        subject_key: Some(of.to_owned()),
        ..Trace::default()
    }
}

fn coordinator_session(def: &FleetDefinition) -> Option<Uuid> {
    def.coordinator.session.as_deref()?.trim().parse().ok()
}

pub fn question_name(of: Uuid) -> String {
    let id = of.simple().to_string();
    format!("question {}", id.get(..8).unwrap_or_default())
}

fn mail_body(asking: &Asking<'_>, needs: f64, of: Uuid) -> String {
    let name = question_name(of);
    format!(
        "[mike routing] {} raised a question for the operator that the decision model judged you can answer ({:.0}% that it needs the operator): {}\n{}\nAnswer the seat yourself in a message that names {name}. If you cannot, escalate it to the operator.",
        asking.seat,
        needs * 100.0,
        asking.title,
        asking.body
    )
}

pub fn spawn_note(state: &BaseState, session: Uuid, note: &SessionNoteRow) {
    if note.status.as_deref() != Some("operator") {
        return;
    }
    let Some(decider) = state.decision_env().and_then(|env| env.decider(POINT)) else {
        return;
    };
    let Some(persist) = state.persist().cloned() else {
        return;
    };
    let note = note.clone();
    state.tracker.spawn(async move {
        route_note(&decider, &persist, session, &note).await;
    });
}

pub async fn route_note(
    decider: &Decider,
    persist: &PersistHandle,
    session: Uuid,
    note: &SessionNoteRow,
) {
    let Some(fleet) = fleet_of(persist, session).await else {
        return;
    };
    if fleet.coordinator == session {
        return;
    }
    let seated = fleet
        .def
        .tasks
        .iter()
        .find(|(_, task)| super::report::task_session(task) == Some(session));
    let task = seated.map(|(id, task)| format!("{id} {}: {}", task.name, task.brief));
    let seat = seated
        .and_then(|(_, task)| task.seat.clone())
        .unwrap_or_else(|| session.to_string());
    let asking = Asking {
        source: "operator note",
        seat: &seat,
        title: &note.title,
        body: &note.body,
        task: task.as_deref(),
        fleet_rules: &fleet.def.rules,
        earlier_decisions: &[],
    };
    let of = format!("note:{}", note.note_uuid);
    let subject = DecisionSubject {
        trace: named(&of),
        session_id: persist
            .resolve_session_db_id(&session.to_string())
            .await
            .ok()
            .flatten(),
        fleet_run_id: Some(fleet.id),
        seat: Some(seat.clone()),
        message_uuid: Some(note.note_uuid),
        ..DecisionSubject::default()
    };
    let rule = match only_the_operator(&note.title, &note.body) {
        Some(kind) => Some(kind),
        None if was_routed_before(persist, session, note).await => Some("asked_before"),
        None if !can_answer(persist, fleet.coordinator).await => Some("coordinator_has_ended"),
        None => None,
    };
    if let Some(rule) = rule {
        keep_what_the_rule_said(decider, &asking, subject, (rule, of)).await;
        return;
    }
    let judged = ask(decider, &asking, subject).await;
    let routed = judged.will_route(decider)
        && tag_and_mail(persist, fleet.coordinator, note, &asking, &judged).await;
    judged.finish(decider, routed, of).await;
}

async fn tag_and_mail(
    persist: &PersistHandle,
    coordinator: Uuid,
    note: &SessionNoteRow,
    asking: &Asking<'_>,
    judged: &Judged,
) -> bool {
    let mut tags = note.tags.clone();
    if !tags.iter().any(|tag| tag == TAG) {
        tags.push(TAG.to_owned());
    }
    let update = SessionNoteUpdate {
        tags: Some(&tags),
        ..SessionNoteUpdate::default()
    };
    if let Err(error) = persist
        .fleet()
        .update_session_note(note.note_uuid, update)
        .await
    {
        tracing::warn!(%error, note = %note.note_uuid, "needs_operator: could not mark the note as routed");
        return false;
    }
    tell_seat(
        persist,
        coordinator,
        &mail_body(asking, judged.needs.unwrap_or(0.0), note.note_uuid),
    )
    .await;
    true
}

pub struct Escalation<'a> {
    pub run: &'a str,
    pub problem_id: Uuid,
    pub task: Option<&'a str>,
    pub raised_by: &'a str,
    pub question: &'a str,
    pub reason: &'a str,
}

async fn decisions_tried(persist: &PersistHandle, escalation: &Escalation<'_>) -> Vec<String> {
    let events = persist
        .fleet()
        .fleet_events_since(escalation.run, 0)
        .await
        .unwrap_or_default();
    super::problems::Ledger::from_events(&events)
        .get(escalation.problem_id)
        .map(|problem| problem.decisions.clone())
        .unwrap_or_default()
}

pub async fn route_escalation(
    decider: &Decider,
    persist: &PersistHandle,
    def: &FleetDefinition,
    escalation: &Escalation<'_>,
) -> bool {
    let Some(coordinator) = coordinator_session(def) else {
        return false;
    };
    if coordinator.to_string() == escalation.raised_by {
        return false;
    }
    let tried = decisions_tried(persist, escalation).await;
    let asking = Asking {
        source: "problem escalation",
        seat: escalation.raised_by,
        title: escalation.question,
        body: escalation.reason,
        task: escalation.task,
        fleet_rules: &def.rules,
        earlier_decisions: &tried,
    };
    let of = format!("problem:{}", escalation.problem_id);
    let subject = DecisionSubject {
        message_uuid: Some(escalation.problem_id),
        trace: named(&of),
        ..DecisionSubject::default()
    };
    let rule = match only_the_operator(escalation.question, escalation.reason) {
        Some(kind) => Some(kind),
        None if !can_answer(persist, coordinator).await => Some("coordinator_has_ended"),
        None => None,
    };
    if let Some(rule) = rule {
        keep_what_the_rule_said(decider, &asking, subject, (rule, of)).await;
        return false;
    }
    let judged = ask(decider, &asking, subject).await;
    let routed = judged.will_route(decider)
        && super::problems::mark_routed(
            persist,
            escalation.run,
            escalation.problem_id,
            escalation.task,
            escalation.question,
        )
        .await
        .is_ok();
    if routed {
        tell_seat(
            persist,
            coordinator,
            &mail_body(&asking, judged.needs.unwrap_or(0.0), escalation.problem_id),
        )
        .await;
    }
    judged.finish(decider, routed, of).await;
    routed
}

#[cfg(test)]
#[path = "operator_route_tests.rs"]
mod tests;
