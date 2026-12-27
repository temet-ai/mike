pub mod compose;
pub mod effective;
pub mod exchanges;
pub mod ledger;
pub mod live;
pub mod questions;
pub mod state;

#[cfg(test)]
mod effective_tests;
#[cfg(test)]
mod effects_tests;
#[cfg(test)]
mod ledger_tests;
#[cfg(test)]
mod tests;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::digest::JudgeVerdict;
use super::verdict_write::JudgeCall;
use crate::llm::decisions::point::{Asked, Decider};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{ItemEffect, NotAsked, Trace};
use crate::point_evidence::numbers::{Numbers, with_numbers};
use crate::store::persistence::PersistHandle;
pub use compose::{SessionDecision, compose, held_to_the_ledger};
use exchanges::Exchange;
pub use ledger::Ledger;
use questions::{OUTCOME, QUALITY};
pub use questions::{POINT, QUESTION_SET};

#[derive(Debug, Clone)]
pub struct SessionJev {
    pub decision: SessionDecision,
    pub asked: Asked,
}

pub fn subject_key(session_id: i64, turns: i64) -> String {
    format!("session:{session_id}/turns:{turns}")
}

pub fn numbers_of(ledger: &Ledger, exchanges: &[Exchange]) -> Numbers {
    let mut numbers = ledger.numbers();
    numbers.extend(exchanges::numbers(exchanges));
    numbers
}

fn numbered(facts: Value, ledger: Option<&Ledger>, exchanges: &[Exchange]) -> Value {
    let Some(ledger) = ledger else {
        return facts;
    };
    let numbers = numbers_of(ledger, exchanges);
    let of_each = [OUTCOME, QUALITY].map(|question| (question.to_owned(), numbers.clone()));
    with_numbers(facts, of_each.into())
}

const CONSUMER: &str = "session_record";
const NOTHING_DONE: &str = "none";
const ORDINARY_VERDICT_STANDS: &str = "ordinary_verdict";
const NO_VERDICT_STORED: &str = "no_verdict_stored";
const UNANSWERED: &str = "unanswered";

fn unused(question: &str, why: &str) -> ItemEffect {
    ItemEffect {
        overridden_by: Some(why.to_owned()),
        ..ItemEffect::new(question, CONSUMER, NOTHING_DONE)
    }
}

fn none_used(why: &str) -> Vec<ItemEffect> {
    vec![unused(OUTCOME, why), unused(QUALITY, why)]
}

pub fn effects(decision: &SessionDecision, verdict: Option<i64>) -> Vec<ItemEffect> {
    if live::keeps_model(decision) {
        return none_used(ORDINARY_VERDICT_STANDS);
    }
    let Some(verdict) = verdict else {
        return none_used(NO_VERDICT_STORED);
    };
    let stored = |question: &str, effective: Value| ItemEffect {
        effective: Some(effective),
        overridden_by: decision.held_back.map(str::to_owned),
        destination: Some(format!("session_verdict:{verdict}")),
        ..ItemEffect::new(question, CONSUMER, "store")
    };
    let quality = decision.quality.map_or_else(
        || unused(QUALITY, decision.held_back.unwrap_or(UNANSWERED)),
        |quality| stored(QUALITY, json!(compose::level_of(quality))),
    );
    vec![stored(OUTCOME, json!(decision.outcome)), quality]
}

fn applied(effects: &[ItemEffect]) -> &'static str {
    if effects.iter().any(|effect| effect.action != NOTHING_DONE) {
        "sent"
    } else {
        NOTHING_DONE
    }
}

fn subject_of(session_db_id: i64, whole: &WholeSession) -> DecisionSubject {
    let ledger = whole.ledger.as_ref();
    DecisionSubject {
        session_id: Some(session_db_id),
        trace: Trace {
            subject_key: ledger.map(|ledger| subject_key(session_db_id, ledger.turns)),
            known_until: Some(whole.as_of),
            ..Trace::default()
        },
        ..DecisionSubject::default()
    }
}

#[derive(Debug, Clone)]
pub struct WholeSession {
    pub exchanges: Vec<Exchange>,
    pub ledger: Option<Ledger>,
    pub as_of: DateTime<Utc>,
}

pub async fn whole_session(
    persist: &PersistHandle,
    session_db_id: i64,
    as_of: DateTime<Utc>,
) -> Option<WholeSession> {
    let (ledger, exchanges) = tokio::join!(
        ledger::load(persist, session_db_id, as_of),
        exchanges::load(persist, session_db_id, as_of),
    );
    Some(WholeSession {
        exchanges: exchanges?,
        ledger,
        as_of,
    })
}

pub async fn database_clock(persist: &PersistHandle) -> Option<DateTime<Utc>> {
    crate::metrics::time_db("session_judge_clock", async {
        sqlx::query_scalar("SELECT clock_timestamp()")
            .fetch_one(persist.pool())
            .await
    })
    .await
    .map_err(|error| tracing::warn!(%error, "the clock of the database could not be read"))
    .ok()
}

pub async fn whole_session_now(
    persist: &PersistHandle,
    session_db_id: i64,
) -> Option<WholeSession> {
    let now = database_clock(persist).await?;
    whole_session(persist, session_db_id, now).await
}

pub async fn decide(
    decider: &Decider,
    session_db_id: i64,
    as_of: DateTime<Utc>,
) -> Option<SessionJev> {
    let whole = whole_session(decider.persist(), session_db_id, as_of).await?;
    decide_about(decider, session_db_id, &whole).await
}

pub async fn decide_about(
    decider: &Decider,
    session_db_id: i64,
    whole: &WholeSession,
) -> Option<SessionJev> {
    let WholeSession {
        exchanges, ledger, ..
    } = whole;
    let facts = state::state(exchanges, ledger.as_ref());
    let subject = subject_of(session_db_id, whole);
    if exchanges.is_empty() {
        let why = NotAsked::EvidenceMissing("the session has no turn");
        decider.not_asked(QUESTION_SET, &facts, &subject, why);
        return None;
    }
    let asked = decider
        .ask(
            QUESTION_SET,
            numbered(facts, ledger.as_ref(), exchanges),
            questions::questions(),
            subject,
            json!({ "outcome_at": compose::OUTCOME_AT }),
        )
        .await;
    let decision = compose(&asked).map(|decision| match ledger {
        Some(ledger) => held_to_the_ledger(decision, ledger),
        None => decision,
    });
    match decision {
        Some(decision) if decider.applies() => Some(SessionJev { decision, asked }),
        other => {
            let score = other.as_ref().map_or(0.0, |d| d.confidence);
            let half_answered = other.is_none() && !asked.failed();
            let effects = if half_answered {
                none_used(UNANSWERED)
            } else {
                Vec::new()
            };
            let composed = asked.composed(json!({ "score": score }));
            decider
                .mark_items(&asked, composed, NOTHING_DONE, &effects)
                .await;
            None
        }
    }
}

pub fn apply(verdict: &mut JudgeVerdict, decision: &SessionDecision) {
    verdict.outcome = decision.outcome.to_owned();
    verdict.quality_score = decision.quality.unwrap_or(0.0);
    verdict.quality_unknown = decision.quality.is_none();
}

pub fn synthesized(decision: &SessionDecision) -> JudgeVerdict {
    let mut verdict = JudgeVerdict {
        outcome: String::new(),
        quality_score: 0.0,
        quality_unknown: false,
        rationale: decision.summary(),
        overview: String::new(),
        topics: Vec::new(),
        learnings: Vec::new(),
    };
    apply(&mut verdict, decision);
    verdict
}

pub fn reconcile(call: JudgeCall, jev: Option<&SessionJev>) -> JudgeCall {
    let decision = jev.map(|jev| &jev.decision);
    let settles = decision.filter(|decision| !live::keeps_model(decision));
    match (call, settles) {
        (JudgeCall::Verdict(mut verdict), Some(decision)) => {
            apply(&mut verdict, decision);
            JudgeCall::Verdict(verdict)
        }
        (JudgeCall::Failed, Some(decision)) => JudgeCall::Verdict(synthesized(decision)),
        (call, _) => call,
    }
}

async fn mark(decider: &Decider, jev: &SessionJev, composed: Value, verdict: Option<i64>) {
    let effects = effects(&jev.decision, verdict);
    decider
        .mark_items(
            &jev.asked,
            jev.asked.composed(composed),
            applied(&effects),
            &effects,
        )
        .await;
}

pub async fn mark_stored(decider: &Decider, jev: &SessionJev, verdict: Option<i64>) {
    mark(decider, jev, jev.decision.json(), verdict).await;
}
