mod evidence;
mod offer;
mod phase;
mod policy;
mod roles;

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::lesson_cache::snapshot::{LessonCache, ModelGuidance};
use crate::store::persistence::PersistHandle;
use chrono::{DateTime, Utc};
use futures::TryStreamExt;

pub(crate) use offer::filter;
pub(crate) use policy::Assessment;

#[derive(Debug, Clone, PartialEq)]
struct Observation {
    lesson_id: i64,
    project_id: i64,
    revision: i32,
    text: String,
    kind: String,
    source: String,
    audience: Option<String>,
    audience_role: Option<String>,
    model: String,
    cohort: String,
    family: String,
    at: DateTime<Utc>,
    basis: Basis,
    outcome: Outcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Basis {
    Withheld,
    Sent,
    Earlier,
    Checked,
    CheckedGiven,
    CheckedAbsent,
    OtherGiven,
    OtherAbsent,
    Supplied,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Did,
    Missed,
    DidThenCorrected,
    MissedThenCorrected,
}

const EVERY: Duration = Duration::from_secs(300);
const STALE: Duration = Duration::from_secs(600);

pub(crate) async fn audit(
    pool: &sqlx::PgPool,
    until: DateTime<Utc>,
) -> Result<Vec<Assessment>, sqlx::Error> {
    let rows = evidence::read(pool, until).await?;
    Ok(policy::assess(rows, until)
        .into_iter()
        .map(|(report, _)| report)
        .collect())
}

async fn load(pool: &sqlx::PgPool) -> Result<ModelGuidance, sqlx::Error> {
    let until = Utc::now();
    let rows = evidence::read(pool, until).await?;
    let mut guidance = ModelGuidance::default();
    for (report, offer) in policy::assess(rows, until) {
        if let Some(offer) = offer {
            guidance
                .offers
                .insert((report.lesson_id, report.model, report.cohort), offer);
        }
    }
    if !guidance.offers.is_empty() {
        let projects: Vec<_> = guidance
            .offers
            .values()
            .map(|offer| offer.project_id)
            .collect();
        guidance.families = families(pool, projects, until).await?;
    }
    Ok(guidance)
}

pub(crate) async fn refresh(persist: &PersistHandle, cache: &LessonCache) {
    if cache
        .load()
        .model_guidance
        .read_at
        .is_some_and(|t| t.elapsed() < EVERY)
    {
        return;
    }
    let mut guidance = checked(persist).await;
    tracing::debug!(offers = guidance.offers.len(), "refreshed model guidance");
    guidance.read_at = Some(Instant::now());
    let guidance = Arc::new(guidance);
    cache.rcu(|snapshot| {
        let mut next = (**snapshot).clone();
        next.model_guidance = guidance.clone();
        Arc::new(next)
    });
}

async fn families(
    pool: &sqlx::PgPool,
    mut projects: Vec<i64>,
    until: DateTime<Utc>,
) -> Result<std::collections::HashMap<i64, (String, String)>, sqlx::Error> {
    projects.sort_unstable();
    projects.dedup();
    sqlx::query_as::<_, (i64, String, String)>(
        "SELECT session_id, family, cohort FROM decisions.lesson_task_families(ARRAY(
             SELECT id FROM sessions.sessions
              WHERE project_id = ANY($1) AND last_seen >= $2::timestamptz - interval '24 hours'
              ORDER BY last_seen DESC LIMIT 4096))",
    )
    .bind(projects)
    .bind(until)
    .fetch(pool)
    .map_ok(|(id, family, cohort)| (id, (family, cohort)))
    .try_collect()
    .await
}

async fn checked(persist: &PersistHandle) -> ModelGuidance {
    match tokio::time::timeout(Duration::from_secs(4), load(persist.pool())).await {
        Ok(Ok(found)) => found,
        other => {
            tracing::warn!(error = ?other, "could not check model guidance, keeping normal delivery");
            ModelGuidance::default()
        }
    }
}
