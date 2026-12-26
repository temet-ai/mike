use std::collections::BTreeMap;
use std::sync::LazyLock;

use chrono::{DateTime, Utc};
use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::config::{Mode, Point};
use super::stop_commands::{BackgroundCommand, awaited, captured_commands};
use super::stop_facts::StopFacts;
use super::{FleetDecisions, text};
use crate::llm::decisions::Question;
use crate::llm::decisions::point::{Asked, Decider, noul, record_outcome};
use crate::llm::decisions::record::DecisionSubject;
use crate::session_state::actors::{self, Policy, SEATS};

pub const POLICY: Policy = Policy::new("fleet_stop_check", SEATS).skipping_ended();

pub const QUESTION_SET: &str = "fleet_stop_check_v1";
pub const CLAIM_ABOVE: f64 = 0.6;
pub const WAITING_ABOVE: f64 = 0.6;
pub const UNANSWERED_ABOVE: f64 = 0.6;
const MESSAGE_HEAD_BYTES: usize = 600;
const MESSAGE_TAIL_BYTES: usize = 900;
pub const COMMAND_HEAD_BYTES: usize = 200;

const UNANSWERED_ONCE: &str = "the stop check got no answer, so this stop is sent back once. If work is left, go on with it. If the task is done, or you wait for something or are blocked, say which and stop again";
const UNANSWERED_AGAIN: &str =
    "the stop check got no answer and the seat was already sent back once";

const CLAIMS_DONE: &str = "final_message_claims_done";
const WAITING: &str = "waiting_on_something_running";
const UNANSWERED: &str = "question_to_coordinator_unanswered";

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
    Step::Ask
}

pub fn message_for_jev(message: &str) -> String {
    if message.len() <= MESSAGE_HEAD_BYTES + MESSAGE_TAIL_BYTES {
        return message.to_owned();
    }
    format!(
        "{}{}",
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

pub fn compose(asked: &Asked, request: &StopRequest) -> (Decision, String, f64) {
    if asked.failed() {
        return without_an_answer(request);
    }
    let claims = asked.noul(CLAIMS_DONE).unwrap_or(0.0);
    let waiting = asked.noul(WAITING).unwrap_or(0.0);
    let unanswered = asked.noul(UNANSWERED).unwrap_or(0.0);
    if claims > CLAIM_ABOVE {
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
    let score = 1.0 - claims.max(waiting).max(unanswered);
    (
        Decision::PushBack,
        "the seat stopped without saying it is done, waiting or blocked".to_owned(),
        score,
    )
}

static PUSHED: LazyLock<DashMap<Uuid, (i64, DateTime<Utc>)>> = LazyLock::new(DashMap::new);

pub fn pushback_label(facts: &StopFacts, pushed_at: DateTime<Utc>) -> &'static str {
    if facts.worked_since(pushed_at) {
        "right"
    } else {
        "wrong"
    }
}

pub fn still_open(facts: &StopFacts, since: DateTime<Utc>) -> Option<String> {
    match code_step(facts, &StopRequest::default()) {
        Step::Settled(Decision::PushBack, reason) => Some(reason),
        Step::Ask if facts.last_report_at.is_none_or(|at| at < since) => {
            Some(format!("task {} has no report yet", facts.task))
        }
        _ => None,
    }
}

async fn own_command_running(
    decider: &Decider,
    session: Uuid,
    running: &[BackgroundCommand],
) -> Option<String> {
    if running.is_empty() {
        return None;
    }
    let known = captured_commands(decider.persist(), session).await;
    awaited(running, &known, Utc::now())
        .map(|command| text::head(&command.command, COMMAND_HEAD_BYTES).to_owned())
}

async fn label_earlier_pushback(decider: &Decider, session: Uuid, facts: &StopFacts) {
    let Some((_, (record, pushed_at))) = PUSHED.remove(&session) else {
        return;
    };
    record_outcome(
        decider.persist(),
        record,
        pushback_label(facts, pushed_at),
        "next_stop_facts",
        json!({
            "pushed_at": pushed_at,
            "last_change_at": facts.last_change_at,
            "last_commit_at": facts.last_commit_at,
            "last_report_at": facts.last_report_at,
            "last_check_finished_at": facts.last_check.as_ref().and_then(|c| c.finished_at),
        }),
    )
    .await;
}

pub async fn judge(
    decider: &Decider,
    (facts, request): (&StopFacts, &StopRequest),
    (session, session_db_id, fleet_id): (Uuid, Option<i64>, i64),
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
    let subject = DecisionSubject {
        session_id: session_db_id,
        fleet_run_id: Some(fleet_id),
        seat: Some(facts.seat.clone()),
        ..DecisionSubject::default()
    };
    let thresholds = json!({
        "claim_above": CLAIM_ABOVE,
        "waiting_above": WAITING_ABOVE,
        "unanswered_above": UNANSWERED_ABOVE,
    });
    let asked = decider
        .ask(
            QUESTION_SET,
            state,
            questions(!message.is_empty()),
            subject,
            thresholds,
        )
        .await;
    let (decision, reason, score) = compose(&asked, request);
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
        Decision::PushBack => "pushed_back",
        Decision::LetThrough => "let_through",
        Decision::Off => "none",
    };
    decider.mark(&asked, asked.composed(verdict), applied).await;
    if decision == Decision::PushBack
        && !asked.failed()
        && let Some(record) = asked.record_id
    {
        PUSHED.insert(session, (record, Utc::now()));
    }
    (decision, reason)
}

pub async fn answer(
    decisions: Option<&FleetDecisions>,
    mode: Mode,
    (mut facts, request): (StopFacts, StopRequest),
    (session, fleet_id): (Uuid, i64),
) -> StopAnswer {
    let Some(decider) = decisions.and_then(|d| d.decider(Point::StopCheck, mode)) else {
        PUSHED.remove(&session);
        return StopAnswer::off("the stop check is off for this seat");
    };
    facts.own_command_running =
        own_command_running(&decider, session, &request.background_commands).await;
    label_earlier_pushback(&decider, session, &facts).await;
    let (decision, reason) = match code_step(&facts, &request) {
        Step::Settled(decision, reason) if decider.applies() => (decision, reason),
        Step::Settled(..) => (Decision::Off, "the stop check is in shadow mode".to_owned()),
        Step::Ask => {
            let db_id = decider
                .persist()
                .resolve_session_db_id(&session.to_string())
                .await
                .ok()
                .flatten();
            judge(&decider, (&facts, &request), (session, db_id, fleet_id)).await
        }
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
#[path = "stop_command_db_tests.rs"]
mod command_db_tests;

#[cfg(test)]
#[path = "stop_unanswered_db_tests.rs"]
mod unanswered_db_tests;
