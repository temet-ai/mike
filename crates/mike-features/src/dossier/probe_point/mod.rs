pub mod compose;
pub mod questions;
pub mod state;

#[cfg(test)]
mod policy_tests;
#[cfg(test)]
mod tests;

use std::sync::LazyLock;
use std::time::Duration;

use serde_json::json;

pub use compose::{PROBE_AT, Verdict, compose};
pub use questions::{POINT, QUESTION_SET};
pub use state::{Candidate, Reason};

use super::asking::{Asking, Questions, ask_open};
use crate::llm::decisions::env::DecisionEnv;
use crate::llm::decisions::point::{Asked, Decider};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::reuse::recent_answers;
use crate::session_state::actors::{self, EVERY_KIND, Inputs, Policy, SessionView, decide};
use crate::session_state::{KindRule, SessionKind};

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

struct AskedOf<'a>(&'a Decider);

impl Questions for AskedOf<'_> {
    type Item = Candidate;

    const GROUP: usize = GROUP;
    const MAX_CALLS: usize = MAX_CALLS;

    async fn stored(&self, group: &[&Candidate]) -> Vec<usize> {
        let Some((_, asked)) = recent_answers(
            self.0.persist(),
            POINT,
            QUESTION_SET,
            &state::state(group),
            REUSE_FOR,
        )
        .await
        else {
            return Vec::new();
        };
        let found = compose(&asked, group);
        if self.0.applies() {
            remember(&found);
        }
        let answered = |c: &Candidate| found.iter().any(|v| v.session_id == c.session_id);
        (0..group.len())
            .filter(|index| answered(group[*index]))
            .collect()
    }

    async fn ask(&self, group: &[&Candidate]) -> Asked {
        ask_group(self.0, group).await
    }
}

pub const POLICY: Policy = Policy::new(POINT, EVERY_KIND);

fn kind_still_open(view: &SessionView) -> bool {
    matches!(view.kind, None | Some(SessionKind::Unknown))
        || view
            .kind_rule
            .is_none_or(|rule| rule == KindRule::Probe || rule.rank() < KindRule::Probe.rank())
}

async fn still_open(env: &DecisionEnv, candidates: Vec<Candidate>) -> Vec<Candidate> {
    let ids: Vec<i64> = candidates.iter().map(|c| c.session_id).collect();
    let views = actors::views_for(env.persist(), &ids).await;
    let now = chrono::Utc::now();
    let inputs = Inputs::with_cap(actors::cap());
    candidates
        .into_iter()
        .filter(|c| {
            views.get(&c.session_id).is_none_or(|view| {
                kind_still_open(view) && decide(view, &POLICY, inputs, now).acts()
            })
        })
        .collect()
}

pub async fn fill(env: &DecisionEnv, candidates: Vec<Candidate>) -> Asking {
    let wanted = still_open(env, pending(candidates)).await;
    if wanted.is_empty() {
        return Asking::NotAsked;
    }
    let Some(decider) = env.decider(POINT) else {
        return Asking::NotAsked;
    };
    let wanted: Vec<&Candidate> = wanted.iter().collect();
    ask_open(&AskedOf(&decider), &wanted).await
}

async fn ask_group(decider: &Decider, group: &[&Candidate]) -> Asked {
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
    asked
}
