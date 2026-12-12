use std::time::Duration;

use super::{AdmissionRequest, PersistError};

pub(super) async fn current(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    mut request: AdmissionRequest,
) -> Result<AdmissionRequest, PersistError> {
    let keys = [
        "session_actors.daily_call_cap",
        "llm.rate_limit_per_minute",
        "llm.ceiling_max_calls",
        "llm.ceiling_window_secs",
        "decisions.rate_per_minute",
        "decisions.max_calls_per_hour",
    ]
    .map(str::to_owned);
    let rows = sqlx::query!(
        "SELECT key, value FROM config.settings WHERE key = ANY($1)",
        &keys
    )
    .fetch_all(&mut **tx)
    .await?;
    for row in rows {
        let Some(value) = row.value.as_i64() else {
            continue;
        };
        let count = u32::try_from(value.max(0)).unwrap_or(u32::MAX);
        match (row.key.as_str(), request.scope) {
            ("session_actors.daily_call_cap", _) => {
                request.session_cap = request.session_cap.min(value.max(1))
            }
            ("llm.rate_limit_per_minute", "global")
            | ("decisions.rate_per_minute", "decisions") => {
                request.limits.rate_per_window = request.limits.rate_per_window.min(count);
            }
            ("llm.ceiling_max_calls", "global") | ("decisions.max_calls_per_hour", "decisions") => {
                request.limits.ceiling_max_calls = request.limits.ceiling_max_calls.min(count);
            }
            ("llm.ceiling_window_secs", "global") => {
                request.limits.ceiling_window = request
                    .limits
                    .ceiling_window
                    .max(Duration::from_secs(u64::from(count)));
            }
            _ => {}
        }
    }
    Ok(request)
}
