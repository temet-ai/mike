use std::collections::BTreeMap;

use crate::llm::decisions::Question;
use crate::llm::decisions::point::noul;

pub const POINT: &str = "note_gate";
pub const QUESTION_SET: &str = "note_gate_v2";
pub const ABOUT_AT: f64 = 0.7;
pub const ABOUT: &str = "about_this_work";

fn about_this_work() -> Question {
    noul(
        "Is the rule or request quoted in `note` about the kind of work the calls in `tool_calls` do?",
        "The quoted rule or request covers work a call does, e.g. a rule about committing and a call that runs git commit, or a request to fix a page and calls that edit that page.",
        "The quoted rule or request covers work no call does, e.g. a rule about committing when no call commits, setup advice when nothing is being set up, or a request from earlier work that this turn's calls do not touch.",
    )
}

pub fn questions() -> BTreeMap<String, Question> {
    BTreeMap::from([(ABOUT.to_owned(), about_this_work())])
}
