use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::environment::{Environment as _, ProcessEnvironment};
use crate::llm::decisions::ours::routes::{EVERY_POINT, asks_jev};
use crate::llm::{LlmError, LlmRole};
use crate::store::persistence::{PersistError, PersistHandle};

const READ_AGAIN_AFTER: Duration = Duration::from_secs(60);
const ACCOUNT_FILE: &str = ".claude.json";

static SEEN: Mutex<Option<(Instant, Option<f64>)>> = Mutex::new(None);

fn account_in(file: &str) -> Option<String> {
    let read: Value = serde_json::from_str(file).ok()?;
    read["oauthAccount"]["organizationUuid"]
        .as_str()
        .map(str::to_owned)
}

async fn account_of_this_machine() -> Option<String> {
    let home = ProcessEnvironment.var("HOME")?;
    let file = tokio::fs::read_to_string(Path::new(&home).join(ACCOUNT_FILE))
        .await
        .ok()?;
    account_in(&file)
}

pub(crate) async fn read(
    persist: &PersistHandle,
    account: Option<&str>,
) -> Result<Option<f64>, PersistError> {
    crate::metrics::time_db("claude_plan_share", async move {
        Ok(
            sqlx::query_file_scalar!("src/llm/claude/plan_share.sql", account)
                .fetch_optional(persist.pool())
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
    let account = account_of_this_machine().await;
    let share = read(persist, account.as_deref())
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "claude: the plan's use could not be read; the last reading counts");
            seen.and_then(|(_, share)| share)
        });
    *SEEN.lock().unwrap_or_else(PoisonError::into_inner) = Some((now, share));
    share
}

fn refusal(share: Option<f64>, limit_pct: i64) -> Result<(), LlmError> {
    let used_pct = share.map_or(0, |share| (share * 100.0).round() as i64);
    if used_pct < limit_pct {
        return Ok(());
    }
    Err(LlmError::PlanLeftToSessions {
        used_pct,
        limit_pct,
    })
}

pub fn waits_for_sessions(role: LlmRole) -> bool {
    !matches!(role, LlmRole::Steerer | LlmRole::SideCall | LlmRole::Eval)
}

pub async fn left_to_mike(persist: &PersistHandle, role: LlmRole) -> Result<(), LlmError> {
    let Some(in_force) = persist.in_force() else {
        return Ok(());
    };
    let settings = in_force.settings();
    if !waits_for_sessions(role) || asks_jev(&settings.decisions_jev_points, EVERY_POINT) {
        return Ok(());
    }
    refusal(
        share(persist, Instant::now()).await,
        settings.decisions_claude_plan_share_pct,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_calls_stop_at_the_set_share_and_go_on_when_nothing_is_known() {
        assert!(refusal(Some(0.79), 80).is_ok());
        assert!(refusal(None, 80).is_ok());
        assert!(matches!(
            refusal(Some(0.80), 80),
            Err(LlmError::PlanLeftToSessions { used_pct: 80, .. })
        ));
        assert!(waits_for_sessions(LlmRole::Decision) && waits_for_sessions(LlmRole::JudgeWorker));
        assert!(!waits_for_sessions(LlmRole::Steerer));
    }

    #[test]
    fn the_account_is_the_one_the_command_line_is_signed_in_to() {
        let file = r#"{"oauthAccount": {"organizationUuid": "org-1"}, "other": 1}"#;
        assert_eq!(account_in(file).as_deref(), Some("org-1"));
        assert_eq!(account_in("{}"), None);
        assert_eq!(account_in("not json"), None);
    }
}
