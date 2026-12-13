use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::steerer_repo::SteererPersist as _;
pub mod response_trigger;
#[cfg(test)]
mod tests;
pub mod user_prompt_trigger;
#[cfg(test)]
pub mod user_prompt_trigger_tests;

use std::collections::HashMap;

use tracing::{debug, warn};

use super::context::{EvalTarget, FleetCtx, SteererSelection};
use crate::steerer::anchor::Anchor;
use crate::steerer::registry::{Steerer, SteererRegistry};
use crate::store::persistence::steering::EnrolmentRow;

pub(super) fn is_work_lane(turn_origin: &str) -> bool {
    matches!(turn_origin, "primary" | "primary_first")
}

pub(crate) fn response_trigger_gate(
    trigger_point: &str,
    stop_reason: Option<&str>,
    text_non_empty: bool,
) -> bool {
    match trigger_point {
        "" | "response" => true,
        "turn_end" => stop_reason == Some("end_turn") && text_non_empty,
        _ => false,
    }
}

fn log_anchor_lookup_failed(target: &EvalTarget, e: &crate::store::persistence::PersistError) {
    warn!(
        request_id = target.raw_id,
        session_id = %target.session_id,
        error = %e,
        "steerer fleet: anchor lookup failed — anchor unavailable"
    );
}

pub async fn fetch_anchor(
    ctx: &FleetCtx,
    session_uuid: uuid::Uuid,
    target: &EvalTarget,
) -> Option<Anchor> {
    let ph = ctx.persist.as_ref()?;
    match ph.launch().get_session_goal(session_uuid).await {
        Ok(Some(sg)) => Some(Anchor {
            state_of_play: sg.goal,
            next: sg.next_steps,
        }),
        Ok(None) => None,
        Err(e) => {
            log_anchor_lookup_failed(target, &e);
            None
        }
    }
}

fn log_no_persistence_forces_skip(target: &EvalTarget, trigger: &str) {
    debug!(
        request_id = target.raw_id,
        session_id = %target.session_id,
        trigger,
        "steerer fleet: no persistence — enrolment gate forces skip"
    );
}

fn log_enrolment_lookup_failed(
    target: &EvalTarget,
    trigger: &str,
    e: &crate::store::persistence::PersistError,
) {
    warn!(
        request_id = target.raw_id,
        session_id = %target.session_id,
        trigger,
        error = %e,
        "steerer fleet: enrolment lookup failed — skipping"
    );
}

pub async fn resolve_trigger_steerers<'r>(
    ctx: &FleetCtx,
    registry: &'r SteererRegistry,
    session_uuid: uuid::Uuid,
    target: &EvalTarget,
    trigger: &str,
    gate: impl Fn(&Steerer) -> bool,
) -> Option<SteererSelection<'r>> {
    if ctx.config.force_fire {
        let steerers = registry.enabled().filter(|s| gate(s)).collect();
        return Some(SteererSelection {
            steerers,
            enrolment_by_steerer_id: None,
        });
    }
    let Some(ph) = ctx.persist.as_ref() else {
        log_no_persistence_forces_skip(target, trigger);
        return None;
    };
    let enrolments = match ph
        .steerer()
        .list_active_enrolments_for_session(session_uuid)
        .await
    {
        Ok(rows) => rows,
        Err(e) => {
            log_enrolment_lookup_failed(target, trigger, &e);
            return None;
        }
    };
    let enrolled_map: HashMap<i64, EnrolmentRow> =
        enrolments.into_iter().map(|e| (e.steerer_id, e)).collect();
    let steerers = registry
        .enabled()
        .filter(|s| gate(s) && enrolled_map.contains_key(&s.id))
        .collect();
    Some(SteererSelection {
        steerers,
        enrolment_by_steerer_id: Some(enrolled_map),
    })
}
