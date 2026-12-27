use super::{LiveJudge, mark_unjudged};
use crate::analysis::judge::JudgeOutcome;
use crate::analysis::judge::evidence::NOT_READ;
use crate::analysis::judge::input_v2::JudgeTurnContext;
use crate::analysis::judge::jev::{Unjudged, askable};
use crate::judge_worker::held_to_receipts::judge_by_reading;
use crate::judge_worker::jev_turn::{facts_of, judge_v2};
use crate::judge_worker::turn_sweep::attribute_turn_under;
use crate::judge_worker::v2_judge::{V2Judged, context_from_row};
use crate::llm::OpenRouterClient;
use crate::llm::decisions::point::Decider;
use crate::llm::limiter::Reservation;
use crate::logged::ok_or_warn;
use crate::store::persistence::eval_repo::EvalPersist as _;
use crate::store::persistence::operator_turns::eligibility::NOTHING_TO_JUDGE;

pub(super) async fn judge_fresh(
    judge: &LiveJudge<'_>,
    reservation: &Reservation,
    turn_id: i64,
) -> Option<Result<V2Judged, JudgeOutcome>> {
    let (eval, bundle_id) = (judge.persist.eval(), judge.bundle.id);
    let row = if judge.reach.is_live() {
        eval.eligible_judge_turn_context(bundle_id, turn_id).await
    } else {
        eval.older_judge_turn_context(bundle_id, turn_id).await
    };
    let ctx = context_from_row(&ok_or_warn(row, "live_judge.refresh_context")??)?;
    if !has_something_to_judge(&ctx) {
        mark_unjudged(judge, turn_id, NOTHING_TO_JUDGE).await;
        return None;
    }
    let (policy, persist) = (judge.reach.policy(), judge.persist);
    let turn_llm = attribute_turn_under(policy, persist, judge.llm, reservation, turn_id).await?;
    let second = judge.reach.may_ask_another_model().then_some(&turn_llm);
    match read_by_our_model(judge, second, &ctx).await {
        Ok(judged) => Some(Ok(judged)),
        Err(why) if waits_for_our_model(judge) => {
            (!is_left_unread(turn_id, why)).then_some(Err(JudgeOutcome::Refused))
        }
        Err(_) => Some(judge_by_reading(persist, second?, &judge.bundle.cfg, &ctx).await),
    }
}

pub(super) async fn read_by_our_model(
    judge: &LiveJudge<'_>,
    second: Option<&OpenRouterClient>,
    ctx: &JudgeTurnContext,
) -> Result<V2Judged, Unjudged> {
    let decider = judge.jev.as_ref().ok_or(Unjudged::NoAnswer)?;
    judge_v2(
        decider,
        judge.local.as_ref(),
        second,
        &judge.bundle.cfg,
        ctx,
        judge.threshold,
    )
    .await
}

pub(super) fn is_left_unread(turn_id: i64, why: Unjudged) -> bool {
    let never_fits = why == Unjudged::NeverFits;
    if never_fits {
        tracing::warn!(
            turn_id,
            "live judge: the turn is longer than our model reads; it is asked again when its facts change"
        );
    }
    never_fits
}

pub(super) fn has_something_to_judge(ctx: &JudgeTurnContext) -> bool {
    askable(&facts_of(ctx, &NOT_READ))
}

pub(super) fn waits_for_our_model(judge: &LiveJudge<'_>) -> bool {
    judge.jev.as_ref().is_some_and(Decider::applies)
}
