use std::future::Future;

use serde::Serialize;

use crate::llm::decisions::point::{Asked, SKIPPED_PREFIX};
use crate::steerer::prod_point::about_this_call_only;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Asking {
    #[default]
    Unheard,
    Answered,
    Nobody,
}

impl Asking {
    pub fn of(asked: &Asked) -> Self {
        let Some(error) = asked.error.as_deref() else {
            return Self::Answered;
        };
        if error.starts_with(SKIPPED_PREFIX) || about_this_call_only(asked) {
            Self::Unheard
        } else {
            Self::Nobody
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

async fn ask_each<Q: Questions>(questions: &Q, group: &[&Q::Item]) -> Asking {
    let mut asking = Asking::Unheard;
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
    let mut asking = Asking::Unheard;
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
        if open.len() > 1 && about_this_call_only(&asked) {
            asking = asking.max(ask_each(questions, &open).await);
        }
        if asking == Asking::Nobody {
            break;
        }
    }
    asking
}
