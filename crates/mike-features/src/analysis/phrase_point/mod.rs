pub mod compose;
pub mod features;
pub mod questions;
pub mod refined;
pub mod state;

#[cfg(test)]
mod refined_tests;
#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use tokio::sync::RwLock;

pub use compose::{EXCUSE_AT, compose, is_an_excuse, mean_confidence};
pub use questions::{POINT, QUESTION_SET};
pub use refined::{Refined, SettledBy};

use crate::llm::decisions::env::DecisionEnv;
use crate::llm::decisions::point::{Asked, Decider};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{ByRule, ItemEffect, ItemTrace, Trace};
use crate::point_evidence::numbers::with_numbers;
use crate::store::RequestStore;
use crate::store::models::{Diagnostic, RequestId};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::steerer_repo::SteererPersist as _;

pub const CONSUMER: &str = "diagnostic_reminder";

pub fn destination(request_id: i64) -> String {
    format!("findings_of_request:{request_id}")
}

pub fn item_key(request_id: i64, category: &str, start: usize) -> String {
    format!("request:{request_id}/{category}/{start}")
}

fn numbered_state(text: &str, found: &[Diagnostic]) -> serde_json::Value {
    let numbers = found
        .iter()
        .enumerate()
        .map(|(i, finding)| (questions::key(i), features::of(&state::item(text, finding))))
        .collect();
    with_numbers(state::state(text, found), numbers)
}

fn named(subject: DecisionSubject, found: &[Diagnostic]) -> DecisionSubject {
    let Some(request_id) = subject.request_id else {
        return subject;
    };
    let items = found
        .iter()
        .enumerate()
        .map(|(i, finding)| {
            let key = item_key(request_id, finding.category.as_str(), finding.match_range.0);
            (questions::key(i), ItemTrace::of(key))
        })
        .collect();
    DecisionSubject {
        trace: Trace {
            items,
            ..subject.trace
        },
        ..subject
    }
}

fn effects(request_id: Option<i64>, excuses: &[bool]) -> Vec<ItemEffect> {
    excuses
        .iter()
        .enumerate()
        .map(|(i, excuse)| ItemEffect {
            effective: Some(json!(excuse)),
            destination: request_id.filter(|_| *excuse).map(destination),
            ..ItemEffect::new(
                questions::key(i),
                CONSUMER,
                if *excuse { "remind" } else { "leave_out" },
            )
        })
        .collect()
}

async fn note_ruled(
    decider: &Decider,
    text: &str,
    ruled: &[Diagnostic],
    subject: &DecisionSubject,
) {
    if ruled.is_empty() || !decider.applies() {
        return;
    }
    let answers = (0..ruled.len())
        .map(|i| {
            let answer = crate::llm::decisions::Answer::Noul {
                noul: 0.0,
                confidence: None,
            };
            (questions::key(i), answer)
        })
        .collect();
    let asked = decider.settled_by_rule(
        QUESTION_SET,
        &numbered_state(text, ruled),
        &questions::questions(ruled.len()),
        &named(subject.clone(), ruled),
        ByRule {
            rule: "not_the_authors_own_words",
            answers,
        },
    );
    let marks = effects(subject.request_id, &vec![false; ruled.len()]);
    decider
        .mark_items(&asked, asked.composed(json!({})), "skipped", &marks)
        .await;
}

async fn ask(
    decider: &Decider,
    text: &str,
    open: &[Diagnostic],
    subject: DecisionSubject,
) -> (Asked, Option<Vec<bool>>) {
    let request_id = subject.request_id;
    let asked = decider
        .ask(
            QUESTION_SET,
            numbered_state(text, open),
            questions::questions(open.len()),
            named(subject, open),
            json!({ "excuse_at": EXCUSE_AT }),
        )
        .await;
    let excuses = compose(&asked, open.len());
    let score = mean_confidence(&asked, open.len());
    let dropped = decider.applies()
        && excuses
            .as_ref()
            .is_some_and(|flags| flags.iter().any(|excuse| !excuse));
    let applied = if dropped { "skipped" } else { "none" };
    let marks = match &excuses {
        Some(excuses) if decider.applies() => effects(request_id, excuses),
        _ => Vec::new(),
    };
    decider
        .mark_items(
            &asked,
            asked.composed(json!({ "score": score })),
            applied,
            &marks,
        )
        .await;
    (asked, excuses)
}

pub async fn refine(
    decider: &Decider,
    text: &str,
    found: &[Diagnostic],
    subject: DecisionSubject,
    within: Duration,
) -> Option<Refined> {
    if found.is_empty() {
        return None;
    }
    let by_place = Refined::by_place(text, found);
    let open = by_place.open();
    let ruled: Vec<Diagnostic> = found
        .iter()
        .enumerate()
        .filter(|(i, _)| !open.contains(i))
        .map(|(_, finding)| finding.clone())
        .collect();
    note_ruled(decider, text, &ruled, &subject).await;
    if open.is_empty() {
        return decider.applies().then_some(by_place);
    }
    let left: Vec<Diagnostic> = open.iter().map(|i| found[*i].clone()).collect();
    let answered = tokio::time::timeout(within, ask(decider, text, &left, subject)).await;
    if !decider.applies() {
        return None;
    }
    Some(match answered {
        Ok((asked, Some(excuses))) => Refined {
            record_id: asked.record_id,
            ..by_place.answered(&open, &excuses)
        },
        Ok((asked, None)) => Refined {
            record_id: asked.record_id,
            ..by_place
        },
        Err(_) => by_place,
    })
}

pub async fn remember(
    persist: &PersistHandle,
    request_id: i64,
    found: &[Diagnostic],
    refined: Refined,
) -> Refined {
    let rows = refined.rows(found);
    let stored = persist
        .steerer()
        .store_phrase_decisions(request_id, refined.record_id, &rows)
        .await;
    match stored {
        Ok(in_force) => refined.as_stored(found, &in_force),
        Err(error) => {
            tracing::warn!(%error, request_id, "phrase decisions could not be stored");
            refined
        }
    }
}

const STORED_WAIT: Duration = Duration::from_secs(30);

pub async fn filter_stored(
    env: &DecisionEnv,
    store: &Arc<RwLock<RequestStore>>,
    request_id: RequestId,
    text: &str,
) {
    let Some(decider) = env.decider(POINT) else {
        return;
    };
    let found = {
        let guard = store.read().await;
        guard
            .get(&request_id)
            .map(|req| (req.session_id.clone(), req.diagnostics.clone()))
    };
    let Some((session_id, diagnostics)) = found else {
        return;
    };
    let row_id = i64::try_from(request_id.as_u64()).ok();
    let subject = DecisionSubject {
        request_id: row_id,
        ..DecisionSubject::default()
    };
    let Some(refined) = refine(&decider, text, &diagnostics, subject, STORED_WAIT).await else {
        return;
    };
    let refined = match row_id {
        Some(row_id) => remember(env.persist(), row_id, &diagnostics, refined).await,
        None => refined,
    };
    let kept = refined.kept(diagnostics);
    {
        let mut guard = store.write().await;
        guard.update(&request_id, |req| req.diagnostics = kept.clone());
        if guard
            .latest_findings(&session_id)
            .is_some_and(|(latest, _)| latest == request_id)
        {
            guard.record_latest_findings(&session_id, request_id, &kept);
        }
    }
}
