use std::collections::BTreeMap;

use super::questions::{Shape, Wording, asked};
use crate::llm::decisions::Question;

pub const PROGRAM_QUESTION_SET: &str = "turn_judge_program_v2";

const BY_A_PROGRAM: Wording = Wording {
    delivery: "`program_request` was written by the program that runs this session, not by a person. Compare it with `assistant_turn_end`. How much of what the program asked for, a plan or a verdict included, is done at the end of the turn?",
    reaction: "The program that runs this session reads `assistant_turn_end` and then types `program_next_message`. What does the message do? The next step or round of a fixed sequence goes along with the turn.",
    finds_fault: "Does `program_next_message` send the assistant's work back or remind it of something it has not done: a failed check, a review finding, a refused verdict, the same thing asked again?",
    own_error: (
        "Does the assistant text admit an error or a correction loop, or does `program_request` send earlier work back (a failed check, a review finding, a reminder)?",
        "The turn admits a mistake or the program's prompt sends earlier work back.",
    ),
};

pub fn program_questions(shape: Shape) -> BTreeMap<String, Question> {
    asked(&BY_A_PROGRAM, shape)
}
