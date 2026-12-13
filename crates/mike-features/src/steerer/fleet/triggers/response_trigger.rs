use tracing::warn;

use super::super::context::{EvalTarget, FleetCtx};
use crate::steerer::gate::strip_harness_scaffold;

fn log_operator_ask_lookup_failed(
    target: &EvalTarget,
    e: &crate::store::persistence::PersistError,
) {
    warn!(
        request_id = target.raw_id,
        session_id = %target.session_id,
        error = %e,
        "steerer fleet: operator-turn ask lookup failed — judge sees no ask"
    );
}

pub async fn resolve_operator_ask_with<F, Fut>(
    human_prompt: &str,
    open_turn_prompt: F,
) -> Result<String, crate::store::persistence::PersistError>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<
            Output = Result<Option<String>, crate::store::persistence::PersistError>,
        >,
{
    if !human_prompt.is_empty() {
        return Ok(strip_harness_scaffold(human_prompt));
    }
    Ok(open_turn_prompt().await?.unwrap_or_default())
}

pub(crate) async fn resolve_operator_ask(
    ctx: &FleetCtx,
    session_uuid: uuid::Uuid,
    human_prompt: &str,
    target: &EvalTarget,
) -> String {
    let Some(ph) = ctx.persist.as_ref() else {
        return if human_prompt.is_empty() {
            String::new()
        } else {
            strip_harness_scaffold(human_prompt)
        };
    };
    match resolve_operator_ask_with(human_prompt, || ph.get_open_turn_prompt(session_uuid)).await {
        Ok(ask) => ask,
        Err(e) => {
            log_operator_ask_lookup_failed(target, &e);
            String::new()
        }
    }
}
