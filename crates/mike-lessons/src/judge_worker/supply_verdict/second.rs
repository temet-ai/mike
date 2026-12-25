use serde_json::json;

use super::prompt::Answer;
use crate::decision_labels::second_judge::SOURCE;
use crate::llm::decisions::point::record_outcome;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::supplied_items::PendingVerdict;

pub const CHECKED_PERCENT: u64 = 25;
const SPREAD: u64 = 0x9E37_79B9_7F4A_7C15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Share(Option<u64>);

impl Share {
    pub const NONE: Self = Self(None);
    pub const LIVE: Self = Self(Some(CHECKED_PERCENT));
    #[cfg(test)]
    pub const EVERY: Self = Self(Some(100));
    #[cfg(test)]
    pub const LET_THROUGH: Self = Self(Some(0));

    pub fn takes(self, item: &PendingVerdict) -> bool {
        let chosen = item.item_kind == "lesson" && item.route != "standing";
        chosen
            && self
                .0
                .is_some_and(|percent| item.chance < 1.0 || drawn(item.item_id, percent))
    }
}

fn drawn(item_id: i64, percent: u64) -> bool {
    (item_id.unsigned_abs().wrapping_mul(SPREAD) >> 32) % 100 < percent
}

pub(super) async fn label(
    persist: &PersistHandle,
    record: i64,
    jev: &Answer,
    second: &Answer,
    item: &PendingVerdict,
) {
    let label = if jev.verdict == second.verdict {
        "right"
    } else {
        "wrong"
    };
    let evidence = json!({
        "supplied_item_id": item.item_id,
        "jev_verdict": jev.verdict,
        "verdict": second.verdict,
    });
    record_outcome(persist, record, label, SOURCE, evidence).await;
}

#[cfg(test)]
#[path = "second_tests.rs"]
mod tests;
