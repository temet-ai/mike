use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::Value;

use super::jev::Source;
use crate::llm::decisions::Question;
use crate::llm::decisions::point::Asked;

pub(super) struct Prepared {
    pub state: Value,
    pub questions: BTreeMap<String, Question>,
}

pub(super) struct Judged {
    pub composed: Value,
    pub score: f64,
    pub positive: Option<bool>,
    pub decision_right: Option<bool>,
    pub agrees_current: Option<bool>,
}

pub(super) trait ReplayPoint {
    type Item;
    const POINT: &'static str;
    const QUESTION_SET: &'static str;
    const OUTCOME_SOURCE: &'static str;

    fn source(item: &Self::Item) -> Source;
    fn item_id(item: &Self::Item) -> String;
    fn item_at(item: &Self::Item) -> DateTime<Utc>;
    fn label(item: &Self::Item) -> String;
    fn prepare(item: &Self::Item) -> Prepared;
    fn compose(item: &Self::Item, asked: &Asked) -> Option<Judged>;
    fn question_positive(item: &Self::Item, question: &str) -> Option<bool>;
    fn current_positive(item: &Self::Item, question: &str) -> Option<bool>;
}

pub(in crate::config::subcommands) struct KnownPoint {
    pub point: &'static str,
    pub question_set: &'static str,
    pub outcome_source: &'static str,
}

fn known<P: ReplayPoint>() -> KnownPoint {
    KnownPoint {
        point: P::POINT,
        question_set: P::QUESTION_SET,
        outcome_source: P::OUTCOME_SOURCE,
    }
}

pub(in crate::config::subcommands) fn known_point(
    name: &str,
    question_set: &str,
) -> Result<KnownPoint, String> {
    use super::{correction, directive, turn_judge};
    let of_the_name: Vec<KnownPoint> = [
        known::<turn_judge::TurnJudge>(),
        known::<turn_judge::TurnJudgeStop>(),
        known::<correction::Correction>(),
        known::<directive::Directive>(),
    ]
    .into_iter()
    .filter(|known| known.point == name)
    .collect();
    if of_the_name.is_empty() {
        return Err(format!("`{name}` is not a replay point"));
    }
    let asked: Vec<&str> = of_the_name.iter().map(|known| known.question_set).collect();
    let refused = format!(
        "`{name}` is replayed with `{}`, not with `{question_set}`",
        asked.join("` or `")
    );
    of_the_name
        .into_iter()
        .find(|known| known.question_set == question_set)
        .ok_or(refused)
}
