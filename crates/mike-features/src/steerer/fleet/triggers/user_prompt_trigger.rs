use crate::session_state::actors::calls;
use tracing::debug;

use super::super::ask_ledger::{append_ask_ledger_entry_for_turn, reauthor_intake_criteria};
use super::super::context::{EvalTarget, FleetCtx};
use super::super::interjection::{self, Interjection};
use crate::steerer::correction_classifier;
use crate::steerer::verifier::operator_ask;
use crate::store::persistence::PersistError;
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
        correction_classifier::POINT,
    )
    .map(|decider| decider.with_policy(&correction_classifier::POLICY))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Recorded {
    LeftOut,
    Prompt,
    Interjection,
}

pub(crate) async fn record_prompt(
    ctx: &FleetCtx,
    target: &EvalTarget,
    session_uuid: uuid::Uuid,
    session_id: i64,
    stripped_user_text: &str,
) -> Result<Recorded, PersistError> {
    let Some(ph) = ctx.persist.as_ref() else {
        return Ok(Recorded::LeftOut);
    };
    if !typed_by_a_person(target.raw_id, &target.session_id, stripped_user_text) {
        return Ok(Recorded::LeftOut);
    }
    let raw_id = i64::try_from(target.raw_id).unwrap_or(i64::MAX);
    let interjection = interjection_of(ph, session_id, raw_id, stripped_user_text).await?;
    let acts = correction_classifier::acts(Some(ph), Some(session_id));
    let decider = acts.then(|| correction_decider(ctx, ph)).flatten();
    let mut recorded = Recorded::LeftOut;
    if acts {
        let refined_by = decider.as_ref().filter(|_| interjection.is_none());
        append_ask_ledger_entry_for_turn(ph, session_uuid, raw_id, stripped_user_text, refined_by)
            .await;
        recorded = Recorded::Prompt;
    }
    if let Some(interjection) = &interjection {
        record_interjection(ph, interjection, raw_id, decider.as_ref()).await?;
        recorded = Recorded::Interjection;
    }
    if acts {
        reauthor_intake_criteria(ctx, ph, session_uuid).await;
    }
    Ok(recorded)
}

async fn record_interjection(
    ph: &crate::store::persistence::PersistHandle,
    interjection: &Interjection,
    request_id: i64,
    decider: Option<&crate::llm::decisions::point::Decider>,
) -> Result<(), PersistError> {
    let reading = interjection::record(ph, interjection, decider).await?;
    if let Some(classified) = &reading.ask {
        correction_classifier::store(ph, request_id, classified).await;
    }
    debug!(
        request_id,
        reason = "interjection_turn",
        "steerer fleet: interjection recorded; no user_prompt steerer runs"
    );
    Ok(())
}

async fn interjection_of(
    ph: &crate::store::persistence::PersistHandle,
    session_id: i64,
    request_id: i64,
    text: &str,
) -> Result<Option<Interjection>, PersistError> {
    let known = calls::cached(session_id).filter(|view| view.launcher.is_some());
    let view = match known {
        Some(view) => Some(view),
        None => calls::current_view(ph, session_id).await,
    };
    let Some(view) = view else {
        return Ok(None);
    };
    interjection::of_request(
        ph,
        (session_id, request_id),
        (view.launcher, view.launched_for.as_ref()),
        text,
    )
    .await
}

pub(crate) fn typed_by_a_person(raw_id: u64, session_id: &str, text: &str) -> bool {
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
