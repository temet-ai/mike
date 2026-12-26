use std::collections::BTreeMap;

use serde_json::Value;

use super::POINT;
use crate::analysis::judge::jev::questions::{
    CHECK_HAPPENED, CHECKED, DELIVERY, FINDS_FAULT, REACTION, SHIPMENT_HAPPENED, SHIPPED,
};
use crate::analysis::judge::jev::{acted_on, acted_on_together};
use crate::llm::decisions::Answer;
use crate::llm::decisions::learning::replay::{Composer, Effective};
use crate::llm::decisions::point::Asked;
use crate::steerer::correction_classifier::link::{self, ANSWERS_TURN};
use crate::steerer::correction_classifier::questions::{CORRECTS, KIND};
use crate::steerer::correction_classifier::{self, Reading};

type Answers = BTreeMap<String, Answer>;

const COMPOSED: &str = "composed";

fn judge_reads(answers: &Answers, question: &str) -> Option<String> {
    acted_on(&Asked::answered(answers.clone()), question)
}

fn reply_reads(answers: &Answers, ask: &Value, question: &str) -> Option<String> {
    acted_on_together(answers, ask.get(COMPOSED), question)
}

fn classifier_reads(answers: &Answers, question: &str) -> Option<String> {
    Reading::of(&Asked::answered(answers.clone())).acted_on(question)
}

const OF_THE_JUDGE: [(&str, u32, Effective); 7] = [
    (REACTION, 2, |said, ask| reply_reads(said, ask, REACTION)),
    (FINDS_FAULT, 2, |said, ask| {
        reply_reads(said, ask, FINDS_FAULT)
    }),
    (DELIVERY, 1, |said, _| judge_reads(said, DELIVERY)),
    (SHIPPED, 1, |said, _| judge_reads(said, SHIPPED)),
    (CHECKED, 1, |said, _| judge_reads(said, CHECKED)),
    (SHIPMENT_HAPPENED, 2, |said, _| {
        judge_reads(said, SHIPMENT_HAPPENED)
    }),
    (CHECK_HAPPENED, 3, |said, _| {
        judge_reads(said, CHECK_HAPPENED)
    }),
];

const OF_THE_CLASSIFIER: [(&str, u32, Effective); 3] = [
    (CORRECTS, 1, |said, _| classifier_reads(said, CORRECTS)),
    (KIND, 1, |said, _| classifier_reads(said, KIND)),
    (ANSWERS_TURN, 1, |said, _| link::acted_on(said)),
];

pub fn composers() -> Vec<Composer> {
    let of = |point: &'static str| {
        move |(axis, version, effective): (&'static str, u32, Effective)| Composer {
            point,
            axis,
            version,
            effective,
        }
    };
    OF_THE_JUDGE
        .into_iter()
        .map(of(POINT))
        .chain(
            OF_THE_CLASSIFIER
                .into_iter()
                .map(of(correction_classifier::POINT)),
        )
        .collect()
}

#[cfg(test)]
#[path = "composers_tests.rs"]
mod tests;
