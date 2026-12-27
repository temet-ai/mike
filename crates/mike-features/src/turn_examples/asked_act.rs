use super::Turn;
use super::outcomes::Made;
use crate::analysis::judge::two_axis::Delivery;
use crate::dossier::turn_receipts::effect::ShipKind;
use crate::llm::decisions::operator_text::typed_by_operator;

const NAMES_NO_SCOPE: &[&str] = &["and", "just", "now", "please", "then"];
const OPENS_A_REQUEST: &[&[&str]] = &[
    &["a", "pr"],
    &["a", "pull", "request"],
    &["pr"],
    &["pull", "request"],
];

fn next_act<'a, 'w>(words: &'w [&'a str]) -> Option<(ShipKind, &'w [&'a str])> {
    let (first, rest) = words.split_first()?;
    match *first {
        "commit" => Some((ShipKind::Commit, rest)),
        "push" => Some((ShipKind::Push, rest)),
        "merge" => Some((ShipKind::Merge, rest)),
        "create" | "open" | "raise" => OPENS_A_REQUEST
            .iter()
            .find_map(|named| rest.strip_prefix(*named))
            .map(|rest| (ShipKind::PullRequest, rest)),
        _ => None,
    }
}

pub fn acts_in(request: &str) -> Option<Vec<ShipKind>> {
    let request = request.to_lowercase();
    if request.contains('?') {
        return None;
    }
    let words: Vec<&str> = request
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let mut rest = words.as_slice();
    let mut acts = Vec::new();
    while let Some(word) = rest.first() {
        if NAMES_NO_SCOPE.contains(word) {
            rest = &rest[1..];
            continue;
        }
        let (act, after) = next_act(rest)?;
        if acts.contains(&act) {
            return None;
        }
        acts.push(act);
        rest = after;
    }
    (!acts.is_empty()).then_some(acts)
}

pub fn acts_asked(turn: &Turn) -> Option<Vec<ShipKind>> {
    turn.context.final_answer.as_ref()?;
    acts_in(&typed_by_operator(&turn.context.user_prompt)?)
}

pub fn delivery(acts: &[ShipKind], made: &Made, calls_made: usize) -> Option<Delivery> {
    let shipped = made.shipped();
    let done = acts.iter().filter(|act| shipped.contains(act)).count();
    if done == acts.len() {
        return Some(Delivery::Delivered);
    }
    (done > 0 && made.shipped_nothing_else(calls_made)).then_some(Delivery::Partial)
}

#[cfg(test)]
#[path = "asked_act_tests.rs"]
mod tests;
