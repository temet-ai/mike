pub mod compose;
pub mod questions;
pub mod state;

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use std::time::Duration;

use serde_json::{Value, json};

pub use compose::{DECIDE_AT, Decided, Decision, compose, rewrite, settlements};
pub use questions::{POINT, QUESTION_SET};

pub const POLICY: Policy = Policy::new(POINT, PEOPLE_AND_SEATS).within(DAY);
pub use state::Unit;

use crate::llm::decisions::env::DecisionEnv;
use crate::llm::decisions::point::{Asked, Decider};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::reuse::recent_answers;
use crate::session_state::actors::{self, DAY, Inputs, PEOPLE_AND_SEATS, Policy};
use crate::store::persistence::dossier_entries::{
    DirectiveSettlement, DirectiveSourceRow, DirectiveUnit, NewDossierEntry,
};

const GROUP: usize = 6;
const MAX_CALLS: usize = 4;
const MAX_REMEMBERED: usize = 50_000;
const MAX_LOOKUPS: usize = 4;
const REUSE_FOR: Duration = Duration::from_secs(7 * 24 * 3600);

static MEMO: LazyLock<crate::bounded_map::BoundedMap<(i64, &'static str), Option<Decision>>> =
    LazyLock::new(|| crate::bounded_map::BoundedMap::new(MAX_REMEMBERED));

fn remember(unit: &Unit, decided: Option<Decision>) {
    MEMO.insert((unit.request_id, unit.class), decided);
}

#[cfg(test)]
pub(crate) fn forget_answers_for_test() {
    MEMO.forget_all();
}

fn pending(units: &[Unit]) -> Vec<&Unit> {
    units
        .iter()
        .filter(|u| !MEMO.contains(&(u.request_id, u.class)))
        .take(GROUP * MAX_CALLS * MAX_LOOKUPS)
        .collect()
}

async fn reuse_group(decider: &Decider, group: &[&Unit]) -> bool {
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
    for d in compose(&asked, group) {
        remember(group[d.index], d.decision);
    }
    true
}

async fn ask_group(decider: &Decider, group: &[&Unit]) -> Asked {
    let asked = decider
        .ask(
            QUESTION_SET,
            state::state(group),
            questions::questions(group),
            DecisionSubject {
                session_id: group.first().map(|u| u.session_id),
                operator_turn_id: group.first().map(|u| u.turn_id),
                request_id: group.first().map(|u| u.request_id),
                ..DecisionSubject::default()
            },
            json!({ "decide_at": DECIDE_AT }),
        )
        .await;
    let found = compose(&asked, group);
    for d in &found {
        remember(group[d.index], d.decision);
    }
    let decided = found.iter().filter(|d| d.decision.is_some()).count();
    let score = if found.is_empty() {
        0.0
    } else {
        found.iter().map(|d| d.probability).sum::<f64>() / found.len() as f64
    };
    let applied = if decided > 0 && decider.applies() {
        "chosen"
    } else {
        "none"
    };
    decider
        .mark(&asked, asked.composed(json!({ "score": score })), applied)
        .await;
    asked
}

async fn ask_pending(decider: &Decider, units: &[Unit]) {
    let wanted = eligible_pending(decider, units).await;
    let mut calls = 0;
    for group in wanted.chunks(GROUP) {
        if reuse_group(decider, group).await {
            continue;
        }
        if calls == MAX_CALLS || ask_group(decider, group).await.next_would_fail() {
            break;
        }
        calls += 1;
    }
}

async fn eligible_pending<'a>(decider: &Decider, units: &'a [Unit]) -> Vec<&'a Unit> {
    let wanted = pending(units);
    if wanted.is_empty() {
        return wanted;
    }
    let mut ids: Vec<_> = wanted.iter().map(|unit| unit.session_id).collect();
    ids.sort_unstable();
    ids.dedup();
    let views = match decider.persist().actor_views(&ids).await {
        Ok(views) => views,
        Err(error) => {
            for id in ids {
                actors::calls::forget(id);
            }
            tracing::warn!(%error, "directive state unavailable; pending inputs retained");
            return Vec::new();
        }
    };
    actors::calls::refresh_cap(decider.persist());
    let screen = actors::screen_views(views.iter(), &POLICY, Inputs::with_cap(actors::cap()));
    actors::calls::remember(views);
    wanted
        .into_iter()
        .filter(|unit| screen.acts(unit.session_id))
        .collect()
}

fn decided_map(units: &[Unit]) -> HashMap<(i64, String), (i64, Decision)> {
    units
        .iter()
        .filter_map(|u| {
            let decision = MEMO.get(&(u.request_id, u.class)).flatten()?;
            Some(((u.turn_id, u.class.to_owned()), (u.request_id, decision)))
        })
        .collect()
}

#[derive(Debug, Default)]
pub struct Refined {
    pub entries: Vec<NewDossierEntry>,
    pub settlements: Vec<DirectiveSettlement>,
}

fn unsettled(
    entries: Vec<NewDossierEntry>,
    settled: &HashSet<DirectiveUnit>,
) -> Vec<NewDossierEntry> {
    entries
        .into_iter()
        .filter(|entry| {
            let class = entry.data.get("class").and_then(Value::as_str);
            !settled.contains(&DirectiveUnit {
                source_ref: entry.source_ref.clone(),
                class: class.unwrap_or_default().to_owned(),
            })
        })
        .collect()
}

pub async fn refine(
    env: Option<&DecisionEnv>,
    sources: &[DirectiveSourceRow],
    entries: Vec<NewDossierEntry>,
    settled: &HashSet<DirectiveUnit>,
) -> Refined {
    let entries = unsettled(entries, settled);
    let by_the_word_rule = |entries| Refined {
        entries,
        settlements: Vec::new(),
    };
    let Some(decider) = env.and_then(|e| e.decider(POINT)) else {
        return by_the_word_rule(entries);
    };
    let decider = decider.with_policy(&POLICY);
    let mut units = state::units(sources);
    units.retain(|unit| !settled.contains(&unit.stored()));
    ask_pending(&decider, &units).await;
    if !decider.applies() {
        return by_the_word_rule(entries);
    }
    Refined {
        entries: rewrite(entries, &decided_map(&units)),
        settlements: units
            .iter()
            .filter_map(|unit| {
                let answer = MEMO.get(&(unit.request_id, unit.class))?;
                Some(settlements(unit, answer))
            })
            .flatten()
            .collect(),
    }
}
