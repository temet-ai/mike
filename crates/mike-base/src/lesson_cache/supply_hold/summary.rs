use chrono::Utc;

use super::{CARD, Item, LEDGER, LEDGERS, change};
use crate::state_store::Read;

pub fn forget_lessons(session: &str) {
    change(session, |ledger| {
        let (cards, lessons): (Vec<_>, Vec<_>) = std::mem::take(&mut ledger.items)
            .into_iter()
            .partition(|(key, _)| key.starts_with(CARD));
        ledger.items = cards.into_iter().collect();
        let forgotten = !lessons.is_empty();
        ledger.forgotten.extend(lessons);
        forgotten
    });
}

pub fn has_forgotten_lessons(session: &str) -> bool {
    matches!(LEDGERS.get(session, LEDGER), Read::Known(Some(ledger)) if !ledger.forgotten.is_empty())
}

pub fn keep_lessons(session: &str, in_the_request: &[i64]) {
    change(session, |ledger| {
        let mut forgotten = std::mem::take(&mut ledger.forgotten);
        for id in in_the_request {
            let key = Item::Lesson(*id).key();
            if let Some(mut supplied) = forgotten.remove(&key) {
                supplied.at = Utc::now();
                ledger.items.entry(key).or_insert(supplied);
            }
        }
        true
    });
}

#[cfg(test)]
#[path = "summary_tests.rs"]
mod summary_tests;
