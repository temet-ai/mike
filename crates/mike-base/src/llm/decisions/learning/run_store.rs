use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::PgConnection;

use super::compare::Comparison;
use super::model::{FORMAT, Model};
use super::policy::Policy;
use super::study::{Decision, Study};
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, sqlx::FromRow)]
pub struct Asked {
    pub point: String,
    pub variant: String,
    pub axis: String,
    pub newest_example: i64,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct LastRun {
    pub manifest_digest: String,
    pub groups: i64,
    pub held_back: bool,
    pub timing_wait: Option<Value>,
    pub finished_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InForce {
    pub artifact_id: i64,
    pub fallback_id: Option<i64>,
    pub activated_at: DateTime<Utc>,
    pub model: Option<Model>,
    pub learned_from: Vec<i64>,
    pub test: Option<Comparison>,
    pub corrupt_on: i64,
    pub proof_changed: bool,
}

#[derive(sqlx::FromRow)]
struct InForceRow {
    artifact_id: i64,
    fallback_id: Option<i64>,
    activated_at: DateTime<Utc>,
    model: Value,
    learned_from: Option<Vec<i64>>,
    test: Option<Value>,
    corrupt_on: i64,
    proof_changed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    Better,
    Faster,
    WorseInUse,
    Unreadable,
    EvidenceWithdrawn,
    ByHand,
}

impl Cause {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Better => "better",
            Self::Faster => "faster",
            Self::WorseInUse => "worse_in_use",
            Self::Unreadable => "unreadable",
            Self::EvidenceWithdrawn => "evidence_withdrawn",
            Self::ByHand => "by_hand",
        }
    }
}

pub struct Change<'a> {
    pub expected: Option<i64>,
    pub to: Option<i64>,
    pub cause: Cause,
    pub reason: &'a str,
    pub run_id: Option<i64>,
}

pub async fn questions(persist: &PersistHandle) -> Result<Vec<Asked>, PersistError> {
    crate::metrics::time_db("learning_questions", async {
        Ok(sqlx::query_as(include_str!("sql/questions.sql"))
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

pub async fn policy(persist: &PersistHandle, asked: &Asked) -> Result<Policy, PersistError> {
    crate::metrics::time_db("learning_policy", async {
        let found: Option<Policy> = sqlx::query_as(
            "SELECT min_gain, protected, critical, never_wrongly, error_costs, cutoffs, whole_call, min_test_groups, min_class_examples,
                    min_confidence, speed_margin
               FROM decisions.learning_policies
              WHERE point = $1 AND axis IN ($2, '*')
              ORDER BY axis = '*'
              LIMIT 1",
        )
        .bind(&asked.point)
        .bind(&asked.axis)
        .fetch_optional(persist.pool())
        .await?;
        Ok(found.unwrap_or_default())
    })
    .await
}

// A new split or admission rule gets an immediate pass over existing
// evidence. Earlier looks still count when we test a proposed change.
pub const LEARNER_VERSION: i32 = 3;

pub async fn last_run(
    persist: &PersistHandle,
    asked: &Asked,
) -> Result<Option<LastRun>, PersistError> {
    crate::metrics::time_db("learning_last_run", async {
        Ok(sqlx::query_as(
            "SELECT manifest_digest, coalesce((counts ->> 'groups')::bigint, 0) AS groups,
                    metrics ? 'held_back' AS held_back, metrics->'timing_wait' AS timing_wait, finished_at
               FROM decisions.learning_runs
              WHERE point = $1 AND variant = $2 AND axis = $3
                AND metrics -> 'learner_version' = to_jsonb($4::integer)
              ORDER BY id DESC
              LIMIT 1",
        )
        .bind(&asked.point)
        .bind(&asked.variant)
        .bind(&asked.axis)
        .bind(LEARNER_VERSION)
        .fetch_optional(persist.pool())
        .await?)
    })
    .await
}

pub(super) async fn has_lost_a_case(
    persist: &PersistHandle,
    asked: &Asked,
    good: &BTreeSet<i64>,
) -> Result<bool, PersistError> {
    let used: Option<Vec<i64>> = crate::metrics::time_db("learning_compared_cases", async {
        Ok::<_, PersistError>(
            sqlx::query_scalar(
                "SELECT train_ids || calibration_ids || test_ids
                   FROM decisions.learning_runs
                  WHERE point = $1 AND variant = $2 AND axis = $3
                    AND metrics -> 'learner_version' = to_jsonb($4::integer)
                  ORDER BY id DESC
                  LIMIT 1",
            )
            .bind(&asked.point)
            .bind(&asked.variant)
            .bind(&asked.axis)
            .bind(LEARNER_VERSION)
            .fetch_optional(persist.pool())
            .await?,
        )
    })
    .await?;
    Ok(used.is_some_and(|used| used.iter().any(|id| !good.contains(id))))
}

pub async fn earlier_looks(
    persist: &PersistHandle,
    asked: &Asked,
    test_ids: &[i64],
    manifest_digest: &str,
) -> Result<usize, PersistError> {
    crate::metrics::time_db("learning_earlier_looks", async {
        let looks: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM decisions.learning_runs
              WHERE point = $1 AND variant = $2 AND axis = $3
                AND test_ids && $4
                AND manifest_digest <> $5
                AND (metrics #>> '{compared,pairs}')::bigint > 0",
        )
        .bind(&asked.point)
        .bind(&asked.variant)
        .bind(&asked.axis)
        .bind(test_ids)
        .bind(manifest_digest)
        .fetch_one(persist.pool())
        .await?;
        Ok(usize::try_from(looks).unwrap_or(0))
    })
    .await
}

pub async fn in_force(
    persist: &PersistHandle,
    asked: &Asked,
) -> Result<Option<InForce>, PersistError> {
    crate::metrics::time_db("learning_in_force_of", async {
        let row: Option<InForceRow> = sqlx::query_as(include_str!("sql/in_force.sql"))
            .bind(&asked.point)
            .bind(&asked.variant)
            .bind(&asked.axis)
            .fetch_optional(persist.pool())
            .await?;
        Ok(row.map(|row| InForce {
            artifact_id: row.artifact_id,
            fallback_id: row.fallback_id,
            activated_at: row.activated_at,
            model: serde_json::from_value(row.model).ok(),
            learned_from: row.learned_from.unwrap_or_default(),
            test: row.test.and_then(|test| serde_json::from_value(test).ok()),
            corrupt_on: row.corrupt_on,
            proof_changed: row.proof_changed,
        }))
    })
    .await
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Applied {
    pub item_key: String,
    pub answer: String,
    pub acted_on: Option<String>,
}

pub async fn applied(
    persist: &PersistHandle,
    asked: &Asked,
    artifact_id: i64,
    whole_call: bool,
) -> Result<Vec<Applied>, PersistError> {
    crate::metrics::time_db("learning_applied", async {
        Ok(sqlx::query_as(include_str!("sql/applied.sql"))
            .bind(artifact_id)
            .bind(&asked.point)
            .bind(&asked.variant)
            .bind(&asked.axis)
            .bind(whole_call)
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

pub async fn is_used_live(persist: &PersistHandle, asked: &Asked) -> Result<bool, PersistError> {
    crate::metrics::time_db("learning_is_used_live", async {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (
                SELECT 1
                  FROM decisions.opportunities o
                  JOIN decisions.items i ON i.opportunity_id = o.id
                  JOIN decisions.effects e ON e.item_id = i.id
                  JOIN decisions.attempts a ON a.id = e.attempt_id
                 WHERE o.point = $1 AND o.variant = $2 AND i.axis = $3
                   AND o.mode = 'on' AND o.origin = 'live' AND o.eligibility = 'eligible'
                   AND i.left_out_by IS NULL
                   AND a.role = 'active' AND a.outcome = 'answered'
                   AND (e.overridden_by IS NULL OR e.overridden_by IN ('operator', 'review_label'))
                   AND e.status IN ('delivered', 'no_action')
                   AND o.first_asked_at > now() - interval '14 days')",
        )
        .bind(&asked.point)
        .bind(&asked.variant)
        .bind(&asked.axis)
        .fetch_one(persist.pool())
        .await?)
    })
    .await
}

#[derive(sqlx::FromRow)]
pub struct Earlier {
    pub digest: String,
    pub model: Value,
    pub learned_from: Option<Vec<i64>>,
    pub was_taken_out: bool,
    pub proof_changed: bool,
}

pub async fn earlier(
    persist: &PersistHandle,
    artifact_id: i64,
) -> Result<Option<Earlier>, PersistError> {
    crate::metrics::time_db("learning_earlier_model", async {
        Ok(sqlx::query_as(include_str!("sql/earlier.sql"))
            .bind(artifact_id)
            .fetch_optional(persist.pool())
            .await?)
    })
    .await
}

pub async fn stands(persist: &PersistHandle, artifact_id: i64) -> Result<bool, PersistError> {
    crate::metrics::time_db("learning_model_stands", async {
        Ok(
            sqlx::query_scalar("SELECT decisions.learning_artifact_stands($1)")
                .bind(artifact_id)
                .fetch_one(persist.pool())
                .await?,
        )
    })
    .await
}

pub async fn is_taken_out_by_hand(
    persist: &PersistHandle,
    asked: &Asked,
) -> Result<bool, PersistError> {
    crate::metrics::time_db("learning_taken_out_by_hand", async {
        let newest: Option<bool> = sqlx::query_scalar(
            "SELECT cause = 'by_hand' AND artifact_id IS NULL
               FROM decisions.learning_activations
              WHERE point = $1 AND variant = $2 AND axis = $3
              ORDER BY id DESC
              LIMIT 1",
        )
        .bind(&asked.point)
        .bind(&asked.variant)
        .bind(&asked.axis)
        .fetch_optional(persist.pool())
        .await?;
        Ok(newest.unwrap_or(false))
    })
    .await
}

async fn hold(connection: &mut PgConnection, asked: &Asked) -> Result<(), PersistError> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!(
            "mike:learning_activation:{}:{}:{}",
            asked.point, asked.variant, asked.axis
        ))
        .execute(connection)
        .await?;
    Ok(())
}

async fn changed(
    connection: &mut PgConnection,
    asked: &Asked,
    change: &Change<'_>,
) -> Result<bool, PersistError> {
    let written = sqlx::query(
        "INSERT INTO decisions.learning_activations
                (point, variant, axis, artifact_id, previous_id, cause, reason, run_id)
         SELECT $1, $2, $3, $4, $5, $6, $7, $8
          WHERE $5 IS NOT DISTINCT FROM (
                SELECT f.artifact_id FROM decisions.learning_in_force f
                 WHERE f.point = $1 AND f.variant = $2 AND f.axis = $3)
            AND $4 IS DISTINCT FROM $5
            AND ($4 IS NULL OR (decisions.learning_artifact_stands($4)
                                 AND ($6 = 'by_hand' OR NOT decisions.learning_proof_changed($4))))",
    )
    .bind(&asked.point)
    .bind(&asked.variant)
    .bind(&asked.axis)
    .bind(change.to)
    .bind(change.expected)
    .bind(change.cause.as_str())
    .bind(change.reason)
    .bind(change.run_id)
    .execute(connection)
    .await?;
    Ok(written.rows_affected() > 0)
}

pub async fn change_in_force(
    persist: &PersistHandle,
    asked: &Asked,
    change: &Change<'_>,
) -> Result<bool, PersistError> {
    crate::metrics::time_db("learning_change_in_force", async {
        let mut tx = persist.pool().begin().await?;
        hold(&mut tx, asked).await?;
        let changed = changed(&mut tx, asked, change).await?;
        tx.commit().await?;
        Ok(changed)
    })
    .await
}

async fn insert_artifact(
    connection: &mut PgConnection,
    asked: &Asked,
    model: &Model,
) -> Result<i64, PersistError> {
    Ok(sqlx::query_scalar(
        "INSERT INTO decisions.learning_artifacts (point, variant, axis, digest, format, model)
         VALUES ($1, $2, $3, $4, $5, $6)
         RETURNING id",
    )
    .bind(&asked.point)
    .bind(&asked.variant)
    .bind(&asked.axis)
    .bind(model.digest())
    .bind(FORMAT)
    .bind(serde_json::to_value(model)?)
    .fetch_one(connection)
    .await?)
}

pub struct Finished<'a> {
    pub study: &'a Study,
    pub policy: &'a Policy,
    pub compared_with: Option<i64>,
    pub in_force: Option<i64>,
    pub started_at: DateTime<Utc>,
}

pub async fn record(
    persist: &PersistHandle,
    asked: &Asked,
    finished: &Finished<'_>,
) -> Result<(i64, bool), PersistError> {
    let study = finished.study;
    if !super::speed::approved(asked, persist.host_machine(), study, finished.policy) {
        return Err(PersistError::DataInvariant(
            "automatic promotion needs a matched timing comparison".into(),
        ));
    }
    let cause = match study.decision {
        Decision::Better => Some(Cause::Better),
        Decision::Faster => Some(Cause::Faster),
        Decision::Kept | Decision::Insufficient => None,
    };
    crate::metrics::time_db("learning_record_run", async {
        let mut tx = persist.pool().begin().await?;
        hold(&mut tx, asked).await?;
        let artifact_id = match &study.model {
            Some(model) => Some(insert_artifact(&mut tx, asked, model).await?),
            None => None,
        };
        let run_id: i64 = sqlx::query_scalar(include_str!("sql/insert_run.sql"))
            .bind(&asked.point)
            .bind(&asked.variant)
            .bind(&asked.axis)
            .bind(&study.manifest_digest)
            .bind(&study.train_ids)
            .bind(&study.calibration_ids)
            .bind(&study.test_ids)
            .bind(&study.reserved_ids)
            .bind(&study.windows)
            .bind(&study.counts)
            .bind(serde_json::to_value(finished.policy)?)
            .bind(&study.metrics)
            .bind(match study.decision {
                Decision::Better | Decision::Faster => "activated",
                Decision::Kept => "kept",
                Decision::Insufficient => "insufficient",
            })
            .bind(&study.reason)
            .bind(artifact_id)
            .bind(finished.compared_with)
            .bind(crate::change_log::current_build().sha)
            .bind(persist.host_machine())
            .bind(finished.started_at)
            .fetch_one(&mut *tx)
            .await?;
        let activated = match cause {
            Some(cause) => {
                let change = Change {
                    expected: finished.in_force,
                    to: artifact_id,
                    cause,
                    reason: &study.reason,
                    run_id: Some(run_id),
                };
                changed(&mut tx, asked, &change).await?
            }
            None => false,
        };
        if cause.is_some() && !activated {
            return Err(PersistError::DataInvariant(format!(
                "the model in force at {} changed during a fit, or something it learned from no longer stands; nothing was stored",
                asked.point
            )));
        }
        tx.commit().await?;
        Ok((run_id, activated))
    })
    .await
}
