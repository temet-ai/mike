use chrono::{DateTime, Utc};
use sqlx::{Acquire as _, PgConnection, Postgres, Transaction};

use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::project_work::{Claim, Progress};
use crate::store::persistence::{PersistError, PersistHandle};

const MIN_JUDGED_KEY: &str = "lesson_outcome.min_judged_supplies";
const FLOOR_KEY: &str = "lesson_outcome.retire_floor";
const SHAPE_HOLD_DAYS: i32 = 14;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Moved {
    pub promoted: u64,
    pub trimmed: u64,
}

impl Moved {
    fn nothing(self) -> bool {
        self == Self::default()
    }
}

pub async fn consolidate_night(
    persist: &PersistHandle,
    claim: &Claim,
    cutoff: DateTime<Utc>,
    max_lessons: i64,
) -> Result<Option<Moved>, PersistError> {
    let mut tx = persist.pool().begin().await?;
    if !claim.lock(&mut tx).await? {
        return Ok(None);
    }
    let moved = project_step(persist, &mut tx, claim.project_id, cutoff, max_lessons).await?;
    let result = format!("promoted {}, trimmed {}", moved.promoted, moved.trimmed);
    claim.settle(&mut tx, Progress::of(claim), &result).await?;
    tx.commit().await?;
    Ok(Some(moved))
}

pub async fn project_step(
    persist: &PersistHandle,
    tx: &mut Transaction<'_, Postgres>,
    project_id: i64,
    cutoff: DateTime<Utc>,
    max_lessons: i64,
) -> Result<Moved, PersistError> {
    let lessons = persist.lessons();
    let run = lessons
        .start_consolidation_run(&mut *tx, "nightly", "schedule")
        .await?;
    let moved = Moved {
        promoted: lessons
            .promote_daily_to_long_term(&mut *tx, project_id, cutoff, run)
            .await?,
        trimmed: lessons
            .trim_lessons_to_max(&mut *tx, project_id, max_lessons, run)
            .await?,
    };
    if moved.nothing() {
        lessons.delete_consolidation_run(&mut *tx, run).await?;
    } else {
        lessons
            .finish_consolidation_run(&mut *tx, run, "completed", None)
            .await?;
    }
    Ok(moved)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Upkeep {
    Finished,
    AlreadyRan,
    HeldElsewhere,
}

pub async fn upkeep_step(
    persist: &PersistHandle,
    cutoff: DateTime<Utc>,
    trigger: &str,
) -> Result<Upkeep, PersistError> {
    let lessons = persist.lessons();
    let run = lessons.open_upkeep_run(cutoff, trigger).await?;
    if !run.running {
        return Ok(Upkeep::AlreadyRan);
    }
    let floor = retirement_floor(persist).await;
    let mut tx = persist.pool().begin().await?;
    if !lessons.try_lock_upkeep(&mut tx).await? {
        return Ok(Upkeep::HeldElsewhere);
    }
    if !lessons.take_upkeep_run(&mut tx, cutoff).await? {
        return Ok(Upkeep::AlreadyRan);
    }
    let status = run_steps(persist, &mut tx, floor).await?;
    lessons
        .finish_consolidation_run(&mut tx, run.id, status, None)
        .await?;
    tx.commit().await?;
    log_upkeep_finished(run.id, cutoff, status);
    Ok(Upkeep::Finished)
}

async fn run_steps(
    persist: &PersistHandle,
    tx: &mut Transaction<'_, Postgres>,
    floor: (i64, f64),
) -> Result<&'static str, PersistError> {
    let mut status = "completed";
    for step in Step::ALL {
        if !run_step(persist, tx, step, floor).await? {
            status = "partial";
        }
    }
    Ok(status)
}

fn log_upkeep_finished(run_id: i64, cutoff: DateTime<Utc>, status: &str) {
    tracing::info!(run_id, %cutoff, status, "lesson_worker: installation upkeep finished");
}

#[derive(Debug, Clone, Copy)]
enum Step {
    ConfirmRelations,
    ApplyRelations,
    ReleaseShapeFindings,
    Supersede,
    RetireByOutcome,
}

impl Step {
    const ALL: [Self; 5] = [
        Self::ConfirmRelations,
        Self::ApplyRelations,
        Self::ReleaseShapeFindings,
        Self::Supersede,
        Self::RetireByOutcome,
    ];

    async fn run(
        self,
        persist: &PersistHandle,
        conn: &mut PgConnection,
        (min_judged, floor): (i64, f64),
    ) -> Result<u64, PersistError> {
        let lessons = persist.lessons();
        match self {
            Self::ConfirmRelations => lessons.confirm_judge_only_write_time_relations(conn).await,
            Self::ApplyRelations => lessons.apply_confirmed_lesson_relations(conn).await,
            Self::ReleaseShapeFindings => {
                lessons
                    .release_stale_shape_findings(conn, SHAPE_HOLD_DAYS)
                    .await
            }
            Self::Supersede => lessons.supersede_contradicted_lessons(conn).await,
            Self::RetireByOutcome => {
                lessons
                    .retire_lessons_by_outcome(conn, min_judged, floor)
                    .await
            }
        }
    }
}

async fn run_step(
    persist: &PersistHandle,
    tx: &mut Transaction<'_, Postgres>,
    step: Step,
    floor: (i64, f64),
) -> Result<bool, PersistError> {
    let mut savepoint = tx.begin().await?;
    match step.run(persist, &mut savepoint, floor).await {
        Ok(changed) => {
            savepoint.commit().await?;
            log_step_done(step, changed);
            Ok(true)
        }
        Err(error) => {
            savepoint.rollback().await?;
            log_step_failed(step, &error);
            Ok(false)
        }
    }
}

fn log_step_done(step: Step, changed: u64) {
    tracing::info!(?step, changed, "lesson_worker: upkeep step done");
}

fn log_step_failed(step: Step, error: &PersistError) {
    tracing::warn!(?step, %error, "lesson_worker: upkeep step failed");
}

async fn setting_or_default(persist: &PersistHandle, key: &str) -> Option<serde_json::Value> {
    match persist.setting_value(key).await {
        Ok(Some(value)) => Some(value),
        Ok(None) => meta_default(key),
        Err(error) => {
            tracing::warn!(key, %error, "lesson_worker: setting not read; using its default");
            meta_default(key)
        }
    }
}

fn meta_default(key: &str) -> Option<serde_json::Value> {
    crate::settings::SETTINGS_META
        .iter()
        .find(|meta| meta.key == key)
        .map(|meta| meta.default.clone())
}

async fn retirement_floor(persist: &PersistHandle) -> (i64, f64) {
    let min_judged = setting_or_default(persist, MIN_JUDGED_KEY)
        .await
        .and_then(|v| v.as_i64())
        .unwrap_or(i64::MAX)
        .max(1);
    let floor = setting_or_default(persist, FLOOR_KEY)
        .await
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0)
        .clamp(0.0, 1.0);
    (min_judged, floor)
}
