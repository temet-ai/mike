mod asking;
pub(crate) mod background;
pub mod commit;
pub mod compose;
pub mod decided;
mod fitted;
mod in_time;
pub mod let_through;
pub(crate) mod model_draw;
pub mod questions;
pub mod rows;
pub mod state;
pub mod step;
mod step_draw;

#[cfg(test)]
#[path = "actor_tests.rs"]
mod actor_tests;
#[cfg(test)]
mod fallback_tests;
#[cfg(test)]
pub mod rows_tests;
#[cfg(test)]
mod tests;

use crate::lesson_cache::InjectableLesson;
use crate::lesson_delivery::prompt_context::PromptContext;
use crate::llm::decisions::point::Decider;
use crate::session_state::actors::{self, Decision, PEOPLE_SEATS_AND_CODEX, Policy};
use crate::state_store::{REQUEST_PRIME_BUDGET, prime_session};
use asking::{Asking, ask};
pub use compose::{FLOOR, Supply, compose};
use decided::Decided;
use let_through::Share;
pub use questions::{POINT, QUESTION_SET};

pub static POLICY: Policy = Policy::new(POINT, PEOPLE_SEATS_AND_CODEX);

pub fn is_held(session: &str, lesson_id: i64) -> bool {
    decided::decision(session, lesson_id) == Some(Decided::Held)
}

pub fn topic_is_held(session: &str, lesson_id: i64) -> bool {
    decided::decision(session, decided::of_topic(lesson_id)) == Some(Decided::Held)
}

#[derive(Default)]
pub struct Context<'a> {
    pub session: &'a str,
    pub text: &'a str,
    pub earlier: PromptContext,
    pub defer: bool,
    pub situations: bool,
    pub let_through: Share,
}

impl<'a> Context<'a> {
    pub fn for_request(session: &'a str, text: &'a str) -> Self {
        Self {
            session,
            text,
            earlier: PromptContext::default(),
            defer: true,
            situations: false,
            let_through: Share::default(),
        }
    }
}

fn session_db_id(decider: &Decider, session: &str) -> Option<i64> {
    let uuid = uuid::Uuid::parse_str(session).ok()?;
    decider.persist().id_cache.session(&uuid)
}

#[derive(Debug, Clone, Copy)]
pub struct Candidate<'a> {
    pub id: i64,
    pub kind: &'a str,
    pub text: &'a str,
    pub situational: bool,
    pub topic_line: bool,
}

impl Candidate<'_> {
    fn remembered_as(&self) -> i64 {
        if self.topic_line {
            decided::of_topic(self.id)
        } else {
            self.id
        }
    }
}

impl<'a> From<&'a InjectableLesson> for Candidate<'a> {
    fn from(lesson: &'a InjectableLesson) -> Self {
        Self {
            id: lesson.id,
            kind: &lesson.kind,
            text: &lesson.text,
            situational: lesson.situational,
            topic_line: false,
        }
    }
}

#[derive(Debug, Default)]
struct Answers {
    kept: Vec<i64>,
    held: Vec<i64>,
    not_yet: Vec<i64>,
    no_room: Vec<i64>,
}

impl Answers {
    fn add(&mut self, later: Self) {
        self.kept.extend(later.kept);
        self.held.extend(later.held);
        self.not_yet.extend(later.not_yet);
        self.no_room.extend(later.no_room);
    }

    fn has(&self, id: i64) -> bool {
        [&self.kept, &self.held, &self.not_yet, &self.no_room]
            .iter()
            .any(|ids| ids.contains(&id))
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Kept {
    pub ids: Vec<i64>,
    pub not_yet: usize,
    pub no_answer: usize,
    pub no_room: usize,
}

struct Sorted<'a> {
    answers: Answers,
    fresh: Vec<Candidate<'a>>,
}

fn sort_decided<'a>(
    context: &Context<'_>,
    context_id: i64,
    lessons: &[Candidate<'a>],
) -> Sorted<'a> {
    let mut sorted = Sorted {
        answers: Answers::default(),
        fresh: Vec::new(),
    };
    for lesson in lessons {
        let asked = state::asked_about(context, lesson);
        let known = decided::decision_in(
            context.session,
            context_id,
            lesson.remembered_as(),
            asked.as_deref(),
        );
        match known {
            Some(Decided::Sent) => sorted.answers.kept.push(lesson.id),
            Some(Decided::Held) => sorted.answers.held.push(lesson.id),
            Some(Decided::NotYet) => sorted.answers.not_yet.push(lesson.id),
            Some(Decided::NoAnswer) => {}
            Some(Decided::KeptByFit) | None => sorted.fresh.push(*lesson),
        }
    }
    sorted
}

pub async fn apply(
    decider: &Decider,
    context: &Context<'_>,
    lessons: &[Candidate<'_>],
) -> Vec<i64> {
    apply_counted(decider, context, lessons).await.ids
}

pub async fn apply_counted(
    decider: &Decider,
    context: &Context<'_>,
    lessons: &[Candidate<'_>],
) -> Kept {
    let lessons: Vec<Candidate<'_>> = lessons
        .iter()
        .map(|lesson| Candidate {
            situational: lesson.situational && context.situations,
            ..*lesson
        })
        .collect();
    if lessons.is_empty() {
        return Kept::default();
    }
    let answers = answers(decider, context, &lessons).await;
    Kept {
        ids: in_order(&lessons, &answers.kept),
        not_yet: lessons
            .iter()
            .filter(|lesson| !lesson.topic_line && answers.not_yet.contains(&lesson.id))
            .count(),
        no_answer: lessons
            .iter()
            .filter(|lesson| !lesson.topic_line && !answers.has(lesson.id))
            .count(),
        no_room: answers.no_room.len(),
    }
}

async fn answers(decider: &Decider, context: &Context<'_>, lessons: &[Candidate<'_>]) -> Answers {
    let _primed = prime_session(context.session, REQUEST_PRIME_BUDGET).await;
    let context_id = decided::context_of(context.session);
    let (by_fit, asked): (Vec<_>, Vec<_>) = lessons
        .iter()
        .copied()
        .partition(|lesson| fitted::goes_out(context.session, lesson));
    let mut sorted = sort_decided(context, context_id, &asked);
    if by_fit.is_empty() && sorted.fresh.is_empty() {
        return sorted.answers;
    }
    let session_id = known_session(decider, context.session).await;
    let acts = acts_on(decider, session_id).await;
    if acts && !by_fit.is_empty() {
        sorted
            .answers
            .add(fitted::kept(context, context_id, &by_fit));
    }
    if sorted.fresh.is_empty() {
        return sorted.answers;
    }
    if context.defer {
        background::schedule(decider, context, context_id, &sorted.fresh);
        return sorted.answers;
    }
    let (topics, fresh): (Vec<Candidate<'_>>, Vec<Candidate<'_>>) = sorted
        .fresh
        .iter()
        .copied()
        .partition(|lesson| lesson.topic_line);
    let mut later = topics;
    if acts && !fresh.is_empty() {
        let (now, rest) = in_time::split(&fresh);
        let only_now = rest.iter().filter(|lesson| lesson.situational);
        sorted.answers.no_room = only_now.map(|lesson| lesson.id).collect();
        let asking = Asking {
            session_id,
            context_id,
            lessons: now,
            no_room: &sorted.answers.no_room,
        };
        let answered = ask(decider, context, &asking).await;
        let open = now.iter().filter(|lesson| !answered.has(lesson.id));
        later.extend(open.chain(rest).filter(|lesson| !lesson.situational));
        sorted.answers.add(answered);
    }
    if !later.is_empty() {
        background::schedule(decider, context, context_id, &later);
    }
    sorted.answers
}

async fn known_session(decider: &Decider, session: &str) -> Option<i64> {
    match session_db_id(decider, session) {
        Some(id) => Some(id),
        None => decider
            .persist()
            .resolve_session_db_id(session)
            .await
            .ok()
            .flatten(),
    }
}

async fn acts_on(decider: &Decider, session_id: Option<i64>) -> bool {
    match session_id {
        Some(id) => {
            actors::calls::decide_current(decider.persist(), &POLICY, id).await == Decision::Act
        }
        None => false,
    }
}

fn in_order(lessons: &[Candidate<'_>], kept: &[i64]) -> Vec<i64> {
    lessons
        .iter()
        .map(|lesson| lesson.id)
        .filter(|id| kept.contains(id))
        .collect()
}
