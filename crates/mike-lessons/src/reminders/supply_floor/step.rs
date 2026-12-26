use std::collections::BTreeMap;

use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::asking::{CONSUMER, natural, record_later};
use super::decided::{self, Decided, Remembered};
use super::let_through::Share;
use super::step_draw::{Drawing, Entered, Held};
use super::{Candidate, acts_on, in_time, known_session, state};
use crate::lesson_cache::assignment::Assignment;
use crate::lesson_cache::situation::Placed;
use crate::lesson_cache::{InjectableLesson, STEP_FLOOR};
use crate::lesson_delivery::prompt_context::PromptContext;
use crate::lesson_delivery::step::Step;
use crate::lesson_step_learning::numbers::{Seen, of_step};
use crate::llm::decisions::Question;
use crate::llm::decisions::asked_for;
use crate::llm::decisions::point::{Asked, Decider, noul};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{ItemEffect, ItemTrace, LEARNING, Trace};
use crate::wire::manifest::sha256_hex;

pub const QUESTION_SET: &str = "lesson_step_v1";
pub const ABOUT_IT_FROM: f64 = 0.5;

pub struct AtStep<'a> {
    pub session: &'a str,
    pub prompt: &'a str,
    pub earlier: &'a PromptContext,
    pub step: &'a Step,
    pub let_through: Share,
}

impl AtStep<'_> {
    fn question_about(&self, lesson: &InjectableLesson) -> String {
        let question = json!([
            QUESTION_SET,
            self.prompt,
            self.earlier.earlier_ask,
            self.earlier.last_action,
            self.step,
            lesson.id,
            lesson.revision,
            lesson.text,
        ]);
        sha256_hex(question.to_string().as_bytes())
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct StepAnswers {
    pub kept: Vec<(i64, Option<Assignment>)>,
    pub held: usize,
    pub no_answer: usize,
}

impl StepAnswers {
    fn include(&mut self, id: i64, decision: Decided, assignment: Option<Assignment>) {
        match decision {
            Decided::Sent => self.kept.push((id, assignment)),
            Decided::Held => self.held += 1,
            _ => self.no_answer += 1,
        }
    }
}

pub fn is_about(chance: f64) -> bool {
    chance >= ABOUT_IT_FROM
}

pub fn key(lesson_id: i64) -> String {
    format!("step_{lesson_id}")
}

fn about_the_step(id: i64) -> Question {
    noul(
        &format!(
            "`step` is what the assistant's last tool calls did while it works on `task`. Is `lessons.{id}` about something that the assistant is doing in `step` or has to do next because of it?"
        ),
        "The lesson is about the same tool, command, file or kind of change as the step, and the assistant can still act on it.",
        "The lesson is about something else: another tool, machine, project or kind of work that neither the step nor what follows from it touches.",
    )
}

pub async fn ask_at_step(decider: &Decider, at: &AtStep<'_>, near: &[Placed<'_>]) -> StepAnswers {
    let context_id = decided::context_of(at.session);
    let mut answers = StepAnswers::default();
    let mut fresh = Vec::new();
    for placed in near {
        let id = placed.lesson.id;
        let question = at.question_about(placed.lesson);
        match decided::at_step(at.session, context_id, id, &question) {
            Some(found) => answers.include(id, found.decision, found.assignment),
            None => fresh.push(*placed),
        }
    }
    if fresh.is_empty() {
        return answers;
    }
    let session_id = known_session(decider, at.session).await;
    if !acts_on(decider, session_id).await {
        answers.no_answer += fresh.len();
        return answers;
    }
    let call = decider.ask_unrecorded(
        QUESTION_SET,
        facts(at, &fresh),
        questions(&fresh),
        subject(session_id, &fresh),
        json!({ "about_it_from": ABOUT_IT_FROM, "match_from": STEP_FLOOR }),
    );
    let Some((asked, pending)) = in_time::heard(call).await else {
        remember(at, context_id, (&fresh, &unanswered(&fresh)));
        answers.no_answer += fresh.len();
        return answers;
    };
    asked_for::asked(decider.persist(), asked.attempt_id);
    let mut sorted = if decider.applies() {
        sorted(&asked, &fresh)
    } else {
        unanswered(&fresh)
    };
    let drawing = Drawing {
        session: at.session,
        session_id,
        context_id,
        attempt: asked.attempt_id,
        share: at.let_through,
    };
    for one in drawing.enter(decider, &held(&sorted, &fresh)).await {
        if let Some(answered) = sorted.iter_mut().find(|a| a.lesson_id == one.lesson_id) {
            answered.enter(one, asked.attempt_id);
        }
    }
    remember(at, context_id, (&fresh, &sorted));
    let effects = sorted.iter().map(Answered::effect).collect();
    let sent = sorted.iter().any(|one| one.decision == Decided::Sent);
    record_later(
        pending,
        asked.composed(json!({ "step": sorted.iter().map(Answered::json).collect::<Vec<_>>() })),
        if sent { "sent" } else { "held" },
        effects,
    );
    for one in sorted {
        answers.include(one.lesson_id, one.decision, one.assignment);
    }
    answers
}

#[derive(Debug, Clone, PartialEq)]
struct Answered {
    lesson_id: i64,
    decision: Decided,
    chance: Option<f64>,
    assignment: Option<Assignment>,
    entered: Option<Entered>,
}

impl Answered {
    fn enter(&mut self, entered: Entered, attempt: Option<Uuid>) {
        self.entered = Some(entered);
        if entered.drawn {
            self.decision = Decided::Sent;
            self.assignment = attempt.map(|attempt| Assignment {
                attempt,
                chance: entered.chance,
            });
        }
    }

    fn is_drawn(&self) -> bool {
        self.entered.is_some_and(|entered| entered.drawn)
    }

    fn for_other_requests(&self) -> (Decided, Option<Assignment>) {
        if self.is_drawn() {
            (Decided::Held, None)
        } else {
            (self.decision, self.assignment)
        }
    }

    fn action(&self) -> &'static str {
        match self.decision {
            Decided::Sent => "sent",
            Decided::Held => "held",
            _ => "no_answer",
        }
    }

    fn effect(&self) -> ItemEffect {
        let effective = match self.decision {
            Decided::Sent => Some(json!(!self.is_drawn())),
            Decided::Held => Some(json!(false)),
            _ => None,
        };
        ItemEffect {
            effective,
            chance: self.entered.map(|entered| entered.chance),
            overridden_by: self.is_drawn().then(|| "let_through".to_owned()),
            ..ItemEffect::new(key(self.lesson_id), CONSUMER, self.action())
        }
    }

    fn json(&self) -> Value {
        let mut said =
            json!({ "lesson": self.lesson_id, "chance": self.chance, "action": self.action() });
        if let Some(entered) = self.entered {
            said["draw"] = json!({ "chance": entered.chance, "drawn": entered.drawn });
        }
        said
    }
}

fn sorted(asked: &Asked, fresh: &[Placed<'_>]) -> Vec<Answered> {
    if asked.failed() {
        return unanswered(fresh);
    }
    let answered = |placed: &Placed<'_>| {
        let lesson_id = placed.lesson.id;
        let chance = asked.noul(&key(lesson_id));
        let decision = match chance {
            Some(chance) if is_about(chance) => Decided::Sent,
            Some(_) => Decided::Held,
            None => Decided::NoAnswer,
        };
        Answered {
            lesson_id,
            decision,
            chance,
            assignment: asked
                .attempt_id
                .filter(|_| decision == Decided::Sent)
                .map(natural),
            entered: None,
        }
    };
    fresh.iter().map(answered).collect()
}

fn unanswered(fresh: &[Placed<'_>]) -> Vec<Answered> {
    fresh
        .iter()
        .map(|placed| Answered {
            lesson_id: placed.lesson.id,
            decision: Decided::NoAnswer,
            chance: None,
            assignment: None,
            entered: None,
        })
        .collect()
}

fn held(sorted: &[Answered], fresh: &[Placed<'_>]) -> Vec<Held> {
    fresh
        .iter()
        .zip(sorted)
        .filter(|(_, one)| one.decision == Decided::Held)
        .map(|(placed, one)| Held {
            lesson_id: one.lesson_id,
            revision: placed.lesson.revision,
            situational: placed.lesson.situational,
        })
        .collect()
}

fn remember(at: &AtStep<'_>, context_id: i64, (asked, answered): (&[Placed<'_>], &[Answered])) {
    let decisions = asked.iter().zip(answered).map(|(placed, one)| {
        let (decision, assignment) = one.for_other_requests();
        Remembered {
            lesson_id: one.lesson_id,
            decision,
            asked: Some(at.question_about(placed.lesson)),
            assignment,
            near: None,
        }
    });
    decided::remember_at_step(at.session, context_id, decisions);
}

fn questions(fresh: &[Placed<'_>]) -> BTreeMap<String, Question> {
    fresh
        .iter()
        .map(|placed| (key(placed.lesson.id), about_the_step(placed.lesson.id)))
        .collect()
}

fn facts(at: &AtStep<'_>, fresh: &[Placed<'_>]) -> Value {
    let lessons: Vec<_> = fresh
        .iter()
        .map(|placed| candidate(placed.lesson))
        .collect();
    let mut facts = state::state(at.prompt, at.earlier, &lessons);
    facts["step"] = json!(at.step);
    let seen = Seen {
        step: at.step,
        words: &at.step.words(),
        task: facts["task"].as_str().unwrap_or_default(),
    };
    let numbers: Map<String, Value> = fresh
        .iter()
        .map(|placed| {
            let numbers = of_step(&seen, placed.lesson, placed.relevance);
            (key(placed.lesson.id), numbers)
        })
        .collect();
    facts[LEARNING] = Value::Object(numbers);
    facts
}

fn candidate(lesson: &InjectableLesson) -> Candidate<'_> {
    Candidate {
        situational: false,
        ..Candidate::from(lesson)
    }
}

fn subject(session_id: Option<i64>, fresh: &[Placed<'_>]) -> DecisionSubject {
    let of = format!("step:{}", in_time::prompt_id().unwrap_or_else(Uuid::new_v4));
    let items = fresh
        .iter()
        .map(|placed| {
            let lesson = placed.lesson;
            let item = ItemTrace {
                revision: Some(lesson.revision.to_string()),
                ..ItemTrace::of(format!("{of}/lesson:{}", lesson.id))
            };
            (key(lesson.id), item)
        })
        .collect();
    DecisionSubject {
        session_id,
        trace: Trace {
            subject_key: Some(of),
            feature_version: Some(QUESTION_SET.to_owned()),
            items,
            ..Trace::default()
        },
        ..DecisionSubject::default()
    }
}

#[cfg(test)]
#[path = "step_tests.rs"]
mod tests;
