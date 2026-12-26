pub(crate) mod background;
pub mod compose;
pub mod decided;
pub mod let_through;
pub mod questions;
pub mod rows;
pub mod state;

#[cfg(test)]
#[path = "actor_tests.rs"]
mod actor_tests;
#[cfg(test)]
pub mod rows_tests;
#[cfg(test)]
mod tests;

use serde_json::json;

use crate::lesson_cache::InjectableLesson;
use crate::lesson_delivery::prompt_context::PromptContext;
use crate::lesson_situation::COMES_UP_AT;
use crate::llm::decisions::deferred::Unrecorded;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionSubject;
use crate::session_state::actors::{self, Decision, PEOPLE_SEATS_AND_CODEX, Policy};
use crate::state_store::{REQUEST_PRIME_BUDGET, prime_session};
pub use compose::{FLOOR, Supply, compose};
use decided::{Decided, Remembered};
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
    pub request_id: i64,
    pub text: &'a str,
    pub earlier: PromptContext,
    pub defer: bool,
    pub situations: bool,
    pub let_through: Share,
}

impl<'a> Context<'a> {
    pub fn for_request(
        session: &'a str,
        request_id: crate::store::models::RequestId,
        text: &'a str,
    ) -> Self {
        Self {
            session,
            request_id: i64::try_from(request_id.as_u64()).unwrap_or(0),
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
}

impl Answers {
    fn add(&mut self, later: Self) {
        self.kept.extend(later.kept);
        self.held.extend(later.held);
        self.not_yet.extend(later.not_yet);
    }

    fn has(&self, id: i64) -> bool {
        [&self.kept, &self.held, &self.not_yet]
            .iter()
            .any(|ids| ids.contains(&id))
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Kept {
    pub ids: Vec<i64>,
    pub not_yet: usize,
    pub no_answer: usize,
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
            None => sorted.fresh.push(*lesson),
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
            .filter(|lesson| !lesson.topic_line)
            .filter(|lesson| lesson.situational && !answers.has(lesson.id))
            .count(),
    }
}

async fn answers(decider: &Decider, context: &Context<'_>, lessons: &[Candidate<'_>]) -> Answers {
    let _primed = prime_session(context.session, REQUEST_PRIME_BUDGET).await;
    let session_id = session_db_id(decider, context.session);
    let context_id = decided::context_of(context.session);
    let mut sorted = sort_decided(context, context_id, lessons);
    if sorted.fresh.is_empty() {
        return sorted.answers;
    }
    if context.defer {
        background::schedule(decider, context, context_id, &sorted.fresh);
        return sorted.answers;
    }
    let (topics, lessons): (Vec<_>, Vec<_>) =
        sorted.fresh.iter().partition(|lesson| lesson.topic_line);
    if !lessons.is_empty() {
        let asking = (session_id, context_id);
        let fresh = ask_inline(decider, context, asking, &lessons).await;
        sorted.answers.add(fresh);
    }
    if !topics.is_empty() {
        background::schedule(decider, context, context_id, &topics);
    }
    sorted.answers
}

async fn ask_inline(
    decider: &Decider,
    context: &Context<'_>,
    (session_id, context_id): (Option<i64>, i64),
    lessons: &[Candidate<'_>],
) -> Answers {
    let session_id = match session_id {
        Some(id) => Some(id),
        None => decider
            .persist()
            .resolve_session_db_id(context.session)
            .await
            .ok()
            .flatten(),
    };
    let acts = match session_id {
        Some(id) => {
            actors::calls::decide_current(decider.persist(), &POLICY, id).await == Decision::Act
        }
        None => false,
    };
    if !acts {
        return Answers::default();
    }
    let asking = Asking {
        session_id,
        context_id,
        lessons,
    };
    ask(decider, context, &asking).await
}

fn in_order(lessons: &[Candidate<'_>], kept: &[i64]) -> Vec<i64> {
    lessons
        .iter()
        .map(|lesson| lesson.id)
        .filter(|id| kept.contains(id))
        .collect()
}

struct Asking<'a, 'b> {
    session_id: Option<i64>,
    context_id: i64,
    lessons: &'a [Candidate<'b>],
}

async fn ask(decider: &Decider, context: &Context<'_>, asking: &Asking<'_, '_>) -> Answers {
    let subject = DecisionSubject {
        request_id: Some(context.request_id),
        session_id: asking.session_id,
        ..DecisionSubject::default()
    };
    let (asked, pending) = decider
        .ask_unrecorded(
            QUESTION_SET,
            state::state(context.text, &context.earlier, asking.lessons),
            questions::questions(asking.lessons),
            subject,
            json!({ "floor": FLOOR, "comes_up_at": COMES_UP_AT }),
        )
        .await;
    match compose(&asked, asking.lessons) {
        Some(mut supply) if decider.applies() => {
            let (sent, held) = asking.let_some_through(context, &mut supply);
            asking.remember(context, Decided::Sent, &sent);
            asking.remember(context, Decided::Held, &held);
            asking.remember(context, Decided::NotYet, &supply.not_yet);
            asking.remember(context, Decided::NoAnswer, &supply.no_answer);
            record_later(pending, asked.composed(supply.json()), supply.applied());
            Answers {
                kept: sent,
                held,
                not_yet: supply.not_yet,
            }
        }
        other => {
            let score = other.map_or(0.0, |s| s.score);
            record_later(pending, asked.composed(json!({ "score": score })), "none");
            let (waiting, plain) = asking.without_an_answer(decider.applies());
            asking.remember(context, Decided::NoAnswer, &waiting);
            Answers {
                kept: plain,
                ..Answers::default()
            }
        }
    }
}

impl Asking<'_, '_> {
    fn let_some_through(&self, context: &Context<'_>, supply: &mut Supply) -> (Vec<i64>, Vec<i64>) {
        let share = context.let_through;
        supply.let_through = share.picks((context.session, self.context_id), supply, self.lessons);
        supply.let_through_chance = share.chance();
        let (through, held): (Vec<i64>, Vec<i64>) = supply
            .hold
            .iter()
            .partition(|id| supply.let_through.contains(id));
        let sent = supply.keep.iter().copied().chain(through).collect();
        (sent, held)
    }

    fn without_an_answer(&self, applies: bool) -> (Vec<i64>, Vec<i64>) {
        let (waiting, plain): (Vec<_>, Vec<_>) = self
            .lessons
            .iter()
            .partition(|lesson| lesson.situational || (applies && lesson.topic_line));
        let ids = |lessons: Vec<&Candidate<'_>>| lessons.iter().map(|l| l.id).collect();
        (ids(waiting), ids(plain))
    }

    fn remember(&self, context: &Context<'_>, decision: Decided, ids: &[i64]) {
        let decisions = self
            .lessons
            .iter()
            .filter(|lesson| ids.contains(&lesson.id))
            .map(|lesson| Remembered {
                lesson_id: lesson.remembered_as(),
                decision,
                asked: state::asked_about(context, lesson),
            });
        decided::remember(context.session, self.context_id, decisions);
    }
}

fn record_later(pending: Option<Unrecorded>, composed: serde_json::Value, applied: &'static str) {
    let Some(pending) = pending else {
        return;
    };
    tokio::spawn(async move {
        pending.record(composed, applied).await;
    });
}
