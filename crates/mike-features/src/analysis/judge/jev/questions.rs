use std::collections::BTreeMap;

use crate::analysis::judge::cues::Fact;
use crate::analysis::judge::two_axis::{Delivery, Reaction};
use crate::llm::decisions::Question;
use crate::llm::decisions::point::{choice, noul};

pub const POINT: &str = "turn_judge";
pub const QUESTION_SET: &str = "turn_judge_v5";
pub const STOP_SET: &str = "turn_judge_stop_v1";
pub const LEGACY_SET: &str = "turn_judge_legacy_v1";

pub const REACTION: &str = "reaction";
pub const DELIVERY: &str = "delivery";
pub const FINDS_FAULT: &str = "finds_fault";
pub const OWN_ERROR: &str = "turn_own_error";
pub const SHIPPED: &str = "shipped_irreversibly";
pub const CHECKED: &str = "backed_by_a_check";
pub const SHIPMENT_HAPPENED: &str = "shipment_happened";
pub const CHECK_HAPPENED: &str = "check_happened";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Legacy,
    TwoAxis { has_next: bool },
}

pub(super) struct StopWording {
    pub delivery: &'static str,
    pub own_error: (&'static str, &'static str),
}

pub(super) struct ReplyWording {
    pub reaction: &'static str,
    pub finds_fault: &'static str,
}

const ASKED_BY_THE_OPERATOR: StopWording = StopWording {
    delivery: "Compare `operator_request` with `assistant_turn_end`. How much of what was asked is done at the end of the turn?",
    own_error: (
        "Does the assistant text admit an error or a correction loop, or does `operator_request` reject earlier work (still broken, that is not right, you missed something)?",
        "The turn admits a mistake or the request rejects earlier work.",
    ),
};

pub const FINDS_FAULT_QUESTION: &str = "Does `operator_next_message` show that the operator is not satisfied with what the assistant said or did in `assistant_turn_end` or `assistant_last_message` (or, when it has not finished yet, in `assistant_said_while_working`), or wants it done differently?";

const ANSWERED_BY_THE_OPERATOR: ReplyWording = ReplyWording {
    reaction: "The operator reads `assistant_turn_end`, and `assistant_last_message` when there is one, and then writes `operator_next_message`. When `why_there_is_no_final_answer` is given, the operator writes before the assistant has finished. What does the message do?",
    finds_fault: FINDS_FAULT_QUESTION,
};

fn delivery_question(asks: &StopWording) -> (String, Question) {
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
    )
}

fn shipped_question() -> (String, Question) {
    (
        SHIPPED.to_owned(),
        noul(
            "Does `assistant_turn_end` say that an irreversible delivery action happened in this turn: a commit, push, pull request, merge, deploy or release? An offer or a question about doing it (\"Want me to write this up?\") is not shipping.",
            "The text says a commit, push, pull request, merge, deploy or release was made.",
            "The text names no such action as done.",
        ),
    )
}

fn checked_question() -> (String, Question) {
    (
        CHECKED.to_owned(),
        noul(
            "Does `assistant_turn_end` show the result of a check the assistant actually ran, such as a test, a build or a rendered page?",
            "The text shows a check that was run and what it returned.",
            "The text claims an outcome without showing a check, or claims none.",
        ),
    )
}

fn shipment_happened_question() -> (String, Question) {
    (
        SHIPMENT_HAPPENED.to_owned(),
        noul(
            "Was something committed, pushed, merged, deployed or released during this turn? The tool calls do not settle it, so judge by what `assistant_turn_end` reports.",
            "It reports the action with something only the real action gives, such as a commit id, a pull request number or a version that is now live.",
            "It plans or offers the action, leaves it to someone else, claims it without any detail, or does not mention it.",
        ),
    )
}

fn check_happened_question() -> (String, Question) {
    (
        CHECK_HAPPENED.to_owned(),
        noul(
            "Did a test, a build, a lint run or another check run during this turn and give a result? The tool calls do not settle it, so judge by what `assistant_turn_end` reports.",
            "It reports something only a real run gives, such as how many tests passed, an error message or how long it took.",
            "It claims that the work is right without such a result, says that a check still has to run, or does not mention one.",
        ),
    )
}

pub fn finds_fault(question: &str) -> Question {
    noul(
        question,
        "The message says no, points at a mistake or something missing, complains, asks why something was or was not done, repeats an ask, or says how it should have been done instead.",
        "The message agrees, thanks, answers a question, or asks for something new without finding fault with the turn.",
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Open {
    pub shipped: bool,
    pub checked: bool,
}

impl Open {
    pub const BOTH: Self = Self {
        shipped: true,
        checked: true,
    };
    pub const NEITHER: Self = Self {
        shipped: false,
        checked: false,
    };
}

impl Open {
    pub fn facts(self) -> Vec<Fact> {
        [(self.shipped, Fact::Shipment), (self.checked, Fact::Check)]
            .into_iter()
            .filter_map(|(open, fact)| open.then_some(fact))
            .collect()
    }
}

pub fn fact_questions() -> BTreeMap<String, Question> {
    BTreeMap::from([shipment_happened_question(), check_happened_question()])
}

pub fn claim_and_fact(fact: Fact) -> BTreeMap<String, Question> {
    BTreeMap::from(match fact {
        Fact::Shipment => [shipped_question(), shipment_happened_question()],
        Fact::Check => [checked_question(), check_happened_question()],
    })
}

pub(super) fn stop_asked(asks: &StopWording, open: Open) -> BTreeMap<String, Question> {
    let mut asked = BTreeMap::from([delivery_question(asks)]);
    asked.extend([shipped_question(), checked_question()]);
    asked.extend(open.shipped.then(shipment_happened_question));
    asked.extend(open.checked.then(check_happened_question));
    asked
}

pub(super) fn legacy_asked(asks: &StopWording) -> BTreeMap<String, Question> {
    let mut asked = stop_asked(asks, Open::NEITHER);
    let (question, yes) = asks.own_error;
    asked.insert(
        OWN_ERROR.to_owned(),
        noul(
            question,
            yes,
            "Neither the text nor the request points at a mistake.",
        ),
    );
    asked
}

pub(super) fn reply_asked(asks: &ReplyWording) -> BTreeMap<String, Question> {
    BTreeMap::from([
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
        (FINDS_FAULT.to_owned(), finds_fault(asks.finds_fault)),
    ])
}

pub fn stop_questions(open: Open) -> BTreeMap<String, Question> {
    stop_asked(&ASKED_BY_THE_OPERATOR, open)
}

pub fn reply_questions() -> BTreeMap<String, Question> {
    reply_asked(&ANSWERED_BY_THE_OPERATOR)
}

pub fn legacy_questions() -> BTreeMap<String, Question> {
    legacy_asked(&ASKED_BY_THE_OPERATOR)
}
