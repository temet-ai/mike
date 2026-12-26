use std::collections::HashSet;
use std::sync::{LazyLock, Mutex, PoisonError};

use super::decided;
use super::{Asking, Candidate, Context, POLICY, ask, known_session, sort_decided};
use crate::llm::decisions::asked_for;
use crate::llm::decisions::point::Decider;
use crate::session_state::actors;

const MAX_PENDING: usize = 32;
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
    let pending = Pending(key);
    let decider = decider.clone();
    let asked_for = asked_for::now();
    let text = context.text.to_owned();
    let earlier = context.earlier.clone();
    let let_through = context.let_through;
    let lessons: Vec<_> = lessons.iter().map(OwnedLesson::from).collect();
    tokio::spawn(async move {
        let session = &pending.0.0;
        let Some(id) = known_session(&decider, session).await else {
            return;
        };
        if !actors::calls::decide_current(decider.persist(), &POLICY, id)
            .await
            .acts()
            || decided::context_of(session) != context_id
        {
            return;
        }
        let candidates: Vec<_> = lessons.iter().map(OwnedLesson::candidate).collect();
        let context = Context {
            session,
            text: &text,
            earlier,
            defer: false,
            situations: true,
            let_through,
        };
        let fresh = sort_decided(&context, context_id, &candidates).fresh;
        if fresh.is_empty() {
            return;
        }
        let asking = Asking {
            session_id: Some(id),
            context_id,
            lessons: &fresh,
            no_room: &[],
        };
        asked_for::within(asked_for, ask(&decider, &context, &asking)).await;
    });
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
