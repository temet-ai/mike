use std::collections::BTreeMap;

use super::Candidate;
use crate::lesson_situation::BEFORE_GIVING;
use crate::llm::decisions::Question;
use crate::llm::decisions::point::noul;

pub const POINT: &str = "lesson_supply";
pub const QUESTION_SET: &str = "lesson_supply_v4";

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
            "Does following the lesson at `lessons.{id}` keep the assistant's work in line with the task the operator set in `task`? Where `earlier_ask` and `last_assistant_action` are present, `task` continues them: read it with them."
        ),
        "The lesson is about the kind of work `task` asks for, and following it keeps that work on track, e.g. a deploy lesson when the task is to deploy, or a test rule when the task changes the code it covers.",
        "The lesson is about other work than `task`: another tool, machine, project or job, or work the task does not ask for.",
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
