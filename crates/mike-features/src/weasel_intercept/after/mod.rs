pub mod compose;
pub mod features;
pub mod questions;

#[cfg(test)]
mod policy_tests;
#[cfg(test)]
mod tests;

use serde_json::json;

pub use compose::{Verdict, WEASEL_AT, compose, state};
pub use questions::{POINT, QUESTION_SET};

pub const POLICY: Policy = Policy::new(POINT, PEOPLE_AND_SEATS);

use crate::llm::decisions::env::DecisionEnv;
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::ItemEffect;
use crate::point_evidence::numbers::with_numbers;
use crate::session_state::actors::{PEOPLE_AND_SEATS, Policy};
use crate::store::models::RequestId;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::proxy_repo::ProxyPersist as _;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cut {
    pub request_id: i64,
    pub session_id: Option<i64>,
    pub word: String,
    pub text: String,
    pub word_start: usize,
}

impl Cut {
    fn sentence(&self) -> &str {
        let end = self.word_start + self.word.len();
        crate::analysis::phrase_point::state::sentence_around(&self.text, (self.word_start, end))
    }
}

async fn remember(persist: &PersistHandle, cut: &Cut) {
    let stored = persist
        .proxy()
        .store_response_cut(cut.request_id, &cut.word, cut.word_start, cut.sentence())
        .await;
    if let Err(error) = stored {
        tracing::warn!(%error, request_id = cut.request_id, "a cut could not be stored");
    }
}

async fn remember_judgement(persist: &PersistHandle, cut: &Cut, verdict: Verdict) {
    let stored = persist
        .proxy()
        .judge_response_cut(cut.request_id, verdict.weasel, verdict.probability)
        .await;
    if let Err(error) = stored {
        tracing::warn!(%error, request_id = cut.request_id, "a judged cut could not be stored");
    }
}

pub async fn ask(env: &DecisionEnv, cut: &Cut) -> Option<Verdict> {
    let decider = env.decider(POINT)?.with_policy(&POLICY);
    let facts = state(&cut.word, &cut.text);
    let numbers = features::of(&facts);
    let asked = decider
        .ask(
            QUESTION_SET,
            with_numbers(
                facts,
                [(questions::USED_AS_WEASEL.to_owned(), numbers)].into(),
            ),
            questions::questions(),
            DecisionSubject {
                session_id: cut.session_id,
                request_id: Some(cut.request_id),
                ..DecisionSubject::default()
            },
            json!({ "weasel_at": WEASEL_AT }),
        )
        .await;
    let verdict = compose(&asked);
    let recorded = verdict.filter(|_| decider.applies());
    let score = verdict.map_or(0.0, |v| v.score());
    let applied = if recorded.is_some() {
        "labelled"
    } else {
        "none"
    };
    let effects: Vec<ItemEffect> = recorded
        .iter()
        .map(|verdict| ItemEffect {
            effective: Some(json!(verdict.weasel)),
            destination: Some(format!("cut:{}", cut.request_id)),
            ..ItemEffect::new(
                questions::USED_AS_WEASEL.to_owned(),
                "cut_review",
                if verdict.weasel {
                    "stands"
                } else {
                    "review_first"
                },
            )
        })
        .collect();
    decider
        .mark_items(
            &asked,
            asked.composed(json!({ "score": score, "word": cut.word })),
            applied,
            &effects,
        )
        .await;
    if let Some(verdict) = recorded {
        remember_judgement(decider.persist(), cut, verdict).await;
    }
    verdict
}

pub struct CutReply<'a> {
    pub request_id: RequestId,
    pub session_id: Option<i64>,
    pub word: &'a str,
    pub text: &'a str,
    pub word_start: usize,
}

pub fn spawn_review(
    persist: Option<PersistHandle>,
    env: Option<DecisionEnv>,
    tracker: &tokio_util::task::TaskTracker,
    reply: &CutReply<'_>,
) {
    let Some(persist) = persist else {
        return;
    };
    let Ok(raw_id) = i64::try_from(reply.request_id.as_u64()) else {
        return;
    };
    let cut = Cut {
        request_id: raw_id,
        session_id: reply.session_id,
        word: reply.word.to_owned(),
        text: reply.text.to_owned(),
        word_start: reply.word_start,
    };
    crate::observability::spans::spawn_tracked(tracker, async move {
        remember(&persist, &cut).await;
        if let Some(env) = env {
            ask(&env, &cut).await;
        }
    });
}
