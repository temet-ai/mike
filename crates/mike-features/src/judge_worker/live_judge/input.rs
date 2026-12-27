use super::fresh::{
    has_something_to_judge, is_left_unread, read_by_our_model, waits_for_our_model,
};
use super::*;
use crate::judge_worker::held_to_receipts::judge_by_reading;
use crate::judge_worker::turn_sweep::attribute_turn;
use crate::judge_worker::v2_judge::context_from_row;
use crate::store::persistence::operator_turns::eligibility::NOTHING_TO_JUDGE;

const TOO_LONG: &str = "too_long";

pub(crate) async fn process_input(
    judge: &LiveJudge<'_>,
    turn: i64,
) -> Result<
    crate::store::persistence::scoped_work::inputs::Completion,
    crate::store::persistence::PersistError,
> {
    use crate::store::persistence::scoped_work::inputs::Completion;
    let Ok(reservation) = reserve_claim_batch(judge.llm, false, 1) else {
        return Ok(Completion::Wait("budget", 60));
    };
    let Some(row) = judge
        .persist
        .eval()
        .eligible_judge_turn_context(judge.bundle.id, turn)
        .await?
    else {
        return Ok(Completion::Empty);
    };
    let Some(ctx) = context_from_row(&row) else {
        return Ok(Completion::Skip);
    };
    if !has_something_to_judge(&ctx) {
        mark_unjudged(judge, turn, NOTHING_TO_JUDGE).await;
        return Ok(Completion::Skip);
    }
    let Some(llm) = attribute_turn(judge.persist, judge.llm, &reservation, turn).await else {
        return Ok(Completion::Wait("policy", 300));
    };
    let result = match read_by_our_model(judge, Some(&llm), &ctx).await {
        Ok(judged) => Ok(judged),
        Err(why) if waits_for_our_model(judge) => {
            if is_left_unread(turn, why) {
                return Ok(Completion::Ended(TOO_LONG));
            }
            Err(JudgeOutcome::Refused)
        }
        Err(_) => judge_by_reading(judge.persist, &llm, &judge.bundle.cfg, &ctx).await,
    };
    match result {
        Ok(judged) => {
            let insert = judged.to_insert(
                &judge.bundle.cfg,
                V2InsertTarget {
                    mode: VerdictMode::Live,
                    bundle_id: Some(judge.bundle.id),
                },
            );
            let (id, _) = judge
                .persist
                .eval()
                .insert_live_verdict_and_promote(insert, &judge.params(ProjectionMode::Apply))
                .await?;
            if let (Some(decider), Some(jev)) = (judge.jev.as_ref(), judged.jev.as_ref()) {
                crate::analysis::judge::jev::mark_stored(decider, jev, judge.threshold).await;
            }
            Ok(Completion::Accepted("verdict", id))
        }
        Err(JudgeOutcome::Failed(failure)) => {
            mark_failed(judge, turn, failure).await;
            Ok(if matches!(failure, JudgeFailure::Permanent) {
                Completion::Skip
            } else {
                Completion::Failure("judge_failed")
            })
        }
        Err(_) => Ok(Completion::Wait("admission", 60)),
    }
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
