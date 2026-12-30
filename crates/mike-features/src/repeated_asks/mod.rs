pub mod examples;
pub mod things;

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::llm::decisions::Question;
use crate::llm::decisions::point::noul;

pub const POINT: &str = "repeats_group";
pub const QUESTION_SET: &str = "repeats_group_v2";
pub const CONSUMER: &str = "what_you_keep_saying";
pub const MIN_SAME: f64 = 0.8;

pub fn is_same(probability: f64) -> bool {
    probability >= MIN_SAME
}

pub fn item_key(turn_a: i64, turn_b: i64) -> String {
    format!("asks:{}+{}", turn_a.min(turn_b), turn_a.max(turn_b))
}

pub fn question_key(n: usize) -> String {
    format!("pair_{n}")
}

pub fn question(n: usize) -> Question {
    noul(
        &format!("Is message B of pair {n} the same request as message A, restated?"),
        "both messages ask for the same thing, in different words or after a first attempt failed",
        "the messages ask for different things, even if they share a topic",
    )
}

pub fn questions(count: usize) -> BTreeMap<String, Question> {
    (0..count).map(|n| (question_key(n), question(n))).collect()
}

pub fn state_of_texts(group: &[(&str, &str)]) -> Value {
    json!({
        "pairs": group
            .iter()
            .enumerate()
            .map(|(n, (a, b))| json!({ "pair": n, "message_a": a, "message_b": b }))
            .collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pair_counts_as_the_same_only_from_the_live_cut_off() {
        assert!(!is_same(0.79));
        assert!(is_same(0.8));
    }
}
