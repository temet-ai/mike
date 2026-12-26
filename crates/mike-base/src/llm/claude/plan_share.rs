use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::environment::{Environment as _, ProcessEnvironment};
use crate::llm::decisions::ours::routes::{EVERY_POINT, asks_jev};
use crate::llm::{LlmError, LlmRole};
use crate::store::persistence::{PersistError, PersistHandle};

const READ_AGAIN_AFTER: Duration = Duration::from_secs(60);
const ACCOUNT_FILE: &str = ".claude.json";

const LOOK_BACK: i64 = 2_000;
const LOOK_BACK_AT_START: i64 = 10_000;

static SEEN: Mutex<Option<(Instant, Option<Reading>)>> = Mutex::new(None);

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Reading {
    pub share: f64,
    pub starts_over: Option<DateTime<Utc>>,
}

impl Reading {
    fn still_counts(&self, now: DateTime<Utc>) -> bool {
        self.starts_over.is_some_and(|at| at > now)
    }
}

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
    look_back: i64,
) -> Result<Option<Reading>, PersistError> {
    crate::metrics::time_db("claude_plan_share", async move {
        Ok(
            sqlx::query_file_as!(Reading, "src/llm/claude/plan_share.sql", account, look_back)
                .fetch_optional(persist.pool())
                .await?,
        )
    })
    .await
}

fn newest(read: Option<Reading>, before: Option<Reading>, now: DateTime<Utc>) -> Option<Reading> {
    read.or_else(|| before.filter(|reading| reading.still_counts(now)))
}

async fn share(persist: &PersistHandle, now: Instant) -> Option<f64> {
    let seen = *SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((at, reading)) = seen
        && now.duration_since(at) < READ_AGAIN_AFTER
    {
        return reading.map(|reading| reading.share);
    }
    let look_back = if seen.is_some() {
        LOOK_BACK
    } else {
        LOOK_BACK_AT_START
    };
    let account = account_of_this_machine().await;
    let read = read(persist, account.as_deref(), look_back)
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "claude: the plan's use could not be read; the last reading counts");
            None
        });
    let reading = newest(read, seen.and_then(|(_, before)| before), Utc::now());
    *SEEN.lock().unwrap_or_else(PoisonError::into_inner) = Some((now, reading));
    reading.map(|reading| reading.share)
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
    fn a_quiet_account_keeps_its_last_reading_until_that_limit_starts_over() {
        let now = Utc::now();
        let before = Reading {
            share: 0.85,
            starts_over: Some(now + chrono::Duration::hours(1)),
        };
        assert_eq!(newest(None, Some(before), now), Some(before));
        let later = now + chrono::Duration::hours(2);
        assert_eq!(newest(None, Some(before), later), None);
        let read = Reading {
            share: 0.1,
            starts_over: None,
        };
        assert_eq!(newest(Some(read), Some(before), now), Some(read));
    }

    #[test]
    fn the_account_is_the_one_the_command_line_is_signed_in_to() {
        let file = r#"{"oauthAccount": {"organizationUuid": "org-1"}, "other": 1}"#;
        assert_eq!(account_in(file).as_deref(), Some("org-1"));
        assert_eq!(account_in("{}"), None);
        assert_eq!(account_in("not json"), None);
    }
}
