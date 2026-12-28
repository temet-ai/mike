use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};

use super::evidence::{
    Evidence, KeptBack, LeftOutCase, READ_BY_A_SESSION, ReceiptRow, Said, Supply,
};
use super::ledger::{Ledger, LessonRecord};
use crate::lesson_cache::SelectionInputs;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Place {
    pub by_situation: Option<f64>,
    pub by_match: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Example {
    pub item_id: i64,
    pub lesson_id: i64,
    pub session_id: i64,
    pub family_id: i64,
    pub request_id: i64,
    pub place: Place,
    pub supplied_at: DateTime<Utc>,
    pub available_at: DateTime<Utc>,
    pub inputs: SelectionInputs,
    pub rebuilt: bool,
    pub turns: Vec<i64>,
    pub lesson_row: Option<serde_json::Value>,
    pub said: Said,
    pub chance: f64,
    pub kept_back: bool,
    pub only_trains: bool,
    pub kept_back_are_read: bool,
    pub revision: i32,
    pub writer: String,
    pub source: String,
    pub source_key: String,
    pub asked_model: Option<String>,
    pub asked_chance: Option<f64>,
}

impl Example {
    pub fn weight(&self) -> f64 {
        if self.kept_back_are_read {
            1.0
        } else {
            self.weight_of_use()
        }
    }

    pub fn weight_of_use(&self) -> f64 {
        1.0 / self.chance.clamp(LEAST_CHANCE, 1.0)
    }

    pub fn reached_the_session(&self) -> bool {
        !self.kept_back
    }

    pub fn was_drawn(&self) -> bool {
        self.reached_the_session() && self.chance < 1.0
    }

    pub fn was_chosen(&self) -> bool {
        self.reached_the_session() && self.chance >= 1.0
    }

    pub fn asked_our_model(&self) -> Option<f64> {
        let model = self.asked_model.as_deref()?;
        self.asked_chance.filter(|_| model.starts_with(OUR_MODELS))
    }

    pub fn chars(&self) -> u64 {
        u64::from(self.inputs.chars.max(1))
    }

    pub fn prompt(&self) -> (i64, i64) {
        (self.session_id, self.request_id)
    }

    pub fn applied(&self) -> bool {
        self.said.applied == Some(true)
    }

    pub fn is_a_reading(&self) -> bool {
        self.source == READ_BY_A_SESSION
    }
}

pub const LEAST_CHANCE: f64 = 0.02;
const OUR_MODELS: &str = "local/";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    Forget,
    Learn,
}

struct Event<'a> {
    at: DateTime<Utc>,
    step: Step,
    supply: &'a Supply,
    said: Said,
    revision: i32,
}

fn events<'a>(evidence: &'a Evidence, by_item: &HashMap<i64, &'a Supply>) -> Vec<Event<'a>> {
    let mut events: Vec<Event<'a>> = evidence
        .receipts
        .iter()
        .filter_map(|receipt| {
            let supply = by_item.get(&receipt.item_id)?;
            let is_history = !supply.stayed_back;
            let said = receipt.settled().filter(|_| is_history)?;
            Some((receipt, *supply, said))
        })
        .flat_map(|(receipt, supply, said)| {
            let event = |at, step| Event {
                at,
                step,
                supply,
                said,
                revision: receipt.revision,
            };
            let learnt = event(receipt.served_from(), Step::Learn);
            let forgotten = receipt.served_until().map(|at| event(at, Step::Forget));
            std::iter::once(learnt).chain(forgotten)
        })
        .collect();
    events.sort_by_key(|event| {
        let first_learn = (event.supply.item_id, event.revision, event.step);
        (event.at, first_learn)
    });
    events
}

fn apply(ledger: &mut Ledger<'_>, event: &Event<'_>) {
    match event.step {
        Step::Learn => ledger.learn(event.supply, event.said),
        Step::Forget => ledger.forget(event.supply, event.said),
    }
}

fn by_item(evidence: &Evidence) -> HashMap<i64, &Supply> {
    evidence
        .supplies
        .iter()
        .map(|supply| (supply.item_id, supply))
        .collect()
}

pub fn examples(evidence: &Evidence, known_at: DateTime<Utc>) -> Vec<Example> {
    let by_item = by_item(evidence);
    let targets: HashMap<i64, &ReceiptRow> = evidence
        .receipts
        .iter()
        .filter(|receipt| receipt.in_force_at(known_at))
        .map(|receipt| (receipt.item_id, receipt))
        .collect();
    let mut supplies: Vec<&Supply> = by_item.values().copied().collect();
    supplies.sort_by_key(|supply| (supply.supplied_at, supply.item_id));
    let mut waiting = events(evidence, &by_item).into_iter().peekable();
    let mut ledger = Ledger::new(&evidence.rewrites);
    let mut found = Vec::new();
    for supply in supplies {
        while let Some(event) = waiting.next_if(|event| event.at <= supply.supplied_at) {
            apply(&mut ledger, &event);
        }
        let target = targets.get(&supply.item_id);
        if let Some(receipt) = target.filter(|_| !supply.request_is_lost()) {
            let inputs = inputs_of(supply, &ledger, &evidence.left_out);
            found.extend(example(supply, receipt, inputs));
        }
    }
    let stayed_back = evidence
        .kept_back
        .iter()
        .filter(|one| one.available_at <= known_at)
        .filter(|one| !ledger.once_counted(&evidence.left_out, (one.lesson_id, one.decided_at)));
    found.extend(stayed_back.filter_map(kept_back));
    found.sort_by_key(|row| (row.supplied_at, row.item_id));
    found
}

fn kept_back(one: &KeptBack) -> Option<Example> {
    let inputs = SelectionInputs::from_flat(one.recorded.as_ref()?)?;
    let is_a_reading = one.source == READ_BY_A_SESSION;
    let applied = if is_a_reading {
        one.reading.applied(inputs.situational)
    } else {
        one.applied
    };
    Some(Example {
        item_id: -one.candidate_id,
        lesson_id: one.lesson_id,
        session_id: one.session_id,
        family_id: one.family_id,
        request_id: one.request_id,
        place: Place::default(),
        supplied_at: one.decided_at,
        available_at: one.available_at,
        inputs,
        rebuilt: false,
        turns: one.turns.clone(),
        lesson_row: one.lesson_row.clone(),
        said: Said {
            applied: Some(applied?),
            used: None,
        },
        chance: 1.0,
        kept_back: true,
        only_trains: is_a_reading,
        kept_back_are_read: true,
        revision: one.revision,
        writer: one.writer.clone(),
        source: one.source.clone(),
        source_key: one.source_key.clone(),
        asked_model: one.asked_model.clone(),
        asked_chance: one.asked_chance,
    })
}

fn inputs_of(
    supply: &Supply,
    ledger: &Ledger<'_>,
    left_out: &[LeftOutCase],
) -> (SelectionInputs, bool) {
    let seen = supply.inputs_seen();
    let of = (supply.lesson_id, supply.supplied_at);
    if let Some(seen) = seen.filter(|_| !ledger.once_counted(left_out, of)) {
        return (seen, false);
    }
    let (record, situation) = ledger.known_to(supply);
    let inputs = match seen {
        Some(seen) => SelectionInputs {
            record,
            situation,
            ..seen
        },
        None => supply.inputs_rebuilt(record, situation),
    };
    (inputs, true)
}

fn example(
    supply: &Supply,
    receipt: &ReceiptRow,
    (inputs, rebuilt): (SelectionInputs, bool),
) -> Option<Example> {
    let said = receipt.said(inputs.situational)?;
    Some(Example {
        item_id: supply.item_id,
        lesson_id: supply.lesson_id,
        session_id: supply.session_id,
        family_id: supply.family_id,
        request_id: supply.request_id,
        place: Place {
            by_situation: supply.place_score,
            by_match: supply.match_score,
        },
        supplied_at: supply.supplied_at,
        available_at: receipt.available_at,
        rebuilt,
        inputs,
        turns: supply.turns.clone(),
        lesson_row: supply.lesson_row.clone(),
        said,
        chance: supply.chance,
        kept_back: supply.stayed_back,
        only_trains: supply.stayed_back,
        kept_back_are_read: supply.kept_back_are_read,
        revision: receipt.revision,
        writer: receipt.writer.clone(),
        source: receipt.source.clone(),
        source_key: receipt.source_key.clone(),
        asked_model: supply.asked_model.clone(),
        asked_chance: supply.asked_chance,
    })
}

pub fn records_at(evidence: &Evidence, at: DateTime<Utc>) -> Vec<LessonRecord> {
    let by_item = by_item(evidence);
    let mut ledger = Ledger::new(&evidence.rewrites);
    for receipt in &evidence.receipts {
        let known = receipt.in_force_at(at).then(|| receipt.settled()).flatten();
        let supply = by_item
            .get(&receipt.item_id)
            .filter(|supply| !supply.stayed_back);
        if let (Some(said), Some(supply)) = (known, supply) {
            ledger.learn(supply, said);
        }
    }
    ledger.records(at)
}

pub fn manifest(examples: &[Example]) -> String {
    let mut digest = Sha256::new();
    digest.update(crate::lesson_cache::selection_model::FEATURE_VERSION.to_le_bytes());
    for row in examples {
        digest.update(row.item_id.to_le_bytes());
        digest.update(row.revision.to_le_bytes());
        digest.update(row.lesson_id.to_le_bytes());
        digest.update(row.family_id.to_le_bytes());
        digest.update(row.supplied_at.timestamp_micros().to_le_bytes());
        digest.update(row.available_at.timestamp_micros().to_le_bytes());
        digest.update(row.chance.to_le_bytes());
        digest.update([u8::from(row.kept_back_are_read)]);
        digest.update(format!("{}|{}|", row.source, row.source_key));
        digest.update(format!("{:?}{:?}", row.said, row.inputs));
    }
    hex::encode(digest.finalize())
}

#[cfg(test)]
#[path = "examples_tests.rs"]
mod tests;
