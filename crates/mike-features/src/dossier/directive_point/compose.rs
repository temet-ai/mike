use std::collections::HashSet;

use serde_json::{Value, json};

use super::questions::key;
use super::state::Unit;
use crate::dossier::entries::directives::{Polarity, READ_AS, entry};
use crate::llm::decisions::point::Asked;
use crate::store::persistence::dossier_entries::NewDossierEntry;

pub const DECIDE_AT: f64 = 0.6;
pub const WITHHELD: &str = "withheld";
pub(super) const MEANS_ANOTHER_ACTION: &str = "means_another_action";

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
            return may_hold(unit, polarity).then_some(HeldBy::TheModel);
        }
        Answer::Decided(_) => read_so && forbids_and_allows,
        Answer::Open => read_so && holds_by_itself(unit, polarity),
        Answer::Unsure => read_so && polarity == Polarity::Forbid,
    };
    by_the_word_rule.then_some(HeldBy::TheWordRule)
}

fn may_hold(unit: &Unit, polarity: Polarity) -> bool {
    polarity == Polarity::Forbid || unit.may_be_granted()
}

fn holds_by_itself(unit: &Unit, polarity: Polarity) -> bool {
    polarity == Polarity::Forbid || (unit.may_be_granted() && unit.scope.grants_by_itself())
}

fn entry_of(unit: &Unit, polarity: Polarity) -> Option<NewDossierEntry> {
    let found = unit.reading(polarity).or_else(|| unit.readings.first())?;
    let mut entry = entry(&unit.source, found, polarity);
    if let Value::Object(data) = &mut entry.data {
        let scope = &unit.scope;
        if let Some(condition) = &scope.condition {
            data.insert("condition".to_owned(), json!(condition));
        }
        data.insert("lasts".to_owned(), json!(scope.lasts.code()));
        if !scope.may_grant() {
            data.insert("written_as".to_owned(), json!(scope.place.code_name()));
        }
    }
    Some(entry)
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

fn withheld(entry: NewDossierEntry, why: &str) -> NewDossierEntry {
    let mut entry = withdrawn(entry);
    if let Value::Object(data) = &mut entry.data {
        data.insert(WITHHELD.to_owned(), json!(why));
    }
    entry
}

fn first_that_holds(sentences: &[Sentence<'_>], polarity: Polarity) -> Option<NewDossierEntry> {
    let holds = |sentence: &&Sentence<'_>| {
        sentence.0.reading(polarity).is_some()
            && (polarity == Polarity::Forbid || held_by(sentence, polarity).is_some())
    };
    let (unit, _) = sentences.iter().find(holds)?;
    entry_of(unit, polarity)
}

fn is_unsure_of(sentences: &[Sentence<'_>], polarity: Polarity) -> bool {
    sentences
        .iter()
        .any(|(unit, answer)| *answer == Answer::Unsure && unit.reading(polarity).is_some())
}

fn is_refused_for_its_meaning(sentences: &[Sentence<'_>], polarity: Polarity) -> bool {
    polarity == Polarity::Allow
        && sentences.iter().any(|(unit, answer)| {
            *answer == Answer::Decided(Decision::Authorises) && unit.means_another_action()
        })
}

fn while_a_sentence_is_open(
    sentences: &[Sentence<'_>],
    polarity: Polarity,
) -> Option<NewDossierEntry> {
    let found = first_that_holds(sentences, polarity).or_else(|| {
        let forbids = |(_, answer): &&Sentence<'_>| {
            polarity == Polarity::Forbid && *answer == Answer::Decided(Decision::Forbids)
        };
        let (unit, _) = sentences.iter().find(forbids)?;
        Some(decided(entry_of(unit, polarity)?, HeldBy::TheModel))
    });
    found.or_else(|| first_reading(sentences, polarity).map(|entry| withheld(entry, "unanswered")))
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
        None => {
            let rejected = decided(first_reading(sentences, polarity)?, HeldBy::TheModel);
            Some(if is_unsure_of(sentences, polarity) {
                withheld(rejected, "unsure")
            } else if is_refused_for_its_meaning(sentences, polarity) {
                withheld(rejected, MEANS_ANOTHER_ACTION)
            } else {
                withdrawn(rejected)
            })
        }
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
