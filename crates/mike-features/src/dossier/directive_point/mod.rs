pub mod compose;
pub mod effective;
pub mod features;
mod meaning;
pub mod questions;
pub mod restated;
pub mod scope;
pub mod state;

#[cfg(test)]
mod meaning_tests;
#[cfg(test)]
mod scope_tests;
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
use crate::dossier::entries::directives::Polarity;
use crate::llm::decisions::env::DecisionEnv;
use crate::llm::decisions::point::{Asked, Decider};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::remembered::{Answerer, Remembered};
use crate::llm::decisions::trace::{ItemEffect, ItemTrace, Trace};
use crate::point_evidence::numbers::with_numbers;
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

static MEMO: LazyLock<Remembered<Place, Option<Decision>>> =
    LazyLock::new(|| Remembered::new(MAX_REMEMBERED));

fn remember(by: &Answerer, group: &[&Unit], decided: &[Decided]) {
    for found in decided {
        MEMO.put(by, group[found.index].place(), found.decision);
    }
}

fn answer(by: &Answerer, unit: &Unit) -> Answer {
    match MEMO.get(by, &unit.place()) {
        None => Answer::Open,
        Some(None) => Answer::Unsure,
        Some(Some(decision)) => Answer::Decided(decision),
    }
}

#[cfg(test)]
pub(crate) fn forget_answers_for_test() {
    MEMO.forget_all();
}

fn pending<'a>(by: &Answerer, units: &'a [Unit]) -> Vec<&'a Unit> {
    units
        .iter()
        .filter(|unit| !MEMO.holds(by, &unit.place()))
        .take(GROUP * MAX_CALLS * MAX_LOOKUPS)
        .collect()
}

pub fn item_key(request_id: i64, class: &str, at: usize) -> String {
    format!("request:{request_id}/{class}/{at}")
}

fn subject(group: &[&Unit]) -> DecisionSubject {
    let first = group.first().map(|unit| &unit.source);
    let items = group
        .iter()
        .enumerate()
        .map(|(i, unit)| {
            let (request_id, class, at) = unit.place();
            let item = ItemTrace {
                session_id: Some(unit.source.session_id),
                operator_turn_id: Some(unit.source.turn_id),
                request_id: Some(request_id),
                ..ItemTrace::of(item_key(request_id, class, at))
            };
            (questions::key(i), item)
        })
        .collect();
    DecisionSubject {
        session_id: first.map(|source| source.session_id),
        operator_turn_id: first.map(|source| source.turn_id),
        request_id: first.map(|source| source.start_request_id),
        trace: Trace {
            items,
            ..Trace::default()
        },
        ..DecisionSubject::default()
    }
}

pub fn numbered_state(group: &[&Unit]) -> serde_json::Value {
    let numbers = group
        .iter()
        .enumerate()
        .map(|(i, unit)| (questions::key(i), features::of(&state::item(unit))))
        .collect();
    with_numbers(state::state(group), numbers)
}

fn veto_of(unit: &Unit) -> Option<String> {
    if !unit.scope.may_grant() {
        return Some(format!("written_as_{}", unit.scope.place.code_name()));
    }
    unit.means_another_action()
        .then(|| compose::MEANS_ANOTHER_ACTION.to_owned())
}

fn effects(group: &[&Unit], found: &[Decided]) -> Vec<ItemEffect> {
    found
        .iter()
        .map(|decided| {
            let unit = group[decided.index];
            let (request_id, class, _) = unit.place();
            let veto = (decided.decision == Some(Decision::Authorises))
                .then(|| veto_of(unit))
                .flatten();
            let forbids_in_words = unit.reading(Polarity::Forbid).is_some();
            let action = match decided.decision {
                None if forbids_in_words => "left_to_the_words",
                None => "withhold",
                Some(Decision::Authorises) if veto.is_some() => "withhold",
                Some(Decision::Authorises) => "allow",
                Some(Decision::Forbids) => "forbid",
                Some(Decision::Neither) => "withdraw",
            };
            let said = decided.decision.map_or(Answer::Unsure, Answer::Decided);
            ItemEffect {
                effective: effective::acts_as(unit, said).map(|acted| json!(acted)),
                overridden_by: veto,
                destination: Some(format!("directive:{request_id}/{class}")),
                ..ItemEffect::new(questions::key(decided.index), "dossier_directives", action)
            }
        })
        .collect()
}

struct AskedOf<'a>(&'a Decider, &'a Answerer);

impl Questions for AskedOf<'_> {
    type Item = Unit;

    const GROUP: usize = GROUP;
    const MAX_CALLS: usize = MAX_CALLS;

    async fn stored(&self, group: &[&Unit]) -> Vec<usize> {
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
        remember(self.1, group, &found);
        let marks = effects(group, &found);
        self.0
            .mark_items(&asked, asked.composed(json!({})), "chosen", &marks)
            .await;
        found.iter().map(|decided| decided.index).collect()
    }

    async fn ask(&self, group: &[&Unit]) -> Asked {
        let sessions: Vec<i64> = group.iter().map(|unit| unit.source.session_id).collect();
        actors::views_for(self.0.persist(), &sessions).await;
        ask_group(self, group).await
    }
}

async fn ask_group(AskedOf(decider, by): &AskedOf<'_>, group: &[&Unit]) -> Asked {
    let asked = decider
        .ask(
            QUESTION_SET,
            numbered_state(group),
            questions::questions(group),
            subject(group),
            json!({ "decide_at": DECIDE_AT }),
        )
        .await;
    let found = compose(&asked, group);
    remember(by, group, &found);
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
    let marks = if decider.applies() {
        effects(group, &found)
    } else {
        Vec::new()
    };
    decider
        .mark_items(
            &asked,
            asked.composed(json!({ "score": score })),
            applied,
            &marks,
        )
        .await;
    asked
}

async fn eligible_pending<'a>(
    AskedOf(decider, by): &AskedOf<'_>,
    units: &'a [Unit],
) -> Vec<&'a Unit> {
    let wanted = pending(by, units);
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
            asking: Asking::Unheard,
        };
    };
    let decider = decider.with_policy(&POLICY);
    let answerer = decider.answerer(QUESTION_SET);
    let asked_of = AskedOf(&decider, &answerer);
    let wanted = eligible_pending(&asked_of, &units).await;
    let asking = ask_open(&asked_of, &wanted).await;
    let entries = if decider.applies() {
        compose::entries(&units, |unit| answer(&answerer, unit))
    } else {
        compose::entries(&units, |_| Answer::Open)
    };
    Refined { entries, asking }
}
