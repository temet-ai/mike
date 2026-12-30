use std::collections::HashSet;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::Semaphore;

use super::decided;
use super::let_through::Share;
use super::{Asking, Candidate, Context, POLICY, ask, known_session, sort_decided};
use crate::lesson_delivery::prompt_context::PromptContext;
use crate::llm::decisions::asked_for;
use crate::llm::decisions::point::Decider;
use crate::session_state::actors;

const MAX_PENDING: usize = 32;
const MODEL_LOADS_WITHIN: Duration = Duration::from_secs(30);
static ONE_AT_A_TIME: Semaphore = Semaphore::const_new(1);
#[cfg(test)]
static FINISHED: tokio::sync::Notify = tokio::sync::Notify::const_new();

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum About {
    Lessons,
    Topics,
}

type Key = (String, i64, About);

static PENDING: LazyLock<Mutex<HashSet<Key>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

struct Pending(Key);

impl Drop for Pending {
    fn drop(&mut self) {
        PENDING
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.0);
        #[cfg(test)]
        FINISHED.notify_waiters();
    }
}

struct OwnedLesson {
    id: i64,
    kind: String,
    text: String,
    situational: bool,
    topic_line: bool,
}

impl From<&Candidate<'_>> for OwnedLesson {
    fn from(lesson: &Candidate<'_>) -> Self {
        Self {
            id: lesson.id,
            kind: lesson.kind.to_owned(),
            text: lesson.text.to_owned(),
            situational: lesson.situational,
            topic_line: lesson.topic_line,
        }
    }
}

impl OwnedLesson {
    fn candidate(&self) -> Candidate<'_> {
        Candidate {
            id: self.id,
            kind: &self.kind,
            text: &self.text,
            situational: self.situational,
            topic_line: self.topic_line,
        }
    }
}

struct Later {
    pending: Pending,
    decider: Decider,
    text: String,
    earlier: PromptContext,
    let_through: Share,
    lessons: Vec<OwnedLesson>,
}

impl Later {
    fn context(&self) -> Context<'_> {
        Context {
            session: &self.pending.0.0,
            text: &self.text,
            earlier: self.earlier.clone(),
            defer: false,
            situations: true,
            let_through: self.let_through,
        }
    }

    async fn still_wanted(&self, session_id: i64) -> bool {
        let (session, context_id, _) = &self.pending.0;
        actors::calls::decide_current(self.decider.persist(), &POLICY, session_id)
            .await
            .acts()
            && decided::context_of(session) == *context_id
    }

    async fn ask(&self) {
        let (session, context_id, _) = &self.pending.0;
        let Some(session_id) = known_session(&self.decider, session).await else {
            return;
        };
        let context = self.context();
        let candidates: Vec<_> = self.lessons.iter().map(OwnedLesson::candidate).collect();
        if !self.still_wanted(session_id).await {
            return;
        }
        let fresh = sort_decided(&context, *context_id, &candidates).fresh;
        if fresh.is_empty() {
            return;
        }
        let loaded = asking_about(session_id, *context_id, &fresh)
            .wait_until_loaded(&self.decider, &context, MODEL_LOADS_WITHIN)
            .await;
        if !loaded {
            tracing::debug!(session_id = %session, "lesson retry could not confirm model readiness");
        }
        self.ask_in_turn(session_id, &context, &candidates).await;
    }

    async fn ask_in_turn(
        &self,
        session_id: i64,
        context: &Context<'_>,
        candidates: &[Candidate<'_>],
    ) {
        let Ok(_turn) = ONE_AT_A_TIME.acquire().await else {
            return;
        };
        if !self.still_wanted(session_id).await {
            return;
        }
        let context_id = self.pending.0.1;
        let fresh = sort_decided(context, context_id, candidates).fresh;
        if !fresh.is_empty() {
            let asking = asking_about(session_id, context_id, &fresh);
            ask(&self.decider, context, &asking).await;
        }
    }
}

fn asking_about<'a, 'b>(
    session_id: i64,
    context_id: i64,
    lessons: &'a [Candidate<'b>],
) -> Asking<'a, 'b> {
    Asking {
        session_id: Some(session_id),
        context_id,
        lessons,
        no_room: &[],
    }
}

pub(super) fn schedule(
    decider: &Decider,
    context: &Context<'_>,
    context_id: i64,
    lessons: &[Candidate<'_>],
) {
    let about = if lessons.iter().all(|lesson| lesson.topic_line) {
        About::Topics
    } else {
        About::Lessons
    };
    let key = (context.session.to_owned(), context_id, about);
    {
        let mut pending = PENDING.lock().unwrap_or_else(PoisonError::into_inner);
        if pending.len() >= MAX_PENDING || !pending.insert(key.clone()) {
            return;
        }
    }
    let later = Later {
        pending: Pending(key),
        decider: decider.clone().soon(),
        text: context.text.to_owned(),
        earlier: context.earlier.clone(),
        let_through: context.let_through,
        lessons: lessons.iter().map(OwnedLesson::from).collect(),
    };
    let asked_for = asked_for::now();
    tokio::spawn(async move { asked_for::within(asked_for, later.ask()).await });
}

#[cfg(test)]
#[path = "background_tests.rs"]
mod background_tests;

#[cfg(test)]
pub async fn wait_for(session: &str, context: i64) {
    loop {
        let notified = FINISHED.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if !PENDING
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .any(|(pending, at, _)| pending == session && *at == context)
        {
            return;
        }
        notified.await;
    }
}
