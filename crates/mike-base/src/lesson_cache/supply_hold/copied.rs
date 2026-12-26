use chrono::{DateTime, Utc};

use super::{CARD, Item, LEDGER, LEDGERS, Ledger, Mark, Supplied, Supplies, change};
use crate::lesson_cache::holdings::in_current_context;
use crate::state_store::Read;

#[derive(Debug, Clone, Default)]
pub struct History(Vec<(String, Supplied)>);

pub fn history_is_read(session: &str) -> bool {
    matches!(LEDGERS.get(session, LEDGER), Read::Known(Some(ledger)) if ledger.history_read)
}

pub fn history_of(parent: &str, copied_at: DateTime<Utc>) -> Option<History> {
    let Read::Known(ledger) = LEDGERS.get(parent, LEDGER) else {
        return None;
    };
    let lessons = ledger
        .iter()
        .flat_map(|ledger| &ledger.items)
        .filter(|(key, supplied)| !key.starts_with(CARD) && supplied.is_in_the_transcript())
        .filter(|(_, supplied)| supplied.at <= copied_at && in_current_context(parent, supplied.at))
        .map(|(key, supplied)| {
            let copied = Supplied::copied(supplied.mark.clone(), supplied.at, 0);
            (key.clone(), copied)
        })
        .collect();
    Some(History(lessons))
}

pub fn start_from(session: &str, history: History) {
    change(session, |ledger| ledger.start_from(history));
}

pub fn note_history(session: &str, lessons: &[(i64, i32)]) {
    if lessons.is_empty() {
        return;
    }
    change(session, |ledger| {
        let before_this_prompt = ledger.turn.saturating_sub(1);
        let mut changed = false;
        for (id, revision) in lessons {
            if ledger.has_a_line_of(session, *id) {
                continue;
            }
            let copied =
                Supplied::copied(Mark::revision(*revision), Utc::now(), before_this_prompt);
            ledger.items.insert(Item::Lesson(*id).key(), copied);
            changed = true;
        }
        changed
    });
}

impl Ledger {
    fn start_from(&mut self, history: History) -> bool {
        if self.history_read {
            return false;
        }
        self.history_read = true;
        for (key, copied) in history.0 {
            self.items.entry(key).or_insert(copied);
        }
        true
    }

    fn has_a_line_of(&self, session: &str, lesson_id: i64) -> bool {
        self.items
            .get(&Item::Lesson(lesson_id).key())
            .is_some_and(|supplied| in_current_context(session, supplied.at))
    }
}

impl Supplied {
    fn copied(mark: Mark, at: DateTime<Utc>, turn: u32) -> Self {
        Self {
            mark,
            at,
            turn,
            times: 0,
            copied: true,
            by_proxy: false,
            request: None,
            before: None,
        }
    }

    fn is_in_the_transcript(&self) -> bool {
        self.was_given() && !self.by_proxy
    }
}

impl Supplies<'_> {
    pub fn without_a_line(&self, lessons: &[i64]) -> Vec<i64> {
        let Read::Known(Some(ledger)) = &self.ledger else {
            return lessons.to_vec();
        };
        lessons
            .iter()
            .copied()
            .filter(|id| !ledger.has_a_line_of(self.session, *id))
            .collect()
    }

    pub fn only_copied(&self, lesson_id: i64) -> bool {
        matches!(&self.ledger, Read::Known(Some(ledger))
            if ledger.items.get(&Item::Lesson(lesson_id).key()).is_some_and(|supplied| supplied.copied))
    }
}

#[cfg(test)]
#[path = "copied_tests.rs"]
mod copied_tests;
