mod git;
mod made;
mod printed;
mod programs;
mod python;
mod strict;

pub use made::{Made, made_in};

use super::facts::{of, tool_uses};
use crate::analysis::judge::cues::Fact;
use crate::dossier::turn_receipts::effect::ShipKind;
use crate::dossier::turn_receipts::{Call, EffectsOf, Receipts, Settled};

pub const RULES_REVISION: i32 = 2;
pub const DIRECT: &str = "turn_outcomes_v1";
pub const READ: &str = "turn_outcomes_read_v1";
pub const MOVE_IN_DOUBT: &str = "a_commit_or_push_with_no_certain_author";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub source: &'static str,
    pub happened: bool,
    pub tool_uses: Vec<i64>,
}

impl Made {
    fn receipts(&self, calls_made: usize, effects: EffectsOf) -> Receipts {
        Receipts::read(&self.calls, calls_made + self.of_agents, effects)
    }

    fn read(
        &self,
        (calls_made, fact): (usize, Fact),
        (source, effects): (&'static str, EffectsOf),
    ) -> Result<Outcome, &'static str> {
        let receipts = self.receipts(calls_made, effects);
        let happened = match of(&receipts, fact) {
            Settled::Happened => true,
            Settled::DidNot if fact == Fact::Shipment && self.has_a_doubtful_move => {
                return Err(MOVE_IN_DOUBT);
            }
            Settled::DidNot => false,
            Settled::Unknown(why) => return Err(why),
        };
        Ok(Outcome {
            source,
            happened,
            tool_uses: tool_uses(&receipts, fact),
        })
    }

    pub fn outcome(&self, calls_made: usize, fact: Fact) -> Result<Outcome, &'static str> {
        let asked = (calls_made, fact);
        let why = match self.read(asked, (DIRECT, strict::STRICT)) {
            Ok(outcome) => return Ok(outcome),
            Err(why) => why,
        };
        let seen_elsewhere = match fact {
            Fact::Check => self.printed_by,
            Fact::Shipment => self.likely_moved_by,
        };
        if let Some(use_id) = seen_elsewhere {
            return Ok(Outcome {
                source: READ,
                happened: true,
                tool_uses: vec![use_id],
            });
        }
        self.read(asked, (READ, programs::READ_CLOSELY))
            .map_err(|_| why)
    }

    pub fn outputs_of(&self, fact: Fact) -> impl Iterator<Item = &str> {
        let happened = move |call: &&Call| {
            let alone = Receipts::read(std::slice::from_ref(*call), 1, strict::STRICT);
            of(&alone, fact) == Settled::Happened
        };
        let results = self.calls.iter().filter(happened);
        results.filter_map(|call| call.result.as_ref().map(|result| result.text.as_str()))
    }

    pub fn shipped(&self) -> Vec<ShipKind> {
        let receipts = self.receipts(0, strict::STRICT);
        receipts.ships.iter().map(|ship| ship.kind).collect()
    }

    pub fn shipped_nothing_else(&self, calls_made: usize) -> bool {
        let is_known = |call| {
            let alone = Receipts::read(std::slice::from_ref(call), 1, strict::STRICT);
            alone.shipped.known().is_some()
        };
        self.calls.len() >= calls_made + self.of_agents
            && !self.has_a_doubtful_move
            && self.calls.iter().all(is_known)
    }
}

#[cfg(test)]
mod tests;
