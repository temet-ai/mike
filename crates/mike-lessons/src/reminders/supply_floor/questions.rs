use std::collections::BTreeMap;

use super::Candidate;
use crate::lesson_situation::BEFORE_GIVING;
use crate::llm::decisions::Question;
use crate::llm::decisions::point::noul;

pub const POINT: &str = "lesson_supply";
pub const QUESTION_SET: &str = "lesson_supply_v5";

pub fn key(lesson_id: i64) -> String {
    format!("lesson_{lesson_id}")
}

pub fn situation_key(lesson_id: i64) -> String {
    format!("situation_{lesson_id}")
}

pub fn questions(lessons: &[Candidate<'_>]) -> BTreeMap<String, Question> {
    let about_the_task = lessons
        .iter()
        .map(|lesson| (key(lesson.id), fits(lesson.id)));
    let come_up = lessons
        .iter()
        .filter(|lesson| lesson.situational)
        .map(|lesson| (situation_key(lesson.id), situation(lesson.id)));
    about_the_task.chain(come_up).collect()
}

fn fits(id: i64) -> Question {
    noul(
        &format!(
            "Is `lessons.{id}` about the work the assistant has to do for `task`? Where `earlier_ask` and `last_assistant_action` are present, `task` goes on with that work."
        ),
        "The lesson is about something this work involves: the same tool, command, file, service, kind of change or kind of answer.",
        "The lesson is about something else: another tool, machine, project or kind of work that this task does not touch.",
    )
}

fn situation(id: i64) -> Question {
    noul(
        &format!(
            "Does the work in `task` come to the situation that the lesson at `lessons.{id}` is about: will the assistant, in doing what `task` asks through to its end, do or set out to do the thing the lesson governs? `task` may only carry on earlier work, as \"fix it\", \"do it\" or an empty text does: then judge the work that `earlier_ask` and `last_assistant_action` show is under way."
        ),
        &format!(
            "{} This includes a step that finishing the task needs.",
            BEFORE_GIVING.met()
        ),
        &format!(
            "{} This includes a task of the same kind of work that is outside the lesson's situation, and work that cannot be told from `task`, `earlier_ask` and `last_assistant_action`.",
            BEFORE_GIVING.not_met()
        ),
    )
}
