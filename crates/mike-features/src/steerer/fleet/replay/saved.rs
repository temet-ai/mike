use super::as_of::AsOfInputs;
use super::run::ReplaySteerer;
use crate::steerer::checklist_point::Part;
use crate::steerer::fleet::assessment::Assessment;
use crate::steerer::fleet::assessment::conversation::Kept;
use crate::steerer::fleet::assessment::messages::Scene;
use crate::steerer::fleet::input_budget::{VerifierInputBudget, project_newer_asks};
use crate::store::persistence::scoped_work::checkpoints::Checkpoint;
use crate::store::persistence::steerer_repo::SteererPersist as _;
use crate::store::persistence::unread_calls::{JudgedRequest, UnreadWindow};
use crate::store::persistence::{PersistError, PersistHandle};

const THREAD: &str = "SELECT id FROM state.session_work
  WHERE session_id = $1 AND actor_kind = 'fleet_steerer' AND actor_instance = $2
    AND purpose = 'steering' AND to_regclass('state.actor_checkpoints') IS NOT NULL";

async fn saved_before(
    ph: &PersistHandle,
    replay: &ReplaySteerer,
    session_id: i64,
    judged: &JudgedRequest,
) -> Result<Option<Checkpoint>, PersistError> {
    let work: Option<i64> = sqlx::query_scalar(THREAD)
        .bind(session_id)
        .bind(replay.steerer.uuid.to_string())
        .fetch_optional(ph.pool())
        .await?;
    match work {
        Some(work) => ph.checkpoint_as_of(work, judged.completed_at).await,
        None => Ok(None),
    }
}

async fn last_portion(
    ph: &PersistHandle,
    session_id: i64,
    saved: &Checkpoint,
    assessment: &mut Assessment,
    judged: &JudgedRequest,
) -> Result<String, PersistError> {
    let mut read = ph
        .steerer()
        .fetch_read_calls(saved.work_id, assessment.seen_at, saved.version)
        .await?;
    loop {
        let later: Vec<i64> = assessment.later.iter().map(|p| p.call).collect();
        let due = assessment.due_later(judged.id);
        let rows = ph
            .steerer()
            .fetch_unread_calls(&UnreadWindow {
                session_id,
                judged: (judged.id, judged.completed_at),
                from_request: assessment.from_request,
                seen_at: assessment.seen_at,
                read: &read,
                later: &later,
                due: &due,
            })
            .await?;
        let portion = assessment.read(rows, (judged.id, judged.completed_at));
        if !portion.more {
            return Ok(portion.text);
        }
        read.extend(portion.read);
    }
}

pub async fn continue_saved(
    ph: &PersistHandle,
    replay: &ReplaySteerer,
    session_id: i64,
    (request_id, turn_id): (i64, i64),
    (inputs, budget): (&mut AsOfInputs, VerifierInputBudget),
) -> Result<(), PersistError> {
    let judged = ph
        .steerer()
        .fetch_judged_request(request_id, session_id, Some(turn_id))
        .await?;
    let Some(judged) = judged else {
        return Ok(());
    };
    let Some(saved) = saved_before(ph, replay, session_id, &judged).await? else {
        return Ok(());
    };
    let mut assessment = Assessment::saved(&saved)?;
    if !assessment.shows_items() {
        return Ok(());
    }
    inputs.context.assessment = Some(assessment.block());
    inputs.context.session_action_list.clear();
    inputs.context.trajectory_digest =
        last_portion(ph, session_id, &saved, &mut assessment, &judged).await?;
    let kept: Option<Kept> = saved
        .conversation
        .and_then(|kept| serde_json::from_value(kept).ok());
    let asks_through = kept.as_ref().and_then(|kept| kept.asks_through);
    let asks = project_newer_asks(&inputs.context.asks, asks_through, budget);
    let messages = Scene {
        inputs: &inputs.eval_inputs,
        context: &inputs.context,
        session_block: &inputs.session_block,
        part: Part::Last,
    }
    .messages(kept.map_or(0, |kept| kept.version), &asks);
    inputs.user_message = messages.full;
    inputs.continued_message = Some(messages.continued);
    Ok(())
}
