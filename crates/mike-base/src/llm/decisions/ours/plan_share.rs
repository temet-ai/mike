use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::llm::LlmError;
use crate::store::persistence::{PersistError, PersistHandle};

const READ_AGAIN_AFTER: Duration = Duration::from_secs(60);
const WAIT_SECS: u64 = 600;

static SEEN: Mutex<Option<(Instant, Option<f64>)>> = Mutex::new(None);

async fn read(persist: &PersistHandle) -> Result<Option<f64>, PersistError> {
    crate::metrics::time_db("claude_plan_share", async move {
        Ok(
            sqlx::query_file_scalar!("src/llm/decisions/ours/plan_share.sql")
                .fetch_one(persist.pool())
                .await?,
        )
    })
    .await
}

async fn share(persist: &PersistHandle, now: Instant) -> Option<f64> {
    let seen = *SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((at, share)) = seen
        && now.duration_since(at) < READ_AGAIN_AFTER
    {
        return share;
    }
    let share = read(persist).await.unwrap_or_else(|error| {
        tracing::warn!(%error, "decisions: the plan's use could not be read; Claude is asked");
        None
    });
    *SEEN.lock().unwrap_or_else(PoisonError::into_inner) = Some((now, share));
    share
}

pub fn refusal(share: Option<f64>, limit_pct: i64) -> Option<LlmError> {
    let used = share? * 100.0;
    (used >= limit_pct as f64).then(|| LlmError::UsageLimited {
        ran: false,
        wait_secs: WAIT_SECS,
        message: format!(
            "{used:.0}% of the Claude plan is used, and decisions stop at {limit_pct}% (decisions.claude_plan_share_pct)"
        ),
    })
}

pub async fn left_for_decisions(persist: &PersistHandle, limit_pct: i64) -> Result<(), LlmError> {
    match refusal(share(persist, Instant::now()).await, limit_pct) {
        Some(refused) => Err(refused),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::llm::decisions::outcome_sync_support_tests::Env;

    #[test]
    fn decisions_stop_at_the_set_share_and_go_on_when_nothing_is_known() {
        assert!(refusal(Some(0.79), 80).is_none());
        assert!(refusal(None, 80).is_none());
        let refused = refusal(Some(0.80), 80);
        assert!(refused.is_some_and(|e| e.is_refusal()));
    }

    #[tokio::test]
    async fn the_share_is_the_larger_limit_of_the_newest_reply() -> anyhow::Result<()> {
        let Some(env) = Env::boot(3).await? else {
            return Ok(());
        };
        assert_eq!(read(&env.handle).await?, None);
        let header = |limit: &str, used: &str| {
            json!([
                format!("anthropic-ratelimit-unified-{limit}-utilization"),
                used
            ])
        };
        let replies = [
            json!([header("7d", "0.90")]),
            json!([
                header("5h", "0.31"),
                header("7d", "0.62"),
                ["request-id", "x"]
            ]),
            json!([["request-id", "y"]]),
        ];
        sqlx::query(
            "INSERT INTO responses.responses
                 (request_id, response_status, response_headers, response_body, completed_at,
                  persisted_at)
             SELECT r.id, 200, given.headers, ''::bytea, now(), now()
               FROM unnest($1::jsonb[]) WITH ORDINALITY given (headers, n)
               JOIN (SELECT id, row_number() OVER (ORDER BY id) AS n FROM requests.requests) r
                 ON r.n = given.n
              ORDER BY given.n",
        )
        .bind(&replies[..])
        .execute(env.handle.pool())
        .await?;
        assert_eq!(read(&env.handle).await?, Some(0.62));
        env.finish().await
    }
}
