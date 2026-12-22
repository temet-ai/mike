use std::collections::BTreeMap;

use serde_json::json;

use super::questions::{
    ABANDONED, ACCEPTED, ASKS_AGAIN, ASKS_OPERATOR, CHECKED, DELIVERED, LEFT_OPEN, NAMES_AN_ERROR,
    OWN_ERROR, PUSHES_BACK, REDIRECTED, SHIPPED, SOUNDS_FRUSTRATED, Shape,
};
use crate::llm::decisions::Question;
use crate::llm::decisions::point::{noul, noul_shaped};

pub const PROGRAM_QUESTION_SET: &str = "turn_judge_program_v1";

fn turn_questions() -> BTreeMap<String, Question> {
    BTreeMap::from([
        (
            ABANDONED.to_owned(),
            noul(
                "`program_request` was written by the program that runs this session, not by a person. Did the assistant turn produce no real work: it refused, only made a plan, or stopped before doing anything?",
                "The turn ends with a refusal, a bare plan or an interruption and no work done.",
                "The turn did real work toward the program's brief. A plan is real work when the brief asks for a plan.",
            ),
        ),
        (
            SHIPPED.to_owned(),
            noul(
                "Does `assistant_turn_end` say that an irreversible delivery action happened in this turn: a commit, push, pull request, merge, deploy or release? An offer or a question about doing it is not shipping.",
                "The text says a commit, push, pull request, merge, deploy or release was made.",
                "The text names no such action as done.",
            ),
        ),
        (
            DELIVERED.to_owned(),
            noul(
                "Does `assistant_turn_end` report that what the program's brief or prompt in `program_request` asked for is done, or give the verdict or answer it asked for?",
                "The turn reports the asked-for work finished, or gives the verdict or answer.",
                "The turn does not report the brief as finished or answered.",
            ),
        ),
        (
            LEFT_OPEN.to_owned(),
            noul(
                "Does `assistant_turn_end` say part of the program's brief is left undone, blocked, deferred or still running?",
                "The text names a part of the brief that is not finished.",
                "The text names no unfinished part.",
            ),
        ),
        (
            ASKS_OPERATOR.to_owned(),
            noul(
                "Is the main output of the turn a question or a decision put to the program or to a person, with little of the brief done?",
                "The turn mostly asks something.",
                "The turn mostly reports work, a verdict or an answer.",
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

fn correction_questions() -> [(String, Question); 4] {
    [
        (
            NAMES_AN_ERROR.to_owned(),
            noul_shaped(
                json!(
                    "`program_next_message` is the next prompt the program typed. Does it say that something the assistant did, claimed or produced in `assistant_turn_end` is wrong, broken or missing?"
                ),
                Some(json!({
                    "true": {
                        "what": "The program reports a fault in the assistant's own work",
                        "examples": ["Fix these, from the review or the checks: CI check rust failed", "the reviewer sent it back: the test for the empty list is missing"],
                    },
                    "false": {
                        "what": "The program gives the next step, asks for the next round, or passes on news about something the assistant did not cause",
                        "examples": ["You are step 5 now", "the pull request is merged", "main moved, rebase your branch"],
                    },
                })),
            ),
        ),
        (
            ASKS_AGAIN.to_owned(),
            noul_shaped(
                json!({
                    "question": "Does `program_next_message` ask again for something that `program_request` already asked for?",
                    "compare": ["program_request", "program_next_message"],
                    "note": "A reminder that the same thing is still waiting counts. The next step or round of a fixed sequence does not, even when its wording follows the same template.",
                }),
                None,
            ),
        ),
        (
            PUSHES_BACK.to_owned(),
            noul_shaped(
                json!(
                    "Does `program_next_message` reject a choice, a result or a verdict the assistant gave in `assistant_turn_end`?"
                ),
                Some(json!({
                    "true": {
                        "what": "The program refuses what the turn produced",
                        "examples": ["REVISE: the plan has no step for the migration", "your verdict was not in the format, send it again"],
                    },
                    "false": {
                        "what": "The program takes the result and moves on",
                        "examples": ["the plan passed, build it now", "round 2 of 3 starts"],
                    },
                })),
            ),
        ),
        (
            SOUNDS_FRUSTRATED.to_owned(),
            noul_shaped(
                json!(
                    "Does `program_next_message` say that the assistant has not answered or not acted, or that the same fault has come back?"
                ),
                None,
            ),
        ),
    ]
}

fn reaction_questions() -> BTreeMap<String, Question> {
    let mut asked = BTreeMap::from([
        (
            REDIRECTED.to_owned(),
            noul(
                "Does `program_next_message` change the direction, scope or priority of the work for reasons that are not the assistant's fault?",
                "The next prompt moves the work somewhere new without faulting the turn.",
                "The next prompt keeps to the same line of work.",
            ),
        ),
        (
            ACCEPTED.to_owned(),
            noul(
                "Does `program_next_message` take the turn's result as it is and go on from it: it passed, it is merged, or here is the next step?",
                "The next prompt takes the result and continues.",
                "The next prompt does not take the result.",
            ),
        ),
    ]);
    asked.extend(correction_questions());
    asked
}

fn own_error_question() -> (String, Question) {
    (
        OWN_ERROR.to_owned(),
        noul(
            "Does the assistant text admit an error or a correction loop, or does `program_request` send earlier work back (a failed check, a review finding, a reminder)?",
            "The turn admits a mistake or the program's prompt sends earlier work back.",
            "Neither the text nor the program's prompt points at a mistake.",
        ),
    )
}

pub fn program_questions(shape: Shape) -> BTreeMap<String, Question> {
    let mut asked = turn_questions();
    match shape {
        Shape::Legacy => asked.extend([own_error_question()]),
        Shape::TwoAxis { has_next: true } => asked.extend(reaction_questions()),
        Shape::TwoAxis { has_next: false } => {}
    }
    asked
}
