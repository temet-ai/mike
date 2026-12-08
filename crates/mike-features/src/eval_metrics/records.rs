use chrono::{DateTime, NaiveDate, Timelike, Utc};
use futures::future::BoxFuture;

use super::schedule::{EVAL_ROLLUP_SQL_VERSION, PASS_INTERVAL, day_start};
use super::settings::resolve_eval_settings;
use crate::store::persistence::eval_repo::EvalPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};
use crate::worker_state::{
    Cadence, DueReason, Ran, Trigger, WorkerRecord, WorkerSpec, due_window_once,
};

pub const WORKER: WorkerSpec = WorkerSpec::new("eval_metrics", Cadence::Every(PASS_INTERVAL));

pub const ROLLUP: WorkerSpec = WorkerSpec::new(
    "eval_metrics:rollup",
    Cadence::WindowOnce {
        tick: PASS_INTERVAL,
    },
)
.seed(seed_from_latest_rollup_day);

pub fn seed_from_latest_rollup_day(
    persist: &PersistHandle,
) -> BoxFuture<'_, Result<Option<DateTime<Utc>>, PersistError>> {
    Box::pin(async move {
        let Some(day) = persist
            .eval()
            .latest_rollup_day(EVAL_ROLLUP_SQL_VERSION)
            .await?
        else {
            return Ok(None);
        };
        let rows = persist.eval().eval_setting_rows().await?;
        let hour = resolve_eval_settings(&rows).rollup_hour_utc;
        Ok(Some(rollup_window_start(day, hour)))
    })
}

pub fn rollup_window_start(day: NaiveDate, hour_utc: u32) -> DateTime<Utc> {
    day_start(day) + chrono::Duration::hours(i64::from(hour_utc))
}

pub fn rollup_window(now: DateTime<Utc>, hour_utc: u32) -> Option<DateTime<Utc>> {
    (now.hour() >= hour_utc).then(|| rollup_window_start(now.date_naive(), hour_utc))
}

#[derive(Clone)]
pub struct Records {
    pub main: WorkerRecord,
    pub rollup: WorkerRecord,
}

impl Records {
    pub async fn open(persist: Option<&PersistHandle>) -> Self {
        Self {
            main: crate::worker_state::record(persist, WORKER).await,
            rollup: crate::worker_state::record(persist, ROLLUP).await,
        }
    }

    pub fn rollup_due(&self, now: DateTime<Utc>, hour_utc: u32) -> Option<DateTime<Utc>> {
        let window = rollup_window(now, hour_utc)?;
        due_window_once(window, self.rollup.last_window_start())?;
        if self.rollup.last_finished().is_some_and(|at| at >= window) {
            return None;
        }
        Some(window)
    }

    pub fn rollup_between_runs(&self, now: DateTime<Utc>, hour_utc: u32) {
        let today = rollup_window_start(now.date_naive(), hour_utc);
        let next = if today <= now {
            today + chrono::Duration::days(1)
        } else {
            today
        };
        self.rollup.quiet_until(next);
        self.rollup.waiting();
    }

    pub async fn rollup_ran(&self, window: DateTime<Utc>) {
        self.rollup
            .ran(Ran {
                empty: false,
                due: DueReason::WindowOnce,
                window_start: Some(window),
                trigger: Trigger::Schedule,
            })
            .await;
    }

    pub async fn pass_ran(&self) {
        self.main
            .ran(Ran::scheduled(false, DueReason::Scheduled))
            .await;
    }
}
