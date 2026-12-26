use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{PgExecutor, PgPool};

use super::PersistError;
use crate::lesson_cache::selection_check::usable;
use crate::lesson_cache::selection_model::{ActiveSelection, FEATURE_VERSION};

pub const GATES: i32 = 2;
pub const ACTIVATED: &str = "activated";
pub const CANDIDATE: &str = "candidate";
pub const LEFT_OUT_SINCE: &str = "a session or turn behind its evidence is left out since";
const CHANGED_SINCE: &str = "it was changed after it was stored";
const NEWEST_THAT_MAY_RUN: &str = "SELECT f.id FROM memory.lesson_selection_fits f
     WHERE f.id = ANY($1) AND f.taken_back_at IS NULL
       AND NOT memory.lesson_fit_sees_excluded(f.id)
     ORDER BY f.id DESC LIMIT 1";
const STANDING: &str = "SELECT f.id, f.known_at, f.model,
           f.model_digest = decisions.learning_text_digest(f.model::text) AS is_intact
      FROM memory.lesson_selection_fits f
     WHERE f.decision = $1 AND f.taken_back_at IS NULL AND f.feature_version = $2 AND f.gates = $3
     ORDER BY f.id DESC";

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct StoredFit {
    pub id: i64,
    pub known_at: DateTime<Utc>,
    pub model: Value,
    pub is_intact: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnusableFit {
    pub fit_id: i64,
    pub fault: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct InForce {
    pub fit: Option<ActiveSelection>,
    pub passed_over: Vec<UnusableFit>,
}

impl StoredFit {
    pub fn read(self) -> Result<ActiveSelection, UnusableFit> {
        let model = if self.is_intact {
            usable(self.model)
        } else {
            Err(CHANGED_SINCE.to_owned())
        };
        match model {
            Ok(model) => Ok(ActiveSelection {
                fit_id: self.id,
                learnt_until: self.known_at,
                model,
            }),
            Err(fault) => Err(UnusableFit {
                fit_id: self.id,
                fault,
            }),
        }
    }
}

pub async fn standing(
    db: impl PgExecutor<'_>,
    decision: &str,
) -> Result<Vec<StoredFit>, PersistError> {
    Ok(sqlx::query_as(STANDING)
        .bind(decision)
        .bind(FEATURE_VERSION)
        .bind(GATES)
        .fetch_all(db)
        .await?)
}

pub async fn in_force(pool: &PgPool) -> Result<InForce, PersistError> {
    newest_that_may_run(pool, ACTIVATED).await
}

pub async fn on_trial(pool: &PgPool) -> Result<InForce, PersistError> {
    newest_that_may_run(pool, CANDIDATE).await
}

async fn newest_that_may_run(pool: &PgPool, decision: &str) -> Result<InForce, PersistError> {
    let mut sound = Vec::new();
    let mut passed_over = Vec::new();
    for stored in standing(pool, decision).await? {
        match stored.read() {
            Ok(fit) => sound.push(fit),
            Err(damaged) => passed_over.push(damaged),
        }
    }
    let ids: Vec<i64> = sound.iter().map(|fit| fit.fit_id).collect();
    let newest: Option<i64> = if ids.is_empty() {
        None
    } else {
        sqlx::query_scalar(NEWEST_THAT_MAY_RUN)
            .bind(&ids)
            .fetch_optional(pool)
            .await?
    };
    let refused = ids
        .into_iter()
        .filter(|id| newest.is_none_or(|newest| *id > newest));
    passed_over.extend(refused.map(|fit_id| UnusableFit {
        fit_id,
        fault: LEFT_OUT_SINCE.to_owned(),
    }));
    passed_over.sort_by_key(|one| std::cmp::Reverse(one.fit_id));
    let fit = newest.and_then(|id| sound.into_iter().find(|fit| fit.fit_id == id));
    Ok(InForce { fit, passed_over })
}
