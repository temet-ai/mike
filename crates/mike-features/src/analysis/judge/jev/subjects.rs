use chrono::Utc;

use super::TurnFacts;
use crate::analysis::exchange::{sources, turns_around};
use crate::analysis::judge::compared::turns_behind;
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::Trace;

const OLDER_TURN: &str = "older_turn";
const NEW_FOR: chrono::Duration = chrono::Duration::days(1);

fn is_older(facts: &TurnFacts<'_>) -> bool {
    let closed_at = facts.stop.closed_at;
    closed_at.is_some_and(|at| at + NEW_FOR < Utc::now())
}

fn subject(facts: &TurnFacts<'_>, beside: Vec<i64>) -> DecisionSubject {
    DecisionSubject {
        session_id: facts.session_id,
        operator_turn_id: Some(facts.turn_id),
        trace: Trace {
            trigger: is_older(facts).then_some(OLDER_TURN),
            sources: sources(std::iter::once(facts.turn_id).chain(beside)),
            ..Trace::default()
        },
        ..DecisionSubject::default()
    }
}

pub(super) fn stop_subject(facts: &TurnFacts<'_>) -> DecisionSubject {
    subject(facts, turns_behind(facts))
}

pub(super) fn reply_subject(facts: &TurnFacts<'_>) -> DecisionSubject {
    DecisionSubject {
        request_id: facts.stop.reply_request_id,
        ..subject(facts, turns_around(&facts.turn()))
    }
}
