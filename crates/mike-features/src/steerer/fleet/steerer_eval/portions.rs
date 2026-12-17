use tracing::warn;

use super::checklist_seam;
use super::judgement::Abstention;
use super::writer::{Writer, written_verdict};
use super::{EvalWindow, Exit, StepOutcome, WindowState};
use crate::scoped_work::execution;
use crate::steerer::checklist_point::{Part, QUESTION_SET};
use crate::steerer::fleet::assessment::conversation::prompt_hash;
use crate::steerer::fleet::assessment::thread::{Opened, Thread};
use crate::steerer::fleet::judge::apply_evidence_gate;
use crate::steerer::registry::Steerer;
use crate::steerer::verdict::steerer_verdict_schema;
use crate::store::persistence::scoped_work::inputs::Completion;
use crate::store::persistence::{PersistError, PersistHandle};

fn unreadable(steerer: &Steerer, error: &PersistError) -> Abstention {
    warn!(
        steerer_id = steerer.id,
        %error,
        "steerer fleet: the saved assessment could not be read or saved; nothing is judged without it"
    );
    execution::postpone(Completion::Failure("assessment_unreadable"));
    Abstention::AssessmentUnreadable
}

fn stopped(reason: Abstention) -> Exit {
    Exit::not_judged(StepOutcome::StopWindow, reason)
}

pub async fn open(
    window: &EvalWindow<'_>,
    steerer: &Steerer,
    state: &mut WindowState<'_>,
) -> Option<Abstention> {
    if steerer.kind != "verifier" {
        return None;
    }
    let db = window.ctx.persist.as_ref()?;
    let input = execution::current().filter(|i| i.claim.key.actor.kind == "fleet_steerer")?;
    let request = window.target.trigger_request_id?;
    let turn = window.scope().map(|scope| scope.operator_turn_id);
    match Thread::open(db, input, request, turn).await {
        Ok(Opened::Thread(thread)) => {
            state.thread = Some(thread);
            None
        }
        Ok(Opened::Covered) => Some(Abstention::AlreadyAssessed),
        Err(error) => Some(unreadable(steerer, &error)),
    }
}

pub fn rubric(system: &str) -> String {
    format!(
        "{QUESTION_SET}:{}",
        prompt_hash(system, &steerer_verdict_schema())
    )
}

pub async fn read(
    window: &EvalWindow<'_>,
    steerer: &Steerer,
    state: &mut WindowState<'_>,
    writer: &Writer<'_>,
) -> Result<(), Exit> {
    let Some(db) = window.ctx.persist.as_ref() else {
        return Ok(());
    };
    if let (Some(thread), Some(context)) = (&mut state.thread, &state.verifier_context) {
        thread.begin(
            &context.checklist_criteria,
            &context.asks,
            &rubric(writer.system),
        );
    }
    for portion in 0.. {
        let Some(thread) = &mut state.thread else {
            return Ok(());
        };
        if !thread.may_start(portion) {
            execution::postpone(Completion::Wait("more_evidence", 1));
            return Err(stopped(Abstention::MoreEvidence));
        }
        thread
            .read_next(db)
            .await
            .map_err(|error| stopped(unreadable(steerer, &error)))?;
        let more = thread.portion.more;
        show(state);
        if !more {
            break;
        }
        judge_earlier_part(window, steerer, state, writer).await?;
        save(steerer, state, db).await?;
    }
    Ok(())
}

async fn save(
    steerer: &Steerer,
    state: &mut WindowState<'_>,
    db: &PersistHandle,
) -> Result<(), Exit> {
    let Some(thread) = &mut state.thread else {
        return Ok(());
    };
    thread
        .save_portion(db)
        .await
        .map_err(|error| stopped(unreadable(steerer, &error)))
}

fn show(state: &mut WindowState<'_>) {
    let (Some(thread), Some(context)) = (&state.thread, &mut state.verifier_context) else {
        return;
    };
    context.trajectory_digest.clone_from(&thread.portion.text);
    if thread.assessment.version > 0 && thread.assessment.shows_items() {
        context.assessment = Some(thread.assessment.block());
        context.session_action_list.clear();
    }
}

async fn judge_earlier_part(
    window: &EvalWindow<'_>,
    steerer: &Steerer,
    state: &mut WindowState<'_>,
    writer: &Writer<'_>,
) -> Result<(), Exit> {
    let (Some(thread), Some(context)) = (&state.thread, &state.verifier_context) else {
        return Ok(());
    };
    let criteria = &context.checklist_criteria;
    let items_exist = !criteria.is_empty() || thread.assessment.shows_items();
    let asked = thread.assessment.to_ask(criteria);
    if items_exist && asked.is_empty() {
        return Ok(());
    }
    if items_exist && checklist_seam::earlier_part(window, state, &asked).await {
        return Ok(());
    }
    if execution::blocked().is_some() {
        state.outcome.refused = true;
        return Err(stopped(Abstention::GovernorRefused));
    }
    let mut verdict = written_verdict((window, steerer), state, writer, Part::Earlier).await?;
    apply_evidence_gate(&mut verdict);
    writer.fold(state, &verdict, Part::Earlier);
    Ok(())
}

pub fn accept(state: &mut WindowState<'_>) {
    if !crate::steerer::fleet::accepted::active() {
        return;
    }
    if let Some(thread) = &mut state.thread {
        let (version, new) = thread.finish();
        crate::steerer::fleet::accepted::assessment(version, new);
    }
}
