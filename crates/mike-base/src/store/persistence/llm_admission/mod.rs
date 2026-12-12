mod policy;
mod receipts;

use uuid::Uuid;

use super::{PersistError, PersistHandle};
use crate::llm::LlmError;
use crate::llm::budget::calls_available;
use crate::llm::limiter::LimiterLimits;
use crate::llm::model_ref::Provider;
use crate::llm::usage::{LlmCallContext, LlmRole, ROLE_COUNT};

#[derive(Clone, Copy)]
pub struct AdmissionRequest {
    pub attempt_uuid: Uuid,
    pub scope: &'static str,
    pub role: LlmRole,
    pub provider: Provider,
    pub context: LlmCallContext,
    pub limits: LimiterLimits,
    pub session_cap: i64,
    pub fallback_limit: Option<u32>,
}

impl PersistHandle {
    pub async fn admit_llm_call(&self, request: &AdmissionRequest) -> Result<i64, LlmError> {
        self.reserve_llm_call(request)
            .await
            .map_err(|error| LlmError::ProviderUnavailable {
                model: "call admission".to_owned(),
                provider: request.provider.display_name(),
                missing: format!("authoritative admission unavailable: {error}"),
            })?
    }

    async fn reserve_llm_call(
        &self,
        request: &AdmissionRequest,
    ) -> Result<Result<i64, LlmError>, PersistError> {
        crate::metrics::time_db("admit_llm_call", async {
            let mut tx = self.pool().begin().await?;
            sqlx::raw_sql("SET LOCAL lock_timeout = '2s'; SET LOCAL statement_timeout = '5s'; SELECT pg_advisory_xact_lock(771773)")
                .execute(&mut *tx).await?;
            let request = policy::current(&mut tx, *request).await?;
            if sqlx::query_scalar!(
                "SELECT id FROM llm.call_admissions WHERE attempt_uuid = $1",
                request.attempt_uuid
            ).fetch_optional(&mut *tx).await?.is_some() {
                return Ok(Err(LlmError::ProviderUnavailable {
                    model: "call admission".to_owned(),
                    provider: request.provider.display_name(),
                    missing: "attempt was already consumed; reconcile its uncertain result before another dispatch".to_owned(),
                }));
            }
            if let Some(refusal) = session_refusal(&mut tx, &request).await? {
                return Ok(Err(refusal));
            }
            if let Some(refusal) = fallback_refusal(&mut tx, &request).await? {
                return Ok(Err(refusal));
            }
            if let Some(refusal) = window_refusal(&mut tx, &request).await? {
                return Ok(Err(refusal));
            }
            let id = sqlx::query_file_scalar!(
                "src/store/persistence/llm_admission/insert.sql",
                request.attempt_uuid,
                request.scope,
                request.role.label(),
                request.provider.as_str(),
                request.context.session_id,
                request.context.actor,
                self.host_machine(),
                crate::mike_state::boot::current_boot(),
                request.fallback_limit.is_some(),
            ).fetch_one(&mut *tx).await?;
            tx.commit().await?;
            Ok(Ok(id))
        }).await
    }
}

async fn session_refusal(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    request: &AdmissionRequest,
) -> Result<Option<LlmError>, PersistError> {
    let Some(session_id) = request.context.session_id.filter(|_| {
        request
            .context
            .actor
            .is_some_and(crate::session_state::actors::counts)
    }) else {
        return Ok(None);
    };
    let calls = sqlx::query_file_scalar!(
        "src/store/persistence/llm_admission/session_count.sql",
        session_id,
        &crate::session_state::actors::UNCOUNTED_ACTORS
            .iter()
            .map(|actor| (*actor).to_owned())
            .collect::<Vec<_>>()
    )
    .fetch_one(&mut **tx)
    .await?;
    Ok(
        (calls >= request.session_cap).then_some(LlmError::SessionCapReached {
            session_id,
            calls,
            cap: request.session_cap,
        }),
    )
}

async fn window_refusal(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    request: &AdmissionRequest,
) -> Result<Option<LlmError>, PersistError> {
    if request.provider == Provider::Local {
        return Ok(None);
    }
    let limits = request.limits;
    let rows = sqlx::query_file!(
        "src/store/persistence/llm_admission/window_counts.sql",
        request.scope,
        limits.rate_window.as_secs_f64(),
        limits.ceiling_window.max(limits.rate_window).as_secs_f64(),
        limits.ceiling_window.as_secs_f64(),
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut rate = [0; ROLE_COUNT];
    let mut ceiling = [0; ROLE_COUNT];
    for row in rows {
        let role = LlmRole::from_db_value(&row.role).unwrap_or(LlmRole::Unattributed);
        rate[role.index()] = u32::try_from(row.rate).unwrap_or(u32::MAX / ROLE_COUNT as u32);
        ceiling[role.index()] = u32::try_from(row.ceiling).unwrap_or(u32::MAX / ROLE_COUNT as u32);
    }
    if calls_available(
        limits.ceiling_max_calls,
        &limits.shares,
        &ceiling,
        request.role,
    ) == 0
    {
        return Ok(Some(LlmError::CeilingExceeded {
            limit: limits.ceiling_max_calls,
            window_secs: limits.ceiling_window.as_secs(),
        }));
    }
    Ok(
        (calls_available(limits.rate_per_window, &limits.shares, &rate, request.role) == 0)
            .then_some(LlmError::RateLimited {
                limit: limits.rate_per_window,
            }),
    )
}

async fn fallback_refusal(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    request: &AdmissionRequest,
) -> Result<Option<LlmError>, PersistError> {
    let Some(limit) = request.fallback_limit else {
        return Ok(None);
    };
    let calls = sqlx::query_file_scalar!("src/store/persistence/llm_admission/fallback_count.sql")
        .fetch_one(&mut **tx)
        .await?;
    Ok(
        (calls >= i64::from(limit)).then_some(LlmError::CeilingExceeded {
            limit,
            window_secs: 3600,
        }),
    )
}

#[cfg(test)]
mod tests;
