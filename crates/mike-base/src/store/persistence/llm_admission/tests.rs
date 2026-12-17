use std::time::Duration;

use super::*;
use crate::store::persistence::llm_calls::LlmCallInsert;
use crate::store::persistence::project_state::fixture::Fixture;

async fn request(fx: &Fixture) -> anyhow::Result<AdmissionRequest> {
    let project = fx.project(&format!("admission-{}", Uuid::new_v4())).await?;
    let session = fx
        .session_on(None, None, Some((project, None, "operator")))
        .await?;
    let session_id: i64 =
        sqlx::query_scalar("SELECT id FROM sessions.sessions WHERE session_uuid = $1")
            .bind(session)
            .fetch_one(fx.handle.pool())
            .await?;
    Ok(AdmissionRequest {
        attempt_uuid: Uuid::new_v4(),
        scope: "global",
        role: LlmRole::SideCall,
        provider: Provider::OpenRouter,
        context: LlmCallContext::for_session(Some(session_id), "roster_side_call"),
        limits: LimiterLimits::fixed(
            1000,
            Duration::from_secs(60),
            1000,
            Duration::from_secs(3600),
        ),
        session_cap: 1,
        fallback_limit: None,
    })
}

fn next(request: &AdmissionRequest) -> AdmissionRequest {
    AdmissionRequest {
        attempt_uuid: Uuid::new_v4(),
        ..*request
    }
}

fn receipt(request: &AdmissionRequest) -> LlmCallInsert<'_> {
    LlmCallInsert {
        role: request.role.label(),
        model: "test-model",
        generation_id: None,
        prompt_tokens: None,
        completion_tokens: None,
        reasoning_tokens: None,
        cached_tokens: None,
        cost_usd: None,
        latency_ms: None,
        outcome: "ok",
        http_status: Some(200),
        session_id: request.context.session_id,
        steerer_id: None,
        operator_turn_id: None,
        actor: request.context.actor,
        request_body: None,
        response_body: None,
    }
}

#[tokio::test]
async fn two_executors_competing_for_last_session_slot_admit_one() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let other = fx.second_handle(fx.other_machine).await?;
    let first = request(&fx).await?;
    let second = next(&first);
    let (a, b) = tokio::join!(
        fx.handle.admit_llm_call(&first),
        other.admit_llm_call(&second)
    );
    assert_eq!(usize::from(a.is_ok()) + usize::from(b.is_ok()), 1);
    assert!(
        matches!(a, Err(LlmError::SessionCapReached { .. }))
            || matches!(b, Err(LlmError::SessionCapReached { .. }))
    );
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn unknown_attempt_survives_restart_and_duplicate_uuid_cannot_dispatch() -> anyhow::Result<()>
{
    let fx = Fixture::new().await?;
    let first = request(&fx).await?;
    fx.handle.admit_llm_call(&first).await?;
    let restarted = fx.second_handle(fx.machine).await?;
    assert!(matches!(
        restarted.admit_llm_call(&first).await,
        Err(LlmError::ProviderUnavailable { .. })
    ));
    assert!(matches!(
        restarted.admit_llm_call(&next(&first)).await,
        Err(LlmError::SessionCapReached { .. })
    ));
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM llm.call_admissions WHERE attempt_uuid = $1 AND outcome = 'uncertain'")
        .bind(first.attempt_uuid).fetch_one(fx.handle.pool()).await?;
    assert_eq!(count, 1);
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn linked_receipt_counts_once_and_duplicate_completion_keeps_one_call() -> anyhow::Result<()>
{
    let fx = Fixture::new().await?;
    let mut first = request(&fx).await?;
    first.session_cap = 2;
    let admission = fx.handle.admit_llm_call(&first).await?;
    let call = fx
        .handle
        .insert_admitted_llm_call(admission, receipt(&first))
        .await?;
    assert_eq!(
        fx.handle
            .insert_admitted_llm_call(admission, receipt(&first))
            .await?,
        call
    );
    fx.handle.admit_llm_call(&next(&first)).await?;
    assert!(matches!(
        fx.handle.admit_llm_call(&next(&first)).await,
        Err(LlmError::SessionCapReached { calls: 2, .. })
    ));
    let views = fx
        .handle
        .actor_views(&first.context.session_id.into_iter().collect::<Vec<_>>())
        .await?;
    assert_eq!(views.first().map(|v| v.calls_24h), Some(2));
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn historical_maintenance_does_not_use_the_live_session_budget() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let live = request(&fx).await?;
    let history = AdmissionRequest {
        context: LlmCallContext::for_session(live.context.session_id, "supply_verdict_history"),
        ..next(&live)
    };
    let admission = fx.handle.admit_llm_call(&history).await?;
    fx.handle
        .insert_admitted_llm_call(admission, receipt(&history))
        .await?;
    fx.handle.admit_llm_call(&live).await?;
    assert!(matches!(
        fx.handle.admit_llm_call(&next(&live)).await,
        Err(LlmError::SessionCapReached { calls: 1, .. })
    ));
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn last_provider_slot_is_shared_across_sessions_and_executors() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let other = fx.second_handle(fx.other_machine).await?;
    let mut first = request(&fx).await?;
    first.limits.rate_per_window = 1;
    let mut second = request(&fx).await?;
    second.limits = first.limits;
    let (a, b) = tokio::join!(
        fx.handle.admit_llm_call(&first),
        other.admit_llm_call(&second)
    );
    assert_eq!(usize::from(a.is_ok()) + usize::from(b.is_ok()), 1);
    assert!(
        matches!(a, Err(LlmError::RateLimited { .. }))
            || matches!(b, Err(LlmError::RateLimited { .. }))
    );
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn fallback_allowance_is_shared_across_concurrent_chains() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let other = fx.second_handle(fx.other_machine).await?;
    let mut first = request(&fx).await?;
    first.fallback_limit = Some(1);
    let mut second = request(&fx).await?;
    second.fallback_limit = Some(1);
    let (a, b) = tokio::join!(
        fx.handle.admit_llm_call(&first),
        other.admit_llm_call(&second)
    );
    assert_eq!(usize::from(a.is_ok()) + usize::from(b.is_ok()), 1);
    assert!(
        matches!(a, Err(LlmError::FallbackAllowanceUsed { limit: 1, .. }))
            || matches!(b, Err(LlmError::FallbackAllowanceUsed { limit: 1, .. }))
    );
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn missing_admission_schema_refuses_instead_of_dispatching() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let first = request(&fx).await?;
    fx.handle.pool().close().await;
    assert!(matches!(
        fx.handle.admit_llm_call(&first).await,
        Err(LlmError::ProviderUnavailable { .. })
    ));
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn old_uncertain_attempt_only_releases_capacity_when_its_budget_window_ends()
-> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let first = request(&fx).await?;
    let id = fx.handle.admit_llm_call(&first).await?;
    sqlx::query(
        "UPDATE llm.call_admissions SET created_at = now() - interval '2 hours' WHERE id = $1",
    )
    .bind(id)
    .execute(fx.handle.pool())
    .await?;
    assert!(matches!(
        fx.handle.admit_llm_call(&next(&first)).await,
        Err(LlmError::SessionCapReached { .. })
    ));
    sqlx::query(
        "UPDATE llm.call_admissions SET created_at = now() - interval '25 hours' WHERE id = $1",
    )
    .bind(id)
    .execute(fx.handle.pool())
    .await?;
    fx.handle.admit_llm_call(&next(&first)).await?;
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn recently_lowered_shared_cap_overrides_a_stale_executor_limit() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let mut first = request(&fx).await?;
    first.session_cap = 100;
    fx.handle.admit_llm_call(&first).await?;
    sqlx::query("INSERT INTO config.settings(key,value) VALUES ('session_actors.daily_call_cap','1') ON CONFLICT(key) DO UPDATE SET value = EXCLUDED.value")
        .execute(fx.handle.pool()).await?;
    assert!(matches!(
        fx.handle.admit_llm_call(&next(&first)).await,
        Err(LlmError::SessionCapReached { cap: 1, .. })
    ));
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn pre_migration_fallback_calls_remain_charged_during_rollout() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let mut first = request(&fx).await?;
    first.fallback_limit = Some(1);
    sqlx::query("INSERT INTO state.llm_links(machine_uuid,link,recent_calls) VALUES ($1,'side_call_fallback',ARRAY[now()])")
        .bind(fx.machine).execute(fx.handle.pool()).await?;
    assert!(matches!(
        fx.handle.admit_llm_call(&first).await,
        Err(LlmError::FallbackAllowanceUsed { limit: 1, .. })
    ));
    fx.db.cleanup().await?;
    Ok(())
}

async fn fallback_calls(fx: &Fixture, minutes_ago: &[i32]) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO llm.call_admissions (attempt_uuid, limiter_scope, role, provider, side_call_fallback, created_at)
         SELECT gen_random_uuid(), 'global', 'side_call', 'openrouter', true, now() - make_interval(mins => ago)
           FROM unnest($1::int[]) AS ago",
    )
    .bind(minutes_ago)
    .execute(fx.handle.pool())
    .await?;
    Ok(())
}

fn about(wait_secs: u64, expected: u64) -> bool {
    (expected.saturating_sub(5)..=expected).contains(&wait_secs)
}

#[tokio::test]
async fn fallback_wait_ends_when_the_call_that_fills_the_limit_is_an_hour_old() -> anyhow::Result<()>
{
    let fx = Fixture::new().await?;
    fallback_calls(&fx, &[50, 10, 70]).await?;
    sqlx::query("INSERT INTO state.llm_links(machine_uuid,link,recent_calls) VALUES ($1,'side_call_fallback',ARRAY[now() - interval '30 minutes'])")
        .bind(fx.machine).execute(fx.handle.pool()).await?;

    let mut asked = request(&fx).await?;
    asked.fallback_limit = Some(2);
    let refused = fx.handle.admit_llm_call(&asked).await;
    assert!(
        matches!(refused, Err(LlmError::FallbackAllowanceUsed { limit: 2, wait_secs }) if about(wait_secs, 1800)),
        "{refused:?}"
    );
    let full = fx.handle.side_call_fallback_window(3).await?;
    assert_eq!((full.used, full.calls_left()), (3, 0));
    assert!(about(full.wait_secs, 600), "{full:?}");
    assert!(full.next_call_at.is_some());
    let open = fx.handle.side_call_fallback_window(4).await?;
    assert_eq!(
        (open.calls_left(), open.wait_secs, open.next_call_at),
        (1, 0, None)
    );
    let closed = fx.handle.side_call_fallback_window(0).await?;
    assert_eq!(closed.calls_left(), 0);
    assert!(closed.wait_secs > 0);
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn claude_is_refused_at_its_own_limit_while_openrouter_is_admitted() -> anyhow::Result<()> {
    use crate::llm::side_call::SideCallChain;
    let fx = Fixture::new().await?;
    fallback_calls(&fx, &[5; 12]).await?;
    let chain = SideCallChain::new(Vec::new())
        .with_max_fallback_calls_per_hour(60)
        .with_max_claude_calls_per_hour(12);
    let asked = |provider, request: &AdmissionRequest| AdmissionRequest {
        provider,
        fallback_limit: Some(chain.fallback_limit_for(provider)),
        ..next(request)
    };
    let base = request(&fx).await?;
    assert!(matches!(
        fx.handle
            .admit_llm_call(&asked(Provider::Claude, &base))
            .await,
        Err(LlmError::FallbackAllowanceUsed { limit: 12, .. })
    ));
    fx.handle
        .admit_llm_call(&asked(Provider::OpenRouter, &base))
        .await?;
    fx.db.cleanup().await?;
    Ok(())
}
