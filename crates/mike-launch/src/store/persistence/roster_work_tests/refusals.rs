use std::time::Duration;

use super::*;
use crate::llm::limiter::LimiterLimits;
use crate::llm::model_ref::Provider;
use crate::llm::{LlmCallContext, LlmError, LlmRole};
use crate::roster_worker::run::{Stop, put_back};
use crate::store::persistence::llm_admission::AdmissionRequest;

const ALLOWANCE: u32 = 2;

fn call(session_id: i64) -> AdmissionRequest {
    let hour = Duration::from_secs(3600);
    AdmissionRequest {
        attempt_uuid: Uuid::new_v4(),
        scope: "global",
        role: LlmRole::SideCall,
        provider: Provider::OpenRouter,
        context: LlmCallContext::for_session(Some(session_id), "roster_side_call"),
        limits: LimiterLimits::fixed(1000, hour, 1000, hour),
        session_cap: 1000,
        fallback_limit: Some(ALLOWANCE),
    }
}

impl Fixture {
    async fn claim_one(&self) -> anyhow::Result<RosterJob> {
        self.claim(1)
            .await?
            .pop()
            .ok_or_else(|| anyhow::anyhow!("no session was due"))
    }

    async fn next_attempt_is_the_last(&self, id: i64) -> anyhow::Result<()> {
        sqlx::query!(
            "UPDATE state.session_work SET attempts = 7, due_at = now() - interval '1 minute' WHERE session_id = $1",
            id
        )
        .execute(self.persist.pool())
        .await?;
        Ok(())
    }

    async fn failures(&self, id: i64) -> anyhow::Result<Vec<(String, i32, i64)>> {
        Ok(sqlx::query!(
            "SELECT f.retry_reason, f.attempts, f.generation
               FROM state.session_work_failures f JOIN state.session_work w ON w.id = f.work_id
              WHERE w.session_id = $1 AND f.failed_at > now() - interval '1 hour' ORDER BY f.id",
            id
        )
        .fetch_all(self.persist.pool())
        .await?
        .into_iter()
        .map(|row| (row.retry_reason, row.attempts, row.generation))
        .collect())
    }
}

#[tokio::test]
async fn roster_shared_ceiling_refusal_keeps_attempts_and_runs_when_the_ceiling_allows()
-> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (id, _) = fx.session("interactive").await?;
    let failed = fx.claim_one().await?;
    put_back(
        &fx.persist,
        &failed.claim,
        &Stop::from(LlmError::Http { status: 500 }),
    )
    .await;
    assert_eq!(fx.state(id).await?.attempts, 1);
    fx.ready(id).await?;
    let oldest = sqlx::query_scalar!(
        r#"INSERT INTO llm.call_admissions
               (attempt_uuid, limiter_scope, role, provider, side_call_fallback, created_at)
           SELECT gen_random_uuid(), 'global', 'side_call', 'openrouter', true,
                  now() - make_interval(mins => ago)
             FROM unnest(ARRAY[50, 10]) AS ago
           RETURNING created_at"#
    )
    .fetch_all(fx.persist.pool())
    .await?
    .into_iter()
    .min()
    .ok_or_else(|| anyhow::anyhow!("no calls were seeded"))?;

    let refused = fx.claim_one().await?;
    let Err(refusal) = fx.persist.admit_llm_call(&call(id)).await else {
        anyhow::bail!("the call was admitted over the shared allowance");
    };
    put_back(&fx.persist, &refused.claim, &Stop::from(refusal)).await;

    let state = fx.state(id).await?;
    assert_eq!((state.attempts, state.status.as_str()), (1, "pending"));
    assert!(
        state.retry_reason.starts_with("shared_refusal: "),
        "{}",
        state.retry_reason
    );
    let off_by = (state.due_at - (oldest + chrono::Duration::hours(1))).abs();
    assert!(off_by <= chrono::Duration::seconds(2), "{off_by}");
    assert!(fx.claim(1).await?.is_empty());

    sqlx::query!(
        "UPDATE llm.call_admissions SET created_at = created_at - interval '10 minutes 2 seconds'"
    )
    .execute(fx.persist.pool())
    .await?;
    sqlx::query!(
        "UPDATE state.session_work SET due_at = due_at - interval '10 minutes 2 seconds' WHERE session_id = $1",
        id
    )
    .execute(fx.persist.pool())
    .await?;
    let next = fx.claim_one().await?;
    assert_eq!(next.claim.session_id(), id);
    fx.persist.admit_llm_call(&call(id)).await?;
    fx.db.cleanup().await
}

#[tokio::test]
async fn roster_shared_refusals_never_fail_a_session() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (id, _) = fx.session("interactive").await?;
    for _ in 0..9 {
        let job = fx.claim_one().await?;
        let refusal = LlmError::FallbackAllowanceUsed {
            limit: ALLOWANCE,
            wait_secs: 600,
        };
        put_back(&fx.persist, &job.claim, &Stop::from(refusal)).await;
        let state = fx.state(id).await?;
        assert_eq!((state.attempts, state.status.as_str()), (0, "pending"));
        fx.ready(id).await?;
    }
    assert!(fx.failures(id).await?.is_empty());
    fx.db.cleanup().await
}

#[tokio::test]
async fn roster_refusal_during_new_input_keeps_the_new_input_pending() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (id, _) = fx.session("interactive").await?;
    let job = fx.claim_one().await?;
    fx.changed(id, "New response while the call was refused")
        .await?;
    let refusal = Stop::from(LlmError::RateLimited { limit: 1 });
    put_back(&fx.persist, &job.claim, &refusal).await;
    let state = fx.state(id).await?;
    assert_eq!((state.attempts, state.status.as_str()), (0, "pending"));
    assert_eq!(state.pending_generation, job.claim.generation + 1);
    assert_eq!(state.processed_generation, 0);
    fx.ready(id).await?;
    put_back(&fx.persist, &job.claim, &refusal).await;
    let next = fx.claim_one().await?;
    assert_eq!(next.claim.generation, job.claim.generation + 1);
    fx.db.cleanup().await
}

#[tokio::test]
async fn roster_failure_record_survives_reopen() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let (id, _) = fx.session("interactive").await?;
    fx.next_attempt_is_the_last(id).await?;
    let deferred = fx.claim_one().await?;
    put_back(
        &fx.persist,
        &deferred.claim,
        &Stop::Failed("model failed".to_owned()),
    )
    .await;
    assert_eq!(fx.state(id).await?.status, "failed");
    fx.changed(id, "A new turn reopens the session").await?;
    assert_eq!(fx.state(id).await?.status, "pending");

    fx.next_attempt_is_the_last(id).await?;
    let expired = fx.claim_one().await?;
    sqlx::query!(
        "UPDATE state.session_work SET claim_expires_at = now() - interval '1 second' WHERE id = $1",
        expired.claim.id
    )
    .execute(fx.persist.pool())
    .await?;
    fx.persist.recover_session_work("roster_side_call").await?;
    assert_eq!(fx.state(id).await?.status, "failed");
    fx.changed(id, "Another new turn").await?;

    let reopened = fx.state(id).await?;
    assert_eq!(
        (reopened.status.as_str(), reopened.attempts),
        ("pending", 0)
    );
    assert_eq!(reopened.retry_reason, "");
    assert_eq!(
        fx.failures(id).await?,
        [
            ("model failed".to_owned(), 8, deferred.claim.generation),
            (
                "claim_expired_uncertain".to_owned(),
                8,
                expired.claim.generation
            ),
        ]
    );
    fx.db.cleanup().await
}
