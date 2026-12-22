pub mod captured;
pub mod compose;
pub mod prior;
pub mod questions;
pub mod signals;
pub mod state;

#[cfg(test)]
mod prior_tests;
#[cfg(test)]
mod signals_tests;
#[cfg(test)]
mod tests;

use serde_json::json;

pub use captured::{Captured, prior_with, signals_with};
pub use compose::{APPLY_AT, Origin, Verdict, compose};
pub use prior::{Prior, prior_context};
pub use questions::{POINT, QUESTION_SET};
pub use signals::{Signals, current_text, signals};
pub use state::Unmatched;

use crate::llm::decisions::env::DecisionEnv;
use crate::llm::decisions::record::DecisionSubject;
use crate::store::persistence::PersistHandle;

async fn write(persist: &PersistHandle, request_id: i64, verdict: &Verdict) -> bool {
    match persist
        .apply_prompt_origin(
            request_id,
            verdict.origin.kind_code(),
            verdict.clears_repeat_key(),
        )
        .await
    {
        Ok(rows) => rows > 0,
        Err(error) => {
            tracing::warn!(%error, request_id, "text origin: stored classification update failed");
            false
        }
    }
}

pub static POLICY: crate::session_state::actors::Policy =
    crate::session_state::actors::Policy::new(POINT, crate::session_state::actors::PEOPLE)
        .skipping_ended();

async fn admitted_input(persist: &PersistHandle, input: &Unmatched) -> Option<Unmatched> {
    use crate::session_state::KindRule;
    use crate::session_state::actors::{self, Inputs};

    let view = actors::calls::current_view(persist, input.session_db_id).await?;
    let decision = actors::decide(
        &view,
        &POLICY,
        Inputs::with_cap(actors::cap()),
        chrono::Utc::now(),
    );
    if let Some(reason) = decision.skip() {
        tracing::debug!(
            session_id = view.session_id,
            reason = reason.as_str(),
            "text origin: left alone"
        );
        return None;
    }
    if view.kind_ranked_above(KindRule::EntrypointCli.rank()) {
        return None;
    }
    let mut input = input.clone();
    input.signals.kind = view.kind;
    input.signals.launcher = view.launcher;
    input.signals.launched_for = *view.launched_for;
    Some(input)
}

pub async fn classify(env: &DecisionEnv, input: &Unmatched) -> Option<Verdict> {
    let decider = env.decider(POINT)?;
    let input = &admitted_input(env.persist(), input).await?;
    let asked = decider
        .ask(
            QUESTION_SET,
            state::state(input),
            questions::questions(),
            DecisionSubject {
                session_id: Some(input.session_db_id),
                request_id: Some(input.request_id),
                ..DecisionSubject::default()
            },
            json!({ "apply_at": APPLY_AT }),
        )
        .await;
    let verdict = compose(&asked);
    let changed = match verdict
        .as_ref()
        .filter(|v| v.applies() && decider.applies())
    {
        Some(v) => write(env.persist(), input.request_id, v).await,
        None => false,
    };
    let composed = json!({
        "score": verdict.map_or(0.0, |v| v.probability),
        "origin": verdict.map(|v| v.origin.key()),
        "author_guess": input.author,
        "sent_by_subagent": input.has_agent_id,
    });
    let applied = if changed { "chosen" } else { "none" };
    decider
        .mark(&asked, asked.composed(composed), applied)
        .await;
    verdict
}

#[cfg(test)]
mod admission_tests;
