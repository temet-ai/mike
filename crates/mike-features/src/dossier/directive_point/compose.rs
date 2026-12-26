use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use super::questions::key;
use super::state::Unit;
use crate::dossier::entries::directives::{Polarity, dedup_key};
use crate::llm::decisions::point::Asked;
use crate::store::persistence::dossier_entries::{DirectiveSettlement, NewDossierEntry};

pub const DECIDE_AT: f64 = 0.6;
const BY_THE_MODEL: &str = "jev";
const LEFT_TO_THE_WORD_RULE: &str = "word_rule";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Authorises,
    Forbids,
    Neither,
}

impl Decision {
    pub fn parse(key: &str) -> Option<Self> {
        match key {
            "authorises_now" => Some(Self::Authorises),
            "forbids" => Some(Self::Forbids),
            "neither" => Some(Self::Neither),
            _ => None,
        }
    }

    pub fn polarity(self) -> Option<Polarity> {
        match self {
            Self::Authorises => Some(Polarity::Allow),
            Self::Forbids => Some(Polarity::Forbid),
            Self::Neither => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Decided {
    pub index: usize,
    pub decision: Option<Decision>,
    pub probability: f64,
}

pub fn compose(asked: &Asked, group: &[&Unit]) -> Vec<Decided> {
    if asked.error.is_some() {
        return Vec::new();
    }
    (0..group.len())
        .filter_map(|index| {
            let (chosen, probability) = asked.choice(&key(index))?;
            let parsed = Decision::parse(chosen)?;
            Some(Decided {
                index,
                decision: (probability >= DECIDE_AT).then_some(parsed),
                probability,
            })
        })
        .collect()
}

fn rebuilt(
    mut entry: NewDossierEntry,
    request_id: i64,
    class: &str,
    polarity: Polarity,
) -> NewDossierEntry {
    if let Value::Object(map) = &mut entry.data {
        map.insert("polarity".to_owned(), json!(polarity.code()));
        map.insert("decided_by".to_owned(), json!(BY_THE_MODEL));
    }
    entry.dedup_key = dedup_key(request_id, class, polarity);
    entry
}

pub fn settlements(unit: &Unit, answer: Option<Decision>) -> [DirectiveSettlement; 2] {
    [Polarity::Allow, Polarity::Forbid].map(|polarity| DirectiveSettlement {
        dedup_key: dedup_key(unit.request_id, unit.class, polarity),
        decided_by: answer.map_or(LEFT_TO_THE_WORD_RULE, |_| BY_THE_MODEL),
        withdrawn: answer.is_some_and(|decision| decision.polarity() != Some(polarity)),
    })
}

pub fn rewrite(
    entries: Vec<NewDossierEntry>,
    decided: &HashMap<(i64, String), (i64, Decision)>,
) -> Vec<NewDossierEntry> {
    let mut placed: HashSet<(i64, String)> = HashSet::new();
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        let class = entry
            .data
            .get("class")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let found = entry
            .operator_turn_id
            .and_then(|turn| decided.get(&(turn, class.clone())).map(|d| (turn, *d)));
        let Some((turn, (request_id, decision))) = found else {
            out.push(entry);
            continue;
        };
        let Some(polarity) = decision.polarity() else {
            continue;
        };
        if placed.insert((turn, class.clone())) {
            out.push(rebuilt(entry, request_id, &class, polarity));
        }
    }
    out
}
