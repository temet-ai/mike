use std::collections::BTreeMap;

use super::questions::{Open, ReplyWording, StopWording, reply_asked, stop_asked};
use crate::llm::decisions::Question;

pub const PROGRAM_QUESTION_SET: &str = "turn_judge_program_v3";
pub const PROGRAM_STOP_SET: &str = "turn_judge_stop_program_v1";

const ASKED_BY_A_PROGRAM: StopWording = StopWording {
    delivery: "`program_request` was written by the program that runs this session, not by a person. Compare it with `assistant_turn_end`. How much of what the program asked for, a plan or a verdict included, is done at the end of the turn?",
    own_error: (
        "Does the assistant text admit an error or a correction loop, or does `program_request` send earlier work back (a failed check, a review finding, a reminder)?",
        "The turn admits a mistake or the program's prompt sends earlier work back.",
    ),
};

const ANSWERED_BY_A_PROGRAM: ReplyWording = ReplyWording {
    reaction: "The program that runs this session reads `assistant_turn_end` and then types `program_next_message`. What does the message do? The next step or round of a fixed sequence goes along with the turn.",
    finds_fault: "Does `program_next_message` send the assistant's work back or remind it of something it has not done: a failed check, a review finding, a refused verdict, the same thing asked again?",
};

pub fn program_stop_questions(open: Open) -> BTreeMap<String, Question> {
    stop_asked(&ASKED_BY_A_PROGRAM, open)
}

pub fn program_reply_questions() -> BTreeMap<String, Question> {
    reply_asked(&ANSWERED_BY_A_PROGRAM)
}
