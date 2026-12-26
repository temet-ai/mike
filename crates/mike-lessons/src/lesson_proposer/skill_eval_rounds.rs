use std::collections::BTreeMap;

use crate::llm::decisions::point::Asked;

pub const MOST_OFFERED: usize = 36;

pub type Skill = (String, String);

pub fn split(entries: &[Skill]) -> Vec<Vec<Skill>> {
    let rounds = entries.len().div_ceil(MOST_OFFERED).max(1);
    let each = entries.len().div_ceil(rounds).max(1);
    entries.chunks(each).map(<[Skill]>::to_vec).collect()
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Standing {
    won: BTreeMap<usize, Vec<String>>,
}

impl Standing {
    pub fn add(&mut self, asked: &Asked, messages: impl IntoIterator<Item = usize>) {
        for message in messages {
            let winner = super::pick::loaded(asked, &super::pick::question_key(message));
            self.won.entry(message).or_default().extend(winner);
        }
    }

    pub fn undecided(&self) -> BTreeMap<usize, Vec<String>> {
        self.won
            .iter()
            .filter(|(_, winners)| winners.len() > 1)
            .map(|(message, winners)| (*message, winners.clone()))
            .collect()
    }

    pub fn settle(&mut self, last: &Asked) {
        for message in self.undecided().into_keys() {
            self.won.remove(&message);
            self.add(last, [message]);
        }
    }

    pub fn chosen(&self, message: usize) -> Option<&str> {
        match self.won.get(&message)?.as_slice() {
            [skill] => Some(skill),
            _ => None,
        }
    }
}

pub fn only(entries: &[Skill], names: &[String]) -> Vec<Skill> {
    entries
        .iter()
        .filter(|(name, _)| names.contains(name))
        .cloned()
        .collect()
}

#[cfg(test)]
#[path = "skill_eval_rounds_tests.rs"]
mod tests;
