mod policy;
mod receipts;

use chrono::{DateTime, Utc};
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

const FALLBACK_WINDOW_SECS: i32 = 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FallbackWindow {
    pub limit: u32,
    pub used: u32,
    pub wait_secs: u64,
    pub next_call_at: Option<DateTime<Utc>>,
}

impl FallbackWindow {
    pub fn calls_left(&self) -> u32 {
        self.limit.saturating_sub(self.used)
    }
}

impl PersistHandle {
    pub async fn side_call_fallback_window(
        &self,
        limit: u32,
    ) -> Result<FallbackWindow, PersistError> {
        crate::metrics::time_db("side_call_fallback_window", async {
            fallback_window(self.pool(), limit).await
        })
        .await
    }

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
            let mut request = policy::current(&mut tx, *request).await?;
            let scoped=crate::scoped_work::execution::current();
            if let Some(input)=&scoped{
                request.context.session_id.get_or_insert(input.claim.session_id());
                request.context.operator_turn_id=request.context.operator_turn_id.or(input.claim.input_turn_id);
            }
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
            if let Some(input)=scoped{
                let inserted=sqlx::query!(
                    "INSERT INTO state.session_calls(admission_id,input_id,generation,fence,settings_version)
                     SELECT $1,i.id,i.generation,w.fence,b.settings_version FROM state.session_inputs i
                     JOIN state.session_work w ON w.id=i.work_id
                     JOIN state.boots b ON b.id=w.claim_boot_id
                     WHERE i.id=$2 AND i.generation=$3 AND i.completed_at IS NULL
                       AND w.status='running' AND w.fence=$4 AND w.claim_expires_at>clock_timestamp()
                       AND w.claim_boot_id=$5 AND w.claim_machine_uuid=$6
                     FOR SHARE OF w,i",id,input.item,input.revision,input.claim.fence,
                    input.claim.executor.boot_id,input.claim.executor.machine).execute(&mut *tx).await?;
                if inserted.rows_affected()!=1{
                    return Err(PersistError::DataInvariant("stale session dispatch".into()))
                }
            }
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
    let window = fallback_window(&mut **tx, limit).await?;
    Ok(
        (window.calls_left() == 0).then_some(LlmError::FallbackAllowanceUsed {
            limit,
            wait_secs: window.wait_secs,
        }),
    )
}

async fn fallback_window(
    executor: impl sqlx::PgExecutor<'_>,
    limit: u32,
) -> Result<FallbackWindow, PersistError> {
    let row = sqlx::query_file!(
        "src/store/persistence/llm_admission/fallback_count.sql",
        i64::from(limit.max(1)),
    )
    .fetch_one(executor)
    .await?;
    let used = u32::try_from(row.calls).unwrap_or(u32::MAX);
    Ok(FallbackWindow {
        limit,
        used,
        wait_secs: if used < limit {
            0
        } else {
            u64::try_from(row.wait_secs.unwrap_or(FALLBACK_WINDOW_SECS))
                .unwrap_or(1)
                .max(1)
        },
        next_call_at: row.next_call_at.filter(|_| used >= limit),
    })
}

#[cfg(test)]
mod tests;
