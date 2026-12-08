pub mod compose;
pub mod questions;
pub mod state;

#[cfg(test)]
mod tests;

use std::sync::LazyLock;
use std::time::Duration;

use serde_json::json;

pub use compose::{PROBE_AT, Verdict, compose};
pub use questions::{POINT, QUESTION_SET};
pub use state::{Candidate, Reason};

use crate::llm::decisions::env::{DecisionEnv, Pace};
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::reuse::recent_answers;

const GROUP: usize = 5;
const MAX_CALLS: usize = 4;
const MAX_REMEMBERED: usize = 20_000;
const MAX_LOOKUPS: usize = 4;
const REUSE_FOR: Duration = Duration::from_secs(7 * 24 * 3600);

static VERDICTS: LazyLock<crate::bounded_map::BoundedMap<i64, bool>> =
    LazyLock::new(|| crate::bounded_map::BoundedMap::new(MAX_REMEMBERED));

pub fn verdict(session_id: i64) -> Option<bool> {
    VERDICTS.get(&session_id)
}

#[cfg(any(test, feature = "test-seams"))]
pub fn remember_verdict_for_test(session_id: i64, is_probe: bool) {
    VERDICTS.insert(session_id, is_probe);
}

fn remember(found: &[Verdict]) {
    for v in found {
        VERDICTS.insert(v.session_id, v.is_probe);
    }
}

fn pending(candidates: Vec<Candidate>) -> Vec<Candidate> {
    candidates
        .into_iter()
        .filter(|c| !VERDICTS.contains(&c.session_id))
        .take(GROUP * MAX_CALLS * MAX_LOOKUPS)
        .collect()
}

async fn reuse_group(decider: &Decider, group: &[&Candidate]) -> bool {
    let Some((_, asked)) = recent_answers(
        decider.persist(),
        POINT,
        QUESTION_SET,
        &state::state(group),
        REUSE_FOR,
    )
    .await
    else {
        return false;
    };
    let found = compose(&asked, group);
    if decider.applies() {
        remember(&found);
    }
    true
}

pub async fn fill(env: &DecisionEnv, candidates: Vec<Candidate>) {
    let wanted = pending(candidates);
    if wanted.is_empty() {
        return;
    }
    let Some(decider) = env.decider(POINT) else {
        return;
    };
    let refs: Vec<&Candidate> = wanted.iter().collect();
    let mut pace = Pace::new(MAX_CALLS);
    for group in refs.chunks(GROUP) {
        if reuse_group(&decider, group).await {
            continue;
        }
        if !pace.may_ask() {
            break;
        }
        let asked = decider
            .ask(
                QUESTION_SET,
                state::state(group),
                questions::questions(group),
                DecisionSubject {
                    session_id: group.first().map(|c| c.session_id),
                    ..DecisionSubject::default()
                },
                json!({ "probe_at": PROBE_AT }),
            )
            .await;
        pace.spent(&asked);
        let found = compose(&asked, group);
        let score = if found.is_empty() {
            0.0
        } else {
            found.iter().map(Verdict::score).sum::<f64>() / found.len() as f64
        };
        let applied = if found.is_empty() || !decider.applies() {
            "none"
        } else {
            remember(&found);
            "chosen"
        };
        let sessions: Vec<_> = found
            .iter()
            .map(|v| json!({ "session_id": v.session_id, "is_probe": v.is_probe }))
            .collect();
        decider
            .mark(
                &asked,
                asked.composed(json!({ "score": score, "sessions": sessions })),
                applied,
            )
            .await;
    }
}
