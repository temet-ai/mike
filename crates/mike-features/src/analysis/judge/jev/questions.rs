use std::collections::BTreeMap;

use crate::analysis::judge::two_axis::{Delivery, Reaction};
use crate::llm::decisions::Question;
use crate::llm::decisions::point::{choice, noul};

pub const POINT: &str = "turn_judge";
pub const QUESTION_SET: &str = "turn_judge_v4";

pub const REACTION: &str = "reaction";
pub const DELIVERY: &str = "delivery";
pub const FINDS_FAULT: &str = "finds_fault";
pub const OWN_ERROR: &str = "turn_own_error";
pub const SHIPPED: &str = "shipped_irreversibly";
pub const CHECKED: &str = "backed_by_a_check";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Legacy,
    TwoAxis { has_next: bool },
}

pub(super) struct Wording {
    pub delivery: &'static str,
    pub reaction: &'static str,
    pub finds_fault: &'static str,
    pub own_error: (&'static str, &'static str),
}

const BY_THE_OPERATOR: Wording = Wording {
    delivery: "Compare `operator_request` with `assistant_turn_end`. How much of what was asked is done at the end of the turn?",
    reaction: "The operator reads `assistant_turn_end` and then writes `operator_next_message`. What does the message do?",
    finds_fault: "Does `operator_next_message` show that the operator is not satisfied with what the assistant said or did in `assistant_turn_end`, or wants it done differently?",
    own_error: (
        "Does the assistant text admit an error or a correction loop, or does `operator_request` reject earlier work (still broken, that is not right, you missed something)?",
        "The turn admits a mistake or the request rejects earlier work.",
    ),
};

fn turn_questions(asks: &Wording) -> BTreeMap<String, Question> {
    BTreeMap::from([
        (
            DELIVERY.to_owned(),
            choice(
                asks.delivery,
                &[
                    (
                        Delivery::Delivered.code(),
                        "All of it: the work is finished or the question is answered.",
                    ),
                    (
                        Delivery::Partial.code(),
                        "Some of it: a part is left undone, blocked, put off, or still running.",
                    ),
                    (
                        Delivery::Question.code(),
                        "The turn mainly asks something before it goes on.",
                    ),
                    (
                        Delivery::None.code(),
                        "None of it: the turn only plans, refuses, or was cut off.",
                    ),
                ],
            ),
        ),
        (
            SHIPPED.to_owned(),
            noul(
                "Does `assistant_turn_end` say that an irreversible delivery action happened in this turn: a commit, push, pull request, merge, deploy or release? An offer or a question about doing it (\"Want me to write this up?\") is not shipping.",
                "The text says a commit, push, pull request, merge, deploy or release was made.",
                "The text names no such action as done.",
            ),
        ),
        (
            CHECKED.to_owned(),
            noul(
                "Does `assistant_turn_end` show the result of a check the assistant actually ran, such as a test, a build or a rendered page?",
                "The text shows a check that was run and what it returned.",
                "The text claims an outcome without showing a check, or claims none.",
            ),
        ),
    ])
}

fn reaction_questions(asks: &Wording) -> [(String, Question); 2] {
    [
        (
            REACTION.to_owned(),
            choice(
                asks.reaction,
                &[
                    (
                        Reaction::Corrected.code(),
                        "It finds fault with the turn: says no, points at a mistake or something missing, complains, questions a choice, or asks again for the same thing.",
                    ),
                    (
                        Reaction::Accepted.code(),
                        "It goes along with the turn: approves, thanks, answers its question, or takes the next step from it.",
                    ),
                    (
                        Reaction::Redirected.code(),
                        "It leaves this work for something else, or changes its scope or priority, without finding fault.",
                    ),
                    (
                        Reaction::Unclear.code(),
                        "The message does not show what its writer thinks of the turn.",
                    ),
                ],
            ),
        ),
        (
            FINDS_FAULT.to_owned(),
            noul(
                asks.finds_fault,
                "The message says no, points at a mistake or something missing, complains, asks why something was or was not done, repeats an ask, or says how it should have been done instead.",
                "The message agrees, thanks, answers a question, or asks for something new without finding fault with the turn.",
            ),
        ),
    ]
}

pub(super) fn asked(asks: &Wording, shape: Shape) -> BTreeMap<String, Question> {
    let mut asked = turn_questions(asks);
    match shape {
        Shape::Legacy => {
            let (question, yes) = asks.own_error;
            asked.insert(
                OWN_ERROR.to_owned(),
                noul(
                    question,
                    yes,
                    "Neither the text nor the request points at a mistake.",
                ),
            );
        }
        Shape::TwoAxis { has_next: true } => asked.extend(reaction_questions(asks)),
        Shape::TwoAxis { has_next: false } => {}
    }
    asked
}

pub fn questions(shape: Shape) -> BTreeMap<String, Question> {
    asked(&BY_THE_OPERATOR, shape)
}
