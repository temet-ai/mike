use crate::session_state::actors::calls;
use tracing::debug;

use super::super::ask_ledger::{append_ask_ledger_entry_for_turn, reauthor_intake_criteria};
use super::super::context::{EvalTarget, FleetCtx};
use crate::steerer::verifier::operator_ask;
use crate::wire::genuine::is_genuine_text;
use crate::wire::machine_text::{self, MachineTextKind};

fn log_machine_authored_user_prompt(raw_id: u64, session_id: &str, kind: MachineTextKind) {
    debug!(
        request_id = raw_id,
        session_id,
        ?kind,
        "steerer fleet: machine-authored user prompt — skipping evaluation"
    );
}

fn correction_decider(
    ctx: &FleetCtx,
    ph: &crate::store::persistence::PersistHandle,
) -> Option<crate::llm::decisions::point::Decider> {
    let keyed = crate::llm::key::keyed_client(&ctx.llm, &ctx.key_slot)?;
    crate::llm::decisions::point::Decider::for_point(
        &keyed,
        ph,
        ctx.toggles.toggles().decisions,
        &ctx.settings.settings(),
        crate::steerer::correction_classifier::POINT,
    )
    .map(|decider| decider.with_policy(&crate::steerer::correction_classifier::POLICY))
}

pub(crate) async fn record_prompt(
    ctx: &FleetCtx,
    target: &EvalTarget,
    session_uuid: uuid::Uuid,
    session_id: i64,
    stripped_user_text: &str,
) -> bool {
    let Some(ph) = ctx.persist.as_ref() else {
        return false;
    };
    if !typed_by_a_person(target.raw_id, &target.session_id, stripped_user_text) {
        return false;
    }
    if calls::cached(session_id).is_none() {
        calls::current_view(ph, session_id).await;
    }
    if !crate::steerer::correction_classifier::acts(Some(ph), Some(session_id)) {
        return false;
    }
    let raw_id = i64::try_from(target.raw_id).unwrap_or(i64::MAX);
    let decider = correction_decider(ctx, ph);
    append_ask_ledger_entry_for_turn(
        ph,
        session_uuid,
        raw_id,
        stripped_user_text,
        decider.as_ref(),
    )
    .await;
    reauthor_intake_criteria(ctx, ph, session_uuid).await;
    true
}

fn typed_by_a_person(raw_id: u64, session_id: &str, text: &str) -> bool {
    if let Some(kind) = machine_text::classify(text) {
        log_machine_authored_user_prompt(raw_id, session_id, kind);
        return false;
    }
    if !is_genuine_text(text) || operator_ask(text).is_none() {
        debug!(
            request_id = raw_id,
            session_id, "steerer fleet: non-genuine user prompt — skipping evaluation"
        );
        return false;
    }
    true
}
