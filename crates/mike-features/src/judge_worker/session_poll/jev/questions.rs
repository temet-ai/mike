use std::collections::BTreeMap;

use crate::llm::decisions::Question;

pub const POINT: &str = "session_judge";
pub const QUESTION_SET: &str = "session_judge_v3";

pub const OUTCOME: &str = "outcome";
pub const QUALITY: &str = "quality";

pub const QUALITY_LEVELS: [&str; 5] = [
    "The session did not do what the operator asked, or left it broken.",
    "The session did a small part of what was asked.",
    "The session did about half of what was asked.",
    "The session did most of what was asked, with gaps.",
    "The session did everything the operator asked, and showed it working.",
];

pub fn questions() -> BTreeMap<String, Question> {
    BTreeMap::from([
        (
            OUTCOME.to_owned(),
            crate::llm::decisions::point::choice(
                "exchanges holds the whole session in order: each message and the reply that closed its turn. Judging by how the last exchanges end, set against everything the operator asked for in the session, with the recorded facts in ledger, which outcome describes the session?",
                &[
                    (
                        "success",
                        "What the operator asked for was done by the end of the session.",
                    ),
                    (
                        "partial",
                        "Some of what the operator asked for was done and part was left.",
                    ),
                    (
                        "failure",
                        "The session ended without doing what the operator asked, or ended broken.",
                    ),
                    (
                        "in_progress",
                        "The session is still going or waiting: the end of the text shows work underway, a question put to the operator, or the latest ask not yet answered.",
                    ),
                    (
                        "unknown",
                        "The text does not show how the session went.",
                    ),
                ],
            ),
        ),
        (
            QUALITY.to_owned(),
            Question::Score {
                instructions: "How much of what the operator asked for in exchanges do the closing replies show as done and working?".to_owned(),
                criteria: QUALITY_LEVELS.iter().map(|c| (*c).to_owned()).collect(),
            },
        ),
    ])
}
