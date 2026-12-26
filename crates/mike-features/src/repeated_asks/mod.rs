pub mod examples;
pub mod things;

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::llm::decisions::learning::replay::Composer;
use crate::llm::decisions::point::noul;
use crate::llm::decisions::this_answer::this_answer;
use crate::llm::decisions::{Answer, Question};

pub const POINT: &str = "repeats_group";
pub const QUESTION_SET: &str = "repeats_group_v2";
pub const CONSUMER: &str = "what_you_keep_saying";
pub const MIN_SAME: f64 = 0.8;

pub fn is_same(probability: f64) -> bool {
    probability >= MIN_SAME
}

pub fn effective_same(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let (_, same) = this_answer(answers, ask)?;
    Some(is_same(same.noul()?).to_string())
}

pub fn composers() -> Vec<Composer> {
    vec![Composer {
        point: POINT,
        axis: "pair_*",
        version: 1,
        effective: effective_same,
    }]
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
    use crate::llm::decisions::learning::reading::THIS_QUESTION;

    #[test]
    fn a_pair_counts_as_the_same_only_from_the_live_cut_off() {
        let said = |p: f64| {
            let answer = Answer::Noul {
                noul: p,
                confidence: None,
            };
            effective_same(&BTreeMap::from([(question_key(0), answer)]), &Value::Null)
        };
        assert_eq!(said(0.79).as_deref(), Some("false"));
        assert_eq!(said(0.8).as_deref(), Some("true"));
        assert_eq!(effective_same(&BTreeMap::new(), &Value::Null), None);
    }

    #[test]
    fn a_page_of_pairs_is_read_for_the_pair_it_was_kept_for() {
        let of = |p: f64| Answer::Noul {
            noul: p,
            confidence: None,
        };
        let page = BTreeMap::from([(question_key(0), of(0.1)), (question_key(3), of(0.9))]);
        let said = |n| effective_same(&page, &json!({ THIS_QUESTION: question_key(n) }));
        assert_eq!(said(0).as_deref(), Some("false"));
        assert_eq!(said(3).as_deref(), Some("true"));
    }
}
