pub mod compose;
pub mod features;
pub mod questions;
pub mod rules;
pub mod state;

#[cfg(test)]
mod policy_tests;
#[cfg(test)]
mod rules_tests;
#[cfg(test)]
mod tests;

use std::sync::LazyLock;
use std::time::Duration;

use serde_json::json;

pub use compose::{PROBE_AT, Verdict, compose};
pub use questions::{POINT, QUESTION_SET};
pub use rules::{ObservedWork, Settled, settle};
pub use state::{Candidate, Reason};

use super::asking::{Asking, Questions, ask_open};
use crate::llm::decisions::env::DecisionEnv;
use crate::llm::decisions::point::{Asked, Decider};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::remembered::{Answerer, Remembered};
use crate::llm::decisions::trace::{ByRule, ItemEffect, ItemTrace, Trace};
use crate::point_evidence::numbers::with_numbers;
use crate::session_state::actors::{self, EVERY_KIND, Inputs, Policy, SessionView, decide};
use crate::session_state::{KindRule, SessionKind};

const GROUP: usize = 5;
const MAX_CALLS: usize = 4;
const MAX_REMEMBERED: usize = 20_000;
const MAX_LOOKUPS: usize = 4;
const REUSE_FOR: Duration = Duration::from_secs(7 * 24 * 3600);

static RULED: LazyLock<crate::bounded_map::BoundedMap<i64, Settled>> =
    LazyLock::new(|| crate::bounded_map::BoundedMap::new(MAX_REMEMBERED));

static VERDICTS: LazyLock<Remembered<i64, bool>> =
    LazyLock::new(|| Remembered::new(MAX_REMEMBERED));

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Verdicts {
    #[default]
    LastGiven,
    Of(Answerer),
    Off,
}

impl Verdicts {
    pub fn in_force(env: Option<&DecisionEnv>) -> Self {
        let Some(env) = env else {
            return Self::LastGiven;
        };
        env.answerer(POINT, QUESTION_SET)
            .map_or(Self::Off, Self::Of)
    }

    pub fn on(&self, session_id: i64) -> Option<bool> {
        match self {
            Self::LastGiven => VERDICTS.last_given(&session_id),
            Self::Of(answerer) => VERDICTS.get(answerer, &session_id),
            Self::Off => None,
        }
    }
}

#[cfg(any(test, feature = "test-seams"))]
pub fn remember_verdict_for_test(session_id: i64, is_probe: bool) {
    VERDICTS.put(&Answerer::for_tests("a test"), session_id, is_probe);
}

fn remember(by: &Answerer, found: &[Verdict]) {
    for v in found {
        VERDICTS.put(by, v.session_id, v.is_probe);
    }
}

fn pending(by: &Answerer, candidates: Vec<Candidate>) -> Vec<Candidate> {
    candidates
        .into_iter()
        .filter(|c| settle(&c.work).is_none() && !VERDICTS.holds(by, &c.session_id))
        .take(GROUP * MAX_CALLS * MAX_LOOKUPS)
        .collect()
}

pub fn item_key(session_id: i64) -> String {
    format!("session:{session_id}")
}

fn subject(group: &[&Candidate]) -> DecisionSubject {
    let items = group
        .iter()
        .map(|c| {
            let item = ItemTrace {
                session_id: Some(c.session_id),
                ..ItemTrace::of(item_key(c.session_id))
            };
            (questions::key(c.session_id), item)
        })
        .collect();
    DecisionSubject {
        session_id: group.first().map(|c| c.session_id),
        trace: Trace {
            items,
            ..Trace::default()
        },
        ..DecisionSubject::default()
    }
}

pub fn numbered_state(group: &[&Candidate]) -> serde_json::Value {
    let numbers = group
        .iter()
        .map(|c| (questions::key(c.session_id), features::of(&state::item(c))))
        .collect();
    with_numbers(state::state(group), numbers)
}

fn effects(found: &[Verdict]) -> Vec<ItemEffect> {
    found
        .iter()
        .map(|v| ItemEffect {
            effective: Some(json!(v.is_probe)),
            destination: Some(item_key(v.session_id)),
            ..ItemEffect::new(
                questions::key(v.session_id),
                "session_class",
                if v.is_probe { "leave_out" } else { "keep" },
            )
        })
        .collect()
}

fn note_ruled(decider: &Decider, candidates: &[Candidate]) {
    for candidate in candidates {
        let Some(settled) = settle(&candidate.work) else {
            continue;
        };
        if RULED.get(&candidate.session_id) == Some(settled) {
            continue;
        }
        RULED.insert(candidate.session_id, settled);
        let is_probe = settled == Settled::DeclaredTest;
        let group = [candidate];
        let answer = crate::llm::decisions::Answer::Noul {
            noul: if is_probe { 1.0 } else { 0.0 },
            confidence: None,
        };
        decider.settled_by_rule(
            QUESTION_SET,
            &numbered_state(&group),
            &questions::questions(&group),
            &subject(&group),
            ByRule {
                rule: settled.code(),
                answers: [(questions::key(candidate.session_id), answer)].into(),
            },
        );
    }
}

struct AskedOf<'a>(&'a Decider, Answerer);

impl Questions for AskedOf<'_> {
    type Item = Candidate;

    const GROUP: usize = GROUP;
    const MAX_CALLS: usize = MAX_CALLS;

    async fn stored(&self, group: &[&Candidate]) -> Vec<usize> {
        let Some(asked) = self
            .0
            .reuse(
                QUESTION_SET,
                &numbered_state(group),
                &questions::questions(group),
                &subject(group),
                REUSE_FOR,
            )
            .await
        else {
            return Vec::new();
        };
        let found = compose(&asked, group);
        if self.0.applies() {
            remember(&self.1, &found);
            self.0
                .mark_items(
                    &asked,
                    asked.composed(json!({})),
                    "chosen",
                    &effects(&found),
                )
                .await;
        }
        let answered = |c: &Candidate| found.iter().any(|v| v.session_id == c.session_id);
        (0..group.len())
            .filter(|index| answered(group[*index]))
            .collect()
    }

    async fn ask(&self, group: &[&Candidate]) -> Asked {
        ask_group(self, group).await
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
    let Some(decider) = env.decider(POINT) else {
        return Asking::Unheard;
    };
    note_ruled(&decider, &candidates);
    let answerer = decider.answerer(QUESTION_SET);
    let wanted = still_open(env, pending(&answerer, candidates)).await;
    if wanted.is_empty() {
        return Asking::Unheard;
    }
    let wanted: Vec<&Candidate> = wanted.iter().collect();
    ask_open(&AskedOf(&decider, answerer), &wanted).await
}

async fn ask_group(AskedOf(decider, by): &AskedOf<'_>, group: &[&Candidate]) -> Asked {
    let asked = decider
        .ask(
            QUESTION_SET,
            numbered_state(group),
            questions::questions(group),
            subject(group),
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
        remember(by, &found);
        "chosen"
    };
    let sessions: Vec<_> = found
        .iter()
        .map(|v| json!({ "session_id": v.session_id, "is_probe": v.is_probe }))
        .collect();
    let effects = if applied == "chosen" {
        effects(&found)
    } else {
        Vec::new()
    };
    decider
        .mark_items(
            &asked,
            asked.composed(json!({ "score": score, "sessions": sessions })),
            applied,
            &effects,
        )
        .await;
    asked
}
