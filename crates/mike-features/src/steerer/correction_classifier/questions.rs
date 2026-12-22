use std::collections::BTreeMap;

use crate::llm::decisions::Question;
use crate::llm::decisions::point::{choice, noul};

pub const POINT: &str = "correction_classifier";
pub const QUESTION_SET: &str = "correction_classifier_v1";
pub const CORRECTS: &str = "corrects_prior_turn";
pub const INTERJECTION_SET: &str = "correction_classifier_interjection_v1";
pub const KIND: &str = "interjection_kind";
pub const STAGE_CORRECTION: &str = "stage_correction";

pub const KINDS: [(&str, &str); 6] = [
    (
        "progress",
        "Asks where the work stands, whether it is done, or why it is taking so long.",
    ),
    (
        "push_to_finish",
        "Tells the assistant to get the work done, merged, deployed or shipped now, without saying how the work itself should change.",
    ),
    (
        STAGE_CORRECTION,
        "Says how this stage of the automated work should be done, so that the next session with the same role would do it differently too. For example: a reviewer should not rerun the tests; if CI is red there is nothing to review; find this locally and not in CI.",
    ),
    (
        "frustration",
        "Swears or shows exasperation and asks for nothing else.",
    ),
    (
        "instruction",
        "Gives a new instruction, a decision, an approval or an answer that belongs to this piece of work only.",
    ),
    (
        "clarification",
        "Asks whether the assistant understood, asks what something means, or explains what was meant.",
    ),
];

pub fn questions() -> BTreeMap<String, Question> {
    BTreeMap::from([(
        CORRECTS.to_owned(),
        noul(
            "Does operator_message say or imply that the assistant got something wrong in prior_turn_end: a mistake, a misread ask, a false claim, an ignored instruction, or work that was not done? Asking for the same thing again counts.",
            "The message corrects, challenges or rejects what the assistant said or did in the prior turn.",
            "The message adds to the work, answers a question, approves, or changes the subject without faulting the prior turn.",
        ),
    )])
}

pub fn interjection_questions() -> BTreeMap<String, Question> {
    let mut asked = questions();
    asked.insert(
        KIND.to_owned(),
        choice(
            "A program started this session to do the work described in stage, and a person typed operator_message into it while it ran. What is the person mainly doing? When a message does two things, choose the one the person would be most annoyed to have ignored.",
            &KINDS,
        ),
    );
    asked
}
