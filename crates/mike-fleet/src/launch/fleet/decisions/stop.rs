use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::config::{Mode, Point};
use super::stop_commands::{BackgroundAgent, BackgroundCommand, agent_waited_for, waited_for};
use super::stop_facts::{ReportStanding, StopFacts};
use super::stop_trace::{
    applied_as, effects, keep_what_the_rule_said, overruled_by, place_of, subject_of,
};
use super::{FleetDecisions, text};
use crate::launch::fleet::learned::{self, learning};
use crate::llm::decisions::Question;
use crate::llm::decisions::point::{Asked, Decider, noul};
use crate::session_state::actors::{self, Policy, SEATS};

pub const POLICY: Policy = Policy::new("fleet_stop_check", SEATS).skipping_ended();

pub const QUESTION_SET: &str = "fleet_stop_check_v2";
pub const CLAIM_ABOVE: f64 = 0.6;
pub const WAITING_ABOVE: f64 = 0.6;
pub const UNANSWERED_ABOVE: f64 = 0.6;
pub const PUSHES_WITHOUT_DELIVERY: i64 = 2;
const MESSAGE_HEAD_BYTES: usize = 1200;
const MESSAGE_TAIL_BYTES: usize = 2400;
const CUT: &str = "\n... cut here ...\n";
pub const COMMAND_HEAD_BYTES: usize = 200;

const UNANSWERED_ONCE: &str = "the stop check got no answer, so this stop is sent back once. If work is left, go on with it. If the task is done, or you wait for something or are blocked, say which and stop again";
const UNANSWERED_AGAIN: &str =
    "the stop check got no answer and the seat was already sent back once";

pub const CLAIMS_DONE: &str = "final_message_claims_done";
pub const WAITING: &str = "waiting_on_something_running";
pub const UNANSWERED: &str = "question_to_coordinator_unanswered";

#[derive(Debug, Clone, Default, Deserialize)]
pub struct StopRequest {
    #[serde(default)]
    pub final_message: Option<String>,
    #[serde(default)]
    pub stop_hook_active: bool,
    #[serde(default)]
    pub probe: bool,
    #[serde(default)]
    pub background_commands: Vec<BackgroundCommand>,
    #[serde(default)]
    pub background_agents: Vec<BackgroundAgent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Off,
    LetThrough,
    PushBack,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StopAnswer {
    pub decision: Decision,
    pub reason: String,
    pub facts: Option<StopFacts>,
}

impl StopAnswer {
    pub fn active() -> Self {
        Self {
            decision: Decision::LetThrough,
            reason: "the stop check is active for this seat".to_owned(),
            facts: None,
        }
    }

    pub fn off(reason: &str) -> Self {
        Self {
            decision: Decision::Off,
            reason: reason.to_owned(),
            facts: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Settled(Decision, String),
    Ask,
}

pub fn code_step(facts: &StopFacts, request: &StopRequest) -> Step {
    if facts.check_passed_after_change {
        return Step::Settled(
            Decision::LetThrough,
            "a check passed after the last change".to_owned(),
        );
    }
    if facts.own_check_running {
        return Step::Settled(
            Decision::LetThrough,
            "the seat's own check is queued or running and its result arrives by mail".to_owned(),
        );
    }
    if let Some(command) = &facts.own_command_running {
        return Step::Settled(
            Decision::LetThrough,
            format!(
                "the seat's own background command is still running and wakes the seat when it ends: {command}"
            ),
        );
    }
    if let Some(agent) = &facts.own_agent_running {
        return Step::Settled(
            Decision::LetThrough,
            format!(
                "the seat still owes a report, and its own agent is running and wakes the seat when it ends: {agent}"
            ),
        );
    }
    if facts.unchecked_changes() {
        if facts.check_running {
            return Step::Settled(
                Decision::LetThrough,
                "a check is running and will report the result".to_owned(),
            );
        }
        if request.stop_hook_active {
            return Step::Settled(
                Decision::LetThrough,
                "the seat was already sent back once".to_owned(),
            );
        }
        return Step::Settled(
            Decision::PushBack,
            format!(
                "{} changed file(s) are uncommitted and no check has passed since; run fleet_check, then fleet_commit",
                facts.uncommitted.len()
            ),
        );
    }
    if facts.report_filed_awaiting_verdict {
        return Step::Settled(
            Decision::LetThrough,
            format!(
                "the report for task {} is filed and waits for its verdict",
                facts.task
            ),
        );
    }
    if facts.report == ReportStanding::Passed {
        return Step::Settled(
            Decision::LetThrough,
            format!("the report for task {} passed", facts.task),
        );
    }
    Step::Ask
}

pub fn message_for_jev(message: &str) -> String {
    if message.len() <= MESSAGE_HEAD_BYTES + MESSAGE_TAIL_BYTES {
        return message.to_owned();
    }
    format!(
        "{}{CUT}{}",
        text::head(message, MESSAGE_HEAD_BYTES),
        text::tail(message, MESSAGE_TAIL_BYTES)
    )
}

pub fn questions(with_message: bool) -> BTreeMap<String, Question> {
    let mut asked = BTreeMap::from([
        (
            WAITING.to_owned(),
            noul(
                "Is the seat waiting on something that is running or on someone else, such as a check, a build permit, a reply to its mail, or a verdict on its report?",
                "The seat is waiting for something outside its control to finish or arrive.",
                "The seat is not waiting for anything; it stopped on its own.",
            ),
        ),
        (
            UNANSWERED.to_owned(),
            noul(
                "Did the seat ask the coordinator a question that is still unanswered?",
                "A question the seat asked is open and the seat cannot continue until it is answered.",
                "There is no open question the seat is blocked on.",
            ),
        ),
    ]);
    if with_message {
        asked.insert(
            CLAIMS_DONE.to_owned(),
            noul(
                "Does the final message say that the task is finished?",
                "The final message states that the work for the task is complete.",
                "The final message does not claim the task is complete.",
            ),
        );
    }
    asked
}

fn without_an_answer(request: &StopRequest) -> (Decision, String, f64) {
    let (decision, reason) = if request.stop_hook_active {
        (Decision::LetThrough, UNANSWERED_AGAIN)
    } else {
        (Decision::PushBack, UNANSWERED_ONCE)
    };
    (decision, reason.to_owned(), 1.0)
}

pub fn compose(
    asked: &Asked,
    (facts, request): (&StopFacts, &StopRequest),
) -> (Decision, String, f64) {
    let (decision, reason, score) = composed(asked, (facts, request));
    if decision == Decision::PushBack && facts.earlier_pushes >= PUSHES_WITHOUT_DELIVERY {
        return (
            Decision::LetThrough,
            format!(
                "the seat was sent back {} times without a commit or a report since",
                facts.earlier_pushes
            ),
            score,
        );
    }
    (decision, reason, score)
}

fn composed(
    asked: &Asked,
    (facts, request): (&StopFacts, &StopRequest),
) -> (Decision, String, f64) {
    if asked.failed() {
        return without_an_answer(request);
    }
    let claims = asked.noul(CLAIMS_DONE).unwrap_or(0.0);
    let waiting = asked.noul(WAITING).unwrap_or(0.0);
    let unanswered = asked.noul(UNANSWERED).unwrap_or(0.0);
    let undelivered = facts.undelivered().filter(|_| claims > CLAIM_ABOVE);
    if claims > CLAIM_ABOVE && undelivered.is_none() {
        return (
            Decision::LetThrough,
            "the final message says the task is done".to_owned(),
            claims,
        );
    }
    if waiting > WAITING_ABOVE {
        return (
            Decision::LetThrough,
            "the seat is waiting on something outside its control".to_owned(),
            waiting,
        );
    }
    if unanswered > UNANSWERED_ABOVE {
        return (
            Decision::LetThrough,
            "the seat is blocked on an unanswered question".to_owned(),
            unanswered,
        );
    }
    if request.stop_hook_active {
        return (
            Decision::LetThrough,
            "the seat was already sent back once".to_owned(),
            0.5,
        );
    }
    if let Some(undelivered) = undelivered {
        return (
            Decision::PushBack,
            format!(
                "the final message says the task is done, but {undelivered}. Finish it and file fleet_report, or say what you wait for"
            ),
            claims,
        );
    }
    let score = 1.0 - claims.max(waiting).max(unanswered);
    (
        Decision::PushBack,
        "the seat stopped without saying it is done, waiting or blocked".to_owned(),
        score,
    )
}

pub fn still_open(facts: &StopFacts, since: DateTime<Utc>) -> Option<String> {
    match code_step(facts, &StopRequest::default()) {
        Step::Settled(Decision::PushBack, reason) => Some(reason),
        Step::Ask if facts.last_report_at.is_none_or(|at| at < since) => {
            let since = facts
                .last_report_at
                .map_or("yet", |_| "since you started it");
            Some(format!("task {} has no report {since}", facts.task))
        }
        _ => None,
    }
}

pub async fn judge(
    decider: &Decider,
    (facts, request): (&StopFacts, &StopRequest),
    (session_db_id, fleet_id): (Option<i64>, i64),
) -> (Decision, String) {
    if let Some(db_id) = session_db_id
        && let Some(skip) = actors::decide_one(decider.persist(), &POLICY, db_id)
            .await
            .skip()
    {
        return (
            Decision::Off,
            format!("the stop check leaves this seat alone ({})", skip.as_str()),
        );
    }
    let message = message_for_jev(request.final_message.as_deref().unwrap_or(""));
    let state: Value = facts.state(&message);
    let place = place_of(session_db_id, Utc::now());
    let mut subject = subject_of(facts, (session_db_id, fleet_id), &place);
    if request
        .final_message
        .as_ref()
        .is_some_and(|said| said.len() > MESSAGE_HEAD_BYTES + MESSAGE_TAIL_BYTES)
    {
        subject.trace.cut.push("final_message".to_owned());
    }
    let thresholds = json!({
        "claim_above": CLAIM_ABOVE,
        "waiting_above": WAITING_ABOVE,
        "unanswered_above": UNANSWERED_ABOVE,
    });
    let asking = questions(!message.is_empty());
    let about: Vec<String> = asking.keys().cloned().collect();
    let known = learned::stop::by_question(&state, asking.keys());
    let asked = decider
        .ask(
            QUESTION_SET,
            learning(state, known),
            asking,
            subject,
            thresholds,
        )
        .await;
    let (decision, reason, score) = compose(&asked, (facts, request));
    let verdict = json!({
        "score": score,
        "task": facts.task,
        "seat": facts.seat,
        "decision": decision,
    });
    if !decider.applies() {
        decider.mark(&asked, asked.composed(verdict), "none").await;
        return (Decision::Off, "the stop check is in shadow mode".to_owned());
    }
    let applied = match decision {
        _ if asked.failed() => "none",
        decision => applied_as(decision),
    };
    decider
        .mark_items(
            &asked,
            asked.composed(verdict),
            applied,
            &effects(
                (&asked, &about),
                (applied, overruled_by(&asked, (facts, request), decision)),
                &place,
            ),
        )
        .await;
    (decision, reason)
}

pub async fn answer(
    decisions: Option<&FleetDecisions>,
    mode: Mode,
    (mut facts, request): (StopFacts, StopRequest),
    (session, fleet_id): (Uuid, i64),
) -> StopAnswer {
    let Some(decider) = decisions.and_then(|d| d.decider(Point::StopCheck, mode)) else {
        return StopAnswer::off("the stop check is off for this seat");
    };
    facts.own_command_running =
        waited_for(decider.persist(), session, &request.background_commands)
            .await
            .map(|command| text::head(&command.command, COMMAND_HEAD_BYTES).to_owned());
    if facts.undelivered().is_some() {
        let agents = &request.background_agents;
        facts.own_agent_running =
            agent_waited_for(decider.persist(), session, agents, facts.last_report_at)
                .await
                .map(|agent| text::head(&agent, COMMAND_HEAD_BYTES).to_owned());
    }
    let db_id = decider
        .persist()
        .resolve_session_db_id(&session.to_string())
        .await
        .ok()
        .flatten();
    let of = (db_id, fleet_id);
    let (decision, reason) = match code_step(&facts, &request) {
        Step::Settled(decision, reason) => {
            keep_what_the_rule_said(&decider, (&facts, &request), of, decision).await;
            if decider.applies() {
                (decision, reason)
            } else {
                (Decision::Off, "the stop check is in shadow mode".to_owned())
            }
        }
        Step::Ask => judge(&decider, (&facts, &request), of).await,
    };
    StopAnswer {
        decision,
        reason,
        facts: Some(facts),
    }
}

#[cfg(test)]
#[path = "stop_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "stop_db_tests.rs"]
pub mod db_tests;

#[cfg(test)]
#[path = "stop_waiting_seat.rs"]
pub mod waiting_seat;

#[cfg(test)]
#[path = "stop_command_db_tests.rs"]
mod command_db_tests;

#[cfg(test)]
#[path = "stop_unanswered_db_tests.rs"]
mod unanswered_db_tests;
