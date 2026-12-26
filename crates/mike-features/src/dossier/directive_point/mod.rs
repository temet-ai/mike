pub mod compose;
pub mod questions;
pub mod state;

#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::sync::LazyLock;
use std::time::Duration;

use serde_json::json;

pub use compose::{Answer, DECIDE_AT, Decided, Decision, compose};
pub use questions::{POINT, QUESTION_SET};

pub const POLICY: Policy = Policy::new(POINT, PEOPLE_AND_SEATS).within(DAY);
pub use state::Unit;

use super::asking::{Asking, Questions, ask_open};
use crate::llm::decisions::env::DecisionEnv;
use crate::llm::decisions::point::{Asked, Decider};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::reuse::recent_answers;
use crate::session_state::actors::{self, DAY, Inputs, PEOPLE_AND_SEATS, Policy};
use crate::store::persistence::dossier_entries::{
    DirectiveSourceRow, DirectiveUnit, NewDossierEntry,
};

const GROUP: usize = 6;
const MAX_CALLS: usize = 4;
const MAX_REMEMBERED: usize = 50_000;
const MAX_LOOKUPS: usize = 4;
const REUSE_FOR: Duration = Duration::from_secs(7 * 24 * 3600);

type Place = (i64, &'static str, usize);

static MEMO: LazyLock<crate::bounded_map::BoundedMap<Place, Option<Decision>>> =
    LazyLock::new(|| crate::bounded_map::BoundedMap::new(MAX_REMEMBERED));

fn remember(group: &[&Unit], decided: &[Decided]) {
    for found in decided {
        MEMO.insert(group[found.index].place(), found.decision);
    }
}

fn answer(unit: &Unit) -> Answer {
    match MEMO.get(&unit.place()) {
        None => Answer::Open,
        Some(None) => Answer::Unsure,
        Some(Some(decision)) => Answer::Decided(decision),
    }
}

#[cfg(test)]
pub(crate) fn forget_answers_for_test() {
    MEMO.forget_all();
}

fn pending(units: &[Unit]) -> Vec<&Unit> {
    units
        .iter()
        .filter(|unit| !MEMO.contains(&unit.place()))
        .take(GROUP * MAX_CALLS * MAX_LOOKUPS)
        .collect()
}

struct AskedOf<'a>(&'a Decider);

impl Questions for AskedOf<'_> {
    type Item = Unit;

    const GROUP: usize = GROUP;
    const MAX_CALLS: usize = MAX_CALLS;

    async fn stored(&self, group: &[&Unit]) -> Vec<usize> {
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
        remember(group, &found);
        found.iter().map(|decided| decided.index).collect()
    }

    async fn ask(&self, group: &[&Unit]) -> Asked {
        let sessions: Vec<i64> = group.iter().map(|unit| unit.source.session_id).collect();
        actors::views_for(self.0.persist(), &sessions).await;
        ask_group(self.0, group).await
    }
}

async fn ask_group(decider: &Decider, group: &[&Unit]) -> Asked {
    let first = group.first().map(|unit| &unit.source);
    let asked = decider
        .ask(
            QUESTION_SET,
            state::state(group),
            questions::questions(group),
            DecisionSubject {
                session_id: first.map(|source| source.session_id),
                operator_turn_id: first.map(|source| source.turn_id),
                request_id: first.map(|source| source.start_request_id),
                ..DecisionSubject::default()
            },
            json!({ "decide_at": DECIDE_AT }),
        )
        .await;
    let found = compose(&asked, group);
    remember(group, &found);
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

async fn eligible_pending<'a>(decider: &Decider, units: &'a [Unit]) -> Vec<&'a Unit> {
    let wanted = pending(units);
    if wanted.is_empty() {
        return wanted;
    }
    let mut ids: Vec<_> = wanted.iter().map(|unit| unit.source.session_id).collect();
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
        .filter(|unit| screen.acts(unit.source.session_id))
        .collect()
}

#[derive(Debug, Default)]
pub struct Refined {
    pub entries: Vec<NewDossierEntry>,
    pub asking: Asking,
}

pub fn entries_for(sources: &[DirectiveSourceRow]) -> Vec<NewDossierEntry> {
    compose::entries(&state::units(sources), |_| Answer::Open)
}

pub async fn refine(
    env: Option<&DecisionEnv>,
    sources: &[DirectiveSourceRow],
    settled: &HashSet<DirectiveUnit>,
) -> Refined {
    let mut units = state::units(sources);
    units.retain(|unit| !settled.contains(&unit.stored()));
    let Some(decider) = env.and_then(|e| e.decider(POINT)) else {
        return Refined {
            entries: compose::entries(&units, |_| Answer::Open),
            asking: Asking::NotAsked,
        };
    };
    let decider = decider.with_policy(&POLICY);
    let wanted = eligible_pending(&decider, &units).await;
    let asking = ask_open(&AskedOf(&decider), &wanted).await;
    let entries = if decider.applies() {
        compose::entries(&units, answer)
    } else {
        compose::entries(&units, |_| Answer::Open)
    };
    Refined { entries, asking }
}
