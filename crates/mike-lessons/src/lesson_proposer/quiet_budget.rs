use chrono::{DateTime, Days, TimeDelta, Timelike, Utc};
use serde_json::Value;

use super::ProposerSettings;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::proposal_claim::ProposalAllowance;

const LONGEST_PAUSE_SECS: i64 = 3600;

pub async fn allowance(persist: &PersistHandle) -> Option<ProposalAllowance> {
    let rows = persist
        .fetch_settings()
        .await
        .inspect_err(|error| {
            tracing::warn!(%error, "lesson proposer allowance could not be read");
        })
        .ok()?;
    let settings = ProposerSettings::from_rows(&rows);
    let daily_limit = settings
        .quiet
        .effective_limit(persist, settings.max_per_day)
        .await;
    Some(ProposalAllowance {
        min_confidence: settings.min_confidence,
        daily_limit,
        reopens_secs: settings
            .quiet
            .reopens_in(Utc::now(), settings.max_per_day, daily_limit),
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuietBudget {
    pub max_per_day: i64,
    pub start_hour_utc: u32,
    pub end_hour_utc: u32,
    pub idle_secs: i64,
}

impl Default for QuietBudget {
    fn default() -> Self {
        Self {
            max_per_day: 0,
            start_hour_utc: 22,
            end_hour_utc: 4,
            idle_secs: 300,
        }
    }
}

impl QuietBudget {
    pub fn apply_row(&mut self, key: &str, value: &Value) {
        let Some(value) = value.as_i64() else {
            return;
        };
        match key {
            "judge_lessons.quiet_max_per_day" => self.max_per_day = value.clamp(0, 1000),
            "judge_lessons.quiet_start_hour_utc" => self.start_hour_utc = value.clamp(0, 23) as u32,
            "judge_lessons.quiet_end_hour_utc" => self.end_hour_utc = value.clamp(0, 23) as u32,
            "judge_lessons.quiet_idle_secs" => self.idle_secs = value.clamp(60, 86400),
            _ => {}
        }
    }

    pub fn in_window(&self, hour: u32) -> bool {
        if self.start_hour_utc < self.end_hour_utc {
            hour >= self.start_hour_utc && hour < self.end_hour_utc
        } else if self.start_hour_utc > self.end_hour_utc {
            hour >= self.start_hour_utc || hour < self.end_hour_utc
        } else {
            false
        }
    }

    pub fn reopens_in(&self, now: DateTime<Utc>, normal: i64, used_limit: i64) -> i32 {
        let today = now.date_naive().and_time(chrono::NaiveTime::MIN).and_utc();
        let midnight = today + Days::new(1);
        let raised_at_night = self.max_per_day > normal;
        let opens = if raised_at_night && self.in_window(now.hour()) && used_limit <= normal {
            now + TimeDelta::seconds(self.idle_secs)
        } else if raised_at_night && !self.in_window(now.hour()) {
            let quiet = today + TimeDelta::hours(i64::from(self.start_hour_utc));
            if quiet > now {
                quiet.min(midnight)
            } else {
                midnight
            }
        } else {
            midnight
        };
        let secs = (opens - now).num_seconds().clamp(1, LONGEST_PAUSE_SECS);
        i32::try_from(secs).unwrap_or(i32::MAX)
    }

    pub async fn effective_limit(&self, persist: &PersistHandle, normal: i64) -> i64 {
        let now = Utc::now();
        if self.max_per_day <= normal || !self.in_window(now.hour()) {
            return normal;
        }
        match persist
            .has_recent_primary_activity(now - chrono::Duration::seconds(self.idle_secs))
            .await
        {
            Ok(false) => self.max_per_day,
            Ok(true) => normal,
            Err(error) => {
                tracing::warn!(%error, "lesson proposer quiet budget activity check failed; retaining daytime cap");
                normal
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_window_crosses_midnight_and_excludes_end() {
        let budget = QuietBudget::default();
        for hour in [22, 23, 0, 3] {
            assert!(budget.in_window(hour));
        }
        for hour in [4, 12, 21] {
            assert!(!budget.in_window(hour));
        }
    }

    fn at(hour: u32, minute: u32) -> anyhow::Result<DateTime<Utc>> {
        Ok(format!("2026-12-16T{hour:02}:{minute:02}:00Z").parse()?)
    }

    #[test]
    fn reopens_in_is_the_next_change_of_the_limit_and_at_most_an_hour() -> anyhow::Result<()> {
        let quiet = QuietBudget {
            max_per_day: 100,
            ..Default::default()
        };
        assert_eq!(quiet.reopens_in(at(21, 45)?, 40, 40), 900);
        assert_eq!(quiet.reopens_in(at(12, 0)?, 40, 40), 3600);
        assert_eq!(quiet.reopens_in(at(22, 30)?, 40, 40), 300);
        assert_eq!(quiet.reopens_in(at(2, 0)?, 40, 40), 300);
        assert_eq!(quiet.reopens_in(at(23, 50)?, 40, 100), 600);
        assert_eq!(quiet.reopens_in(at(2, 0)?, 40, 100), 3600);
        assert_eq!(quiet.reopens_in(at(23, 59)?, 40, 100), 60);
        let no_quiet_limit = QuietBudget::default();
        assert_eq!(no_quiet_limit.reopens_in(at(21, 45)?, 40, 40), 3600);
        assert_eq!(no_quiet_limit.reopens_in(at(23, 45)?, 40, 40), 900);
        Ok(())
    }

    #[test]
    fn equal_hours_disable_and_same_day_window_is_bounded() {
        let mut budget = QuietBudget {
            start_hour_utc: 4,
            end_hour_utc: 4,
            ..Default::default()
        };
        assert!(!(0..24).any(|hour| budget.in_window(hour)));
        budget.end_hour_utc = 8;
        assert!(budget.in_window(4));
        assert!(budget.in_window(7));
        assert!(!budget.in_window(3));
        assert!(!budget.in_window(8));
    }

    #[test]
    fn fresh_install_boost_is_disabled_and_inputs_are_bounded() {
        let mut budget = QuietBudget::default();
        assert_eq!(budget.max_per_day, 0);
        budget.apply_row("judge_lessons.quiet_max_per_day", &serde_json::json!(5000));
        budget.apply_row("judge_lessons.quiet_idle_secs", &serde_json::json!(0));
        assert_eq!(budget.max_per_day, 1000);
        assert_eq!(budget.idle_secs, 60);
    }
}
