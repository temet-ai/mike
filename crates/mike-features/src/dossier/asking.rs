use std::future::Future;

use serde::Serialize;

use crate::llm::decisions::point::{Asked, SKIPPED_PREFIX};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Asking {
    #[default]
    NotAsked,
    Answered,
    Nobody,
}

impl Asking {
    pub fn of(asked: &Asked) -> Self {
        let left_alone = asked
            .error
            .as_deref()
            .is_some_and(|error| error.starts_with(SKIPPED_PREFIX));
        if left_alone {
            Self::NotAsked
        } else if asked.next_would_fail() {
            Self::Nobody
        } else {
            Self::Answered
        }
    }
}

pub trait Questions: Sync {
    type Item: Sync;

    const GROUP: usize;
    const MAX_CALLS: usize;

    fn stored(&self, group: &[&Self::Item]) -> impl Future<Output = Vec<usize>> + Send;

    fn ask(&self, group: &[&Self::Item]) -> impl Future<Output = Asked> + Send;
}

async fn without_a_stored_answer<'a, Q: Questions>(
    questions: &Q,
    group: &[&'a Q::Item],
) -> Vec<&'a Q::Item> {
    let stored = questions.stored(group).await;
    group
        .iter()
        .enumerate()
        .filter(|(index, _)| !stored.contains(index))
        .map(|(_, item)| *item)
        .collect()
}

fn unreadable(asked: &Asked) -> bool {
    asked.error.is_some() && asked.this_item_only
}

async fn ask_each<Q: Questions>(questions: &Q, group: &[&Q::Item]) -> Asking {
    let mut asking = Asking::NotAsked;
    for item in group {
        let one = without_a_stored_answer(questions, std::slice::from_ref(item)).await;
        if one.is_empty() {
            continue;
        }
        asking = asking.max(Asking::of(&questions.ask(&one).await));
        if asking == Asking::Nobody {
            break;
        }
    }
    asking
}

pub async fn ask_open<Q: Questions>(questions: &Q, items: &[&Q::Item]) -> Asking {
    let mut asking = Asking::NotAsked;
    let mut calls = 0;
    for group in items.chunks(Q::GROUP) {
        let open = without_a_stored_answer(questions, group).await;
        if open.is_empty() {
            continue;
        }
        if calls == Q::MAX_CALLS {
            break;
        }
        calls += 1;
        let asked = questions.ask(&open).await;
        asking = asking.max(Asking::of(&asked));
        if unreadable(&asked) && open.len() > 1 {
            asking = asking.max(ask_each(questions, &open).await);
        }
        if asking == Asking::Nobody {
            break;
        }
    }
    asking
}
