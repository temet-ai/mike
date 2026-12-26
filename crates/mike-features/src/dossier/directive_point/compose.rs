use std::collections::HashSet;

use serde_json::{Value, json};

use super::questions::key;
use super::state::Unit;
use crate::dossier::entries::directives::{Polarity, READ_AS, entry};
use crate::llm::decisions::point::Asked;
use crate::store::persistence::dossier_entries::NewDossierEntry;

pub const DECIDE_AT: f64 = 0.6;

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
}

impl HeldBy {
    fn code(self) -> &'static str {
        match self {
            Self::TheWordRule => "word_rule",
            Self::TheModel => "jev",
        }
    }
}

type Sentence<'a> = (&'a Unit, Answer);

fn held_by((unit, answer): &Sentence<'_>, polarity: Polarity) -> Option<HeldBy> {
    let read_so = unit.reading(polarity).is_some();
    let forbids_and_allows =
        polarity == Polarity::Forbid && unit.reading(Polarity::Allow).is_some();
    let by_the_word_rule = match answer {
        Answer::Decided(decision) if decision.polarity() == Some(polarity) => {
            return Some(HeldBy::TheModel);
        }
        Answer::Decided(_) => read_so && forbids_and_allows,
        Answer::Open | Answer::Unsure => read_so,
    };
    by_the_word_rule.then_some(HeldBy::TheWordRule)
}

fn entry_of(unit: &Unit, polarity: Polarity) -> Option<NewDossierEntry> {
    let found = unit.reading(polarity).or_else(|| unit.readings.first())?;
    Some(entry(&unit.source, found, polarity))
}

fn first_reading(sentences: &[Sentence<'_>], polarity: Polarity) -> Option<NewDossierEntry> {
    let read_so = |(unit, _): &&Sentence<'_>| unit.reading(polarity).is_some();
    let (unit, _) = sentences.iter().find(read_so)?;
    entry_of(unit, polarity)
}

fn decided(mut entry: NewDossierEntry, by: HeldBy) -> NewDossierEntry {
    if let Value::Object(data) = &mut entry.data {
        data.insert("decided_by".to_owned(), json!(by.code()));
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

fn while_a_sentence_is_open(
    sentences: &[Sentence<'_>],
    polarity: Polarity,
) -> Option<NewDossierEntry> {
    first_reading(sentences, polarity).or_else(|| {
        let forbids = |(_, answer): &&Sentence<'_>| {
            polarity == Polarity::Forbid && *answer == Answer::Decided(Decision::Forbids)
        };
        let (unit, _) = sentences.iter().find(forbids)?;
        Some(decided(entry_of(unit, polarity)?, HeldBy::TheModel))
    })
}

fn once_every_sentence_is_answered(
    sentences: &[Sentence<'_>],
    polarity: Polarity,
) -> Option<NewDossierEntry> {
    let holding = sentences
        .iter()
        .filter_map(|sentence| Some((held_by(sentence, polarity)?, sentence.0)))
        .reduce(|first, next| if next.0 > first.0 { next } else { first });
    match holding {
        Some((by, unit)) => Some(decided(entry_of(unit, polarity)?, by)),
        None => first_reading(sentences, polarity)
            .map(|rejected| withdrawn(decided(rejected, HeldBy::TheModel))),
    }
}

pub fn entries(units: &[Unit], answer: impl Fn(&Unit) -> Answer) -> Vec<NewDossierEntry> {
    let mut seen = HashSet::new();
    units
        .iter()
        .filter(|unit| seen.insert((unit.source.start_request_id, unit.class)))
        .flat_map(|unit| {
            let sentences: Vec<Sentence<'_>> = units
                .iter()
                .filter(|other| other.is_of_the_same_directive(unit))
                .map(|other| (other, answer(other)))
                .collect();
            let settle = if sentences.iter().any(|(_, said)| *said == Answer::Open) {
                while_a_sentence_is_open
            } else {
                once_every_sentence_is_answered
            };
            [Polarity::Allow, Polarity::Forbid].map(|polarity| settle(&sentences, polarity))
        })
        .flatten()
        .collect()
}
