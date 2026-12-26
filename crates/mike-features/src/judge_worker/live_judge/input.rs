use super::*;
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
    let Some(llm) = attribute_turn(judge.persist, judge.llm, &reservation, turn).await else {
        return Ok(Completion::Wait("policy", 300));
    };
    let result = if let Some(decider) = judge.jev.as_ref()
        && let Some(judged) = super::super::jev_turn::judge_v2(
            decider,
            judge.local.as_ref(),
            &llm,
            &judge.bundle.cfg,
            &ctx,
            judge.threshold,
        )
        .await
    {
        Ok(judged)
    } else if waits_for_our_model(judge, &ctx) {
        Err(JudgeOutcome::Refused)
    } else {
        judge_turn_v2(&llm, &judge.bundle.cfg, &ctx).await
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
