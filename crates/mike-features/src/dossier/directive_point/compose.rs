use std::collections::HashSet;

use serde_json::{Value, json};

use super::questions::key;
use super::state::Unit;
use crate::dossier::entries::directives::{Polarity, READ_AS, entry};
use crate::llm::decisions::point::Asked;
use crate::store::persistence::dossier_entries::NewDossierEntry;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Open,
    Unsure,
    Decided(Decision),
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum HeldBy {
    TheWordRule,
    TheModel,
    AnOpenQuestion,
}

fn held_by(unit: &Unit, answer: Answer, polarity: Polarity) -> Option<HeldBy> {
    let read_so = unit.reading(polarity).is_some();
    match answer {
        Answer::Open => read_so.then_some(HeldBy::AnOpenQuestion),
        Answer::Unsure => read_so.then_some(HeldBy::TheWordRule),
        Answer::Decided(decision) => {
            (decision.polarity() == Some(polarity)).then_some(HeldBy::TheModel)
        }
    }
}

fn decided(mut entry: NewDossierEntry, by: &str) -> NewDossierEntry {
    if let Value::Object(data) = &mut entry.data {
        data.insert("decided_by".to_owned(), json!(by));
    }
    entry
}

fn withdrawn(mut entry: NewDossierEntry) -> NewDossierEntry {
    if let Value::Object(data) = &mut entry.data
        && let Some(polarity) = data.remove("polarity")
    {
        data.insert(READ_AS.to_owned(), polarity);
    }
    entry.withdrawn = true;
    entry
}

fn one_entry(sentences: &[(&Unit, Answer)], polarity: Polarity) -> Option<NewDossierEntry> {
    let read = sentences
        .iter()
        .find_map(|(unit, _)| Some((*unit, unit.reading(polarity)?)));
    let holding: Vec<(&Unit, HeldBy)> = sentences
        .iter()
        .filter_map(|(unit, answer)| Some((*unit, held_by(unit, *answer, polarity)?)))
        .collect();
    let (unit, found) = match read {
        Some(read) => read,
        None => {
            let (unit, _) = holding.first()?;
            (*unit, unit.readings.first()?)
        }
    };
    let held = holding.iter().map(|(_, by)| *by).max();
    let entry = entry(&unit.source, found, polarity);
    Some(match held {
        Some(HeldBy::AnOpenQuestion) => entry,
        Some(HeldBy::TheWordRule) => decided(entry, LEFT_TO_THE_WORD_RULE),
        Some(HeldBy::TheModel) => decided(entry, BY_THE_MODEL),
        None => withdrawn(decided(entry, BY_THE_MODEL)),
    })
}

pub fn entries(units: &[Unit], answer: impl Fn(&Unit) -> Answer) -> Vec<NewDossierEntry> {
    let mut seen = HashSet::new();
    units
        .iter()
        .filter(|unit| seen.insert((unit.source.start_request_id, unit.class)))
        .flat_map(|unit| {
            let sentences: Vec<(&Unit, Answer)> = units
                .iter()
                .filter(|other| other.is_of_the_same_directive(unit))
                .map(|other| (other, answer(other)))
                .collect();
            [Polarity::Allow, Polarity::Forbid].map(|polarity| one_entry(&sentences, polarity))
        })
        .flatten()
        .collect()
}
