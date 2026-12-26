use chrono::{Duration, Utc};
use mike::store::persistence::eval_repo::EvalPersist as _;
use mike::store::persistence::operator_turns::LiveClaim;
use mike::store::persistence::operator_turns::projection::ProjectionMode;
use mike::store::persistence::turn_verdicts::VerdictMode;

use super::promotion_support::{bundle, closed_turn, facts, params, projected, verdict};
use crate::turn_facts::fixture;

#[tokio::test]
async fn changed_followup_is_judged_once_more_and_the_old_verdict_stands_until_then()
-> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let b = bundle(&f).await?;
    let turn = closed_turn(&f, 29_001).await?;
    facts(&f, turn, "genuine", "resolved").await?;
    let mut old = verdict(turn, VerdictMode::Live, b, ("corrected", "partial"), 0.9);
    old.next_genuine_request_id = Some(2);
    let old_id = f.handle.eval().insert_turn_verdict(old).await?;
    let p = params(b, ProjectionMode::Apply);
    f.handle.project_turn_outcomes(&[turn], &p).await?;
    assert_eq!(projected(&f, turn).await?.live_verdict_id, Some(old_id));
    let claim = LiveClaim {
        bundle_id: b,
        since: Utc::now() - Duration::days(7),
        limit: 10,
    };
    assert!(f.handle.claim_live_candidates(claim).await?.is_empty());
    sqlx::query(
        "UPDATE memory.turn_facts SET next_genuine_request_id = 3 WHERE operator_turn_id = $1",
    )
    .bind(turn)
    .execute(f.handle.pool())
    .await?;
    f.handle.reconcile_judge_queue(b).await?;
    assert_eq!(f.handle.claim_live_candidates(claim).await?, [turn]);
    assert_eq!(projected(&f, turn).await?.live_verdict_id, Some(old_id));
    let mut new = verdict(turn, VerdictMode::Live, b, ("accepted", "shipped"), 0.9);
    new.next_genuine_request_id = Some(3);
    f.handle
        .eval()
        .insert_live_verdict_and_promote(new, &p)
        .await?;
    let now = projected(&f, turn).await?;
    assert_ne!(now.live_verdict_id, Some(old_id));
    assert_eq!(now.reaction.as_deref(), Some("accepted"));
    f.handle.reconcile_judge_queue(b).await?;
    assert!(f.handle.claim_live_candidates(claim).await?.is_empty());
    let history: i64 =
        sqlx::query_scalar("SELECT count(*) FROM memory.turn_verdicts WHERE operator_turn_id = $1")
            .bind(turn)
            .fetch_one(f.handle.pool())
            .await?;
    assert_eq!(history, 2);
    f.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn a_verdict_on_an_open_link_counts_only_once_the_link_is_settled() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let b = bundle(&f).await?;
    let turn = closed_turn(&f, 29_051).await?;
    facts(&f, turn, "genuine", "resolved").await?;
    let message: i64 = sqlx::query_scalar(
        "WITH linked AS (
             INSERT INTO memory.reply_links
                 (message_id, session_id, later_turn_id, read_as, is_quoted, open_because, read_at)
             SELECT start_request_id, session_id, id, 'the_later_exchange', false, 'typed_ahead',
                    now()
               FROM memory.operator_turns WHERE id = $1
             RETURNING message_id)
         UPDATE memory.turn_facts f SET next_genuine_request_id = l.message_id
           FROM linked l WHERE f.operator_turn_id = $1
         RETURNING f.next_genuine_request_id",
    )
    .bind(turn)
    .fetch_one(f.handle.pool())
    .await?;
    let mut corrected = verdict(turn, VerdictMode::Live, b, ("corrected", "partial"), 0.9);
    corrected.next_genuine_request_id = Some(message);
    let p = params(b, ProjectionMode::Apply);
    f.handle
        .eval()
        .insert_live_verdict_and_promote(corrected, &p)
        .await?;
    let held = projected(&f, turn).await?;
    assert_eq!(held.reaction.as_deref(), Some("unclear"));
    assert_eq!(held.outcome, "unknown");
    sqlx::query(
        "UPDATE memory.reply_links SET said_as = 'the_later_exchange' WHERE message_id = $1",
    )
    .bind(message)
    .execute(f.handle.pool())
    .await?;
    f.handle.reproject_final_turns(&p, 7).await?;
    let settled = projected(&f, turn).await?;
    assert_eq!(settled.reaction.as_deref(), Some("corrected"));
    assert_eq!(settled.live_verdict_id, held.live_verdict_id);
    f.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn reclassified_machine_turn_resets_existing_judge_projection() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let b = bundle(&f).await?;
    let turn = closed_turn(&f, 29_101).await?;
    facts(&f, turn, "genuine", "none_session_settled").await?;
    let p = params(b, ProjectionMode::Apply);
    f.handle
        .eval()
        .insert_live_verdict_and_promote(
            verdict(turn, VerdictMode::Live, b, ("no_response", "shipped"), 0.9),
            &p,
        )
        .await?;
    assert_eq!(
        projected(&f, turn).await?.outcome_source.as_deref(),
        Some("judge")
    );
    facts(&f, turn, "background-event", "none_session_settled").await?;
    f.handle.reproject_final_turns(&p, 7).await?;
    assert_eq!(projected(&f, turn).await?.outcome, "unknown");
    assert_eq!(
        projected(&f, turn).await?.outcome_source.as_deref(),
        Some("no_verdict")
    );
    assert!(f.handle.reproject_final_turns(&p, 7).await?.is_empty());
    f.db.cleanup().await?;
    Ok(())
}
