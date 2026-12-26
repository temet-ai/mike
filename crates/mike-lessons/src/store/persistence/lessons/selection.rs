use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Value, json};

use crate::lesson_cache::selection_check::usable;
use crate::lesson_cache::selection_model::{ActiveSelection, FEATURE_VERSION};
use crate::lesson_use::evidence::{Basis, Evidence, LeftOutCase, ReceiptRow, Rewrite, Supply};
use crate::lesson_use::ledger::LessonRecord;
use crate::lesson_use::standing::{Learnt, Retired, Standing};
use crate::store::persistence::PersistError;
use crate::store::persistence::lesson_fits::{
    ACTIVATED, CANDIDATE, GATES, InForce, LEFT_OUT_SINCE, UnusableFit, in_force, on_trial, standing,
};

const SUPPLIES: &str = include_str!("selection_supplies.sql");
const RECEIPTS: &str = include_str!("selection_receipts.sql");
const REWRITES: &str = include_str!("selection_rewrites.sql");
const LEFT_OUT: &str = include_str!("selection_left_out.sql");
const REACHED_BY_AN_EXCLUSION: &str = "SELECT f.id FROM memory.lesson_selection_fits f
                                        WHERE f.decision IN ('activated', 'candidate')
                                          AND f.taken_back_at IS NULL
                                          AND memory.lesson_fit_sees_excluded(f.id)
                                        ORDER BY f.id";
const HELD_TO_OLDER_PROOFS: &str = "SELECT f.id FROM memory.lesson_selection_fits f
                                     WHERE f.decision IN ('activated', 'candidate')
                                       AND f.taken_back_at IS NULL AND f.gates < $1
                                     ORDER BY f.id";
const EXCLUSIONS_IN_FORCE: &str = "SELECT coalesce(array_agg(x.id ORDER BY x.id), '{}')
                                     FROM eval.population_exclusions x
                                    WHERE x.withdrawn_at IS NULL";
const REPLACE_RECORDS: &str = include_str!("replace_receipt_records.sql");
const NEWEST_RECEIPT: &str = "SELECT greatest(
           (SELECT max(recorded_at) FROM decisions.lesson_receipt_log),
           (SELECT max(hand_checked_at) FROM memory.supplied_item_verdicts))";
const EVIDENCE_MARK: &str = "SELECT concat_ws('|',
           (SELECT concat(count(*), ',', max(recorded_at)) FROM decisions.lesson_receipt_log),
           (SELECT concat(count(hand_verdict), ',', max(hand_checked_at))
              FROM memory.supplied_item_verdicts),
           (SELECT concat(count(*), ',', max(reserved_at)) FROM decisions.learning_reserved_groups),
           (SELECT concat(count(*), ',', max(id), ',', count(withdrawn_at), ',', max(withdrawn_at))
              FROM eval.population_exclusions),
           (SELECT concat(count(*), ',', sum(revision)) FROM memory.lessons WHERE revision > 1))";
const REWORDED: &str = "SELECT id, revision FROM memory.lessons WHERE revision > 1";
const HISTORY_STANDS: &str = "SELECT coalesce((
           SELECT NOT memory.lesson_receipts_see_excluded(b.known_at, b.exclusions_known)
             FROM memory.lesson_receipt_basis b), false)";
const LEARNT_FROM: &str = "SELECT fit_id, item_id, family_id, revision, applied, used
                             FROM memory.lesson_selection_evidence WHERE fit_id = ANY($1)";
const KEEP_LEARNT_FROM: &str = "INSERT INTO memory.lesson_selection_evidence
                                       (fit_id, item_id, family_id, revision, applied, used)
                                SELECT $1, u.*
                                  FROM unnest($2::bigint[], $3::bigint[], $4::integer[],
                                              $5::boolean[], $6::boolean[]) AS u";
const FIT_CHANGED: &str = "SELECT pg_notify('mike.config_changed', 'lesson_selection_fits')";
const NEWEST_FIT: &str = "SELECT fitted_at, known_at, manifest,
                                 decision = 'candidate' AND taken_back_at IS NULL
                                 AND gates = $2 AS on_trial
                            FROM memory.lesson_selection_fits
                           WHERE feature_version = $1 ORDER BY id DESC LIMIT 1";
const FITS: &str = "SELECT id, fitted_at, known_at, feature_version, manifest, decision, reason,
                           compared_with_id, model, report, taken_back_at, taken_back_why,
                           taken_back_by, waits_for, confirmed_at
                      FROM memory.lesson_selection_fits ORDER BY id DESC LIMIT $1";
const STORE_FIT: &str = "INSERT INTO memory.lesson_selection_fits
                                (known_at, feature_version, manifest, decision, reason,
                                 compared_with_id, model, report, exclusions_known, gates)
                         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
                         RETURNING id";
const TAKE_BACK: &str = "UPDATE memory.lesson_selection_fits f
                            SET taken_back_at = now(), taken_back_why = gone.why,
                                taken_back_by = $3
                           FROM unnest($1::bigint[], $2::text[]) AS gone(id, why)
                          WHERE f.id = gone.id AND f.decision IN ('activated', 'candidate')
                            AND f.taken_back_at IS NULL";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct NewestFit {
    pub fitted_at: DateTime<Utc>,
    pub known_at: DateTime<Utc>,
    pub manifest: String,
    pub on_trial: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct KeptFit {
    pub id: i64,
    pub fitted_at: DateTime<Utc>,
    pub known_at: DateTime<Utc>,
    pub feature_version: i32,
    pub manifest: String,
    pub decision: String,
    pub reason: String,
    pub compared_with_id: Option<i64>,
    pub model: Option<Value>,
    pub report: Value,
    pub taken_back_at: Option<DateTime<Utc>>,
    pub taken_back_why: Option<String>,
    pub taken_back_by: Option<String>,
    pub waits_for: Option<String>,
    pub confirmed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TakenBackBy {
    Mike,
    Operator,
}

impl TakenBackBy {
    fn code(self) -> &'static str {
        match self {
            Self::Mike => "mike",
            Self::Operator => "operator",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FitRow {
    pub known_at: DateTime<Utc>,
    pub manifest: String,
    pub decision: &'static str,
    pub reason: String,
    pub compared_with: Option<i64>,
    pub model: Option<Value>,
    pub report: Value,
    pub retired: Vec<Retired>,
    pub learnt_from: Vec<Learnt>,
    pub exclusions_known: Vec<i64>,
}

const FIRST_WORDS: i32 = 1;
const KEPT_WHAT_RUNS: &str = "kept_what_runs";
const NOT_PROVEN_AS_ASKED_NOW: &str =
    "it came in force without the proofs on new sessions and real prompts that are asked for now";

fn record_row(lesson: &LessonRecord, reworded: &HashMap<i64, i32>) -> Value {
    let revision = reworded.get(&lesson.lesson_id).copied();
    let (record, situation) = (lesson.record, &lesson.situation);
    json!({
        "lesson_id": lesson.lesson_id,
        "judged": record.judged,
        "applicable": record.applicable,
        "told": record.told,
        "used": record.used,
        "applied_mean": situation.applied_mean,
        "applied_n": situation.applied_n,
        "beside_mean": situation.beside_mean,
        "beside_n": situation.beside_n,
        "lesson_revision": revision.unwrap_or(FIRST_WORDS),
    })
}

type LearntRow = (i64, i64, i64, i32, Option<bool>, Option<bool>);

pub(super) async fn take_back(
    db: &mut sqlx::PgConnection,
    retired: &[Retired],
    by: TakenBackBy,
) -> Result<u64, PersistError> {
    if retired.is_empty() {
        return Ok(0);
    }
    let ids: Vec<i64> = retired.iter().map(|one| one.fit_id).collect();
    let reasons: Vec<&str> = retired.iter().map(|one| one.why.as_str()).collect();
    let done = sqlx::query(TAKE_BACK)
        .bind(ids)
        .bind(reasons)
        .bind(by.code())
        .execute(db)
        .await?;
    Ok(done.rows_affected())
}

async fn reached_by_an_exclusion(
    db: &mut sqlx::PgConnection,
) -> Result<Vec<Retired>, PersistError> {
    let fits: Vec<i64> = sqlx::query_scalar(REACHED_BY_AN_EXCLUSION)
        .fetch_all(db)
        .await?;
    let out = |fit_id| Retired {
        fit_id,
        why: LEFT_OUT_SINCE.to_owned(),
    };
    Ok(fits.into_iter().map(out).collect())
}

async fn damaged(db: &mut sqlx::PgConnection) -> Result<Vec<Retired>, PersistError> {
    let mut stored = standing(&mut *db, ACTIVATED).await?;
    stored.extend(standing(&mut *db, CANDIDATE).await?);
    let out = |UnusableFit { fit_id, fault }| Retired {
        fit_id,
        why: format!("its stored model cannot be used: {fault}"),
    };
    Ok(stored
        .into_iter()
        .filter_map(|fit| fit.read().err())
        .map(out)
        .collect())
}

async fn held_to_older_proofs(db: &mut sqlx::PgConnection) -> Result<Vec<Retired>, PersistError> {
    let fits: Vec<i64> = sqlx::query_scalar(HELD_TO_OLDER_PROOFS)
        .bind(GATES)
        .fetch_all(db)
        .await?;
    let out = |fit_id| Retired {
        fit_id,
        why: NOT_PROVEN_AS_ASKED_NOW.to_owned(),
    };
    Ok(fits.into_iter().map(out).collect())
}

pub(super) async fn cannot_run(db: &mut sqlx::PgConnection) -> Result<Vec<Retired>, PersistError> {
    let mut out = reached_by_an_exclusion(db).await?;
    out.extend(held_to_older_proofs(db).await?);
    out.extend(damaged(db).await?);
    let mut known = HashSet::new();
    out.retain(|one| known.insert(one.fit_id));
    Ok(out)
}

pub(super) async fn tell_every_machine(db: &mut sqlx::PgConnection) -> Result<(), PersistError> {
    sqlx::query(FIT_CHANGED).execute(db).await?;
    Ok(())
}

fn as_it_may_be_stored(fit: &FitRow) -> (&'static str, String) {
    let model = fit.model.clone().filter(|_| fit.decision == CANDIDATE);
    match model.map(usable) {
        Some(Err(fault)) => {
            tracing::error!(%fault, "lesson selection: a new model cannot be used and is not tried");
            (
                KEPT_WHAT_RUNS,
                format!("the new model cannot be used: {fault}"),
            )
        }
        _ => (fit.decision, fit.reason.clone()),
    }
}

fn told(found: InForce) -> Option<ActiveSelection> {
    for UnusableFit { fit_id, fault } in &found.passed_over {
        tracing::warn!(
            fit_id,
            %fault,
            "lesson selection: a fit is passed over until the next pass takes it back"
        );
    }
    found.fit
}

async fn with_what_it_learnt_from(
    pool: &sqlx::PgPool,
    fits: Vec<ActiveSelection>,
) -> Result<Vec<Standing>, PersistError> {
    let ids: Vec<i64> = fits.iter().map(|fit| fit.fit_id).collect();
    let learnt: Vec<LearntRow> = sqlx::query_as(LEARNT_FROM)
        .bind(&ids)
        .fetch_all(pool)
        .await?;
    let mut by_fit: HashMap<i64, Vec<Learnt>> = HashMap::new();
    for (fit_id, item_id, family_id, revision, applied, used) in learnt {
        by_fit.entry(fit_id).or_default().push(Learnt {
            item_id,
            family_id,
            revision,
            applied,
            used,
        });
    }
    let with_its_cases = |fit: ActiveSelection| Standing {
        learnt_from: by_fit.remove(&fit.fit_id).unwrap_or_default(),
        fit,
    };
    Ok(fits.into_iter().map(with_its_cases).collect())
}

async fn keep_learnt_from(
    db: &mut sqlx::PgConnection,
    fit_id: i64,
    learnt: &[Learnt],
) -> Result<(), PersistError> {
    let items: Vec<i64> = learnt.iter().map(|one| one.item_id).collect();
    let families: Vec<i64> = learnt.iter().map(|one| one.family_id).collect();
    let revisions: Vec<i32> = learnt.iter().map(|one| one.revision).collect();
    let applied: Vec<Option<bool>> = learnt.iter().map(|one| one.applied).collect();
    let used: Vec<Option<bool>> = learnt.iter().map(|one| one.used).collect();
    sqlx::query(KEEP_LEARNT_FROM)
        .bind(fit_id)
        .bind(items)
        .bind(families)
        .bind(revisions)
        .bind(applied)
        .bind(used)
        .execute(db)
        .await?;
    Ok(())
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn selection_evidence(
        self,
        known_at: DateTime<Utc>,
        (embedder_key, model): (&str, &str),
    ) -> Result<Evidence, PersistError> {
        crate::metrics::time_db("selection_evidence", async move {
            let mut snapshot = self.pool().begin().await?;
            sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
                .execute(&mut *snapshot)
                .await?;
            let evidence = Evidence {
                supplies: sqlx::query_as::<_, Supply>(SUPPLIES)
                    .bind(known_at)
                    .bind(embedder_key)
                    .bind(model)
                    .fetch_all(&mut *snapshot)
                    .await?,
                receipts: sqlx::query_as::<_, ReceiptRow>(RECEIPTS)
                    .bind(known_at)
                    .fetch_all(&mut *snapshot)
                    .await?,
                rewrites: sqlx::query_as::<_, Rewrite>(REWRITES)
                    .bind(known_at)
                    .fetch_all(&mut *snapshot)
                    .await?,
                basis: Basis {
                    exclusions: sqlx::query_scalar(EXCLUSIONS_IN_FORCE)
                        .fetch_one(&mut *snapshot)
                        .await?,
                    reworded: sqlx::query_as(REWORDED).fetch_all(&mut *snapshot).await?,
                },
                left_out: sqlx::query_as::<_, LeftOutCase>(LEFT_OUT)
                    .bind(known_at)
                    .fetch_all(&mut *snapshot)
                    .await?,
            };
            snapshot.commit().await?;
            Ok(evidence)
        })
        .await
    }

    pub async fn newest_lesson_receipt_at(self) -> Result<Option<DateTime<Utc>>, PersistError> {
        Ok(sqlx::query_scalar(NEWEST_RECEIPT)
            .fetch_one(self.pool())
            .await?)
    }

    pub async fn selection_evidence_mark(self) -> Result<String, PersistError> {
        crate::metrics::time_db("selection_evidence_mark", async move {
            Ok(sqlx::query_scalar(EVIDENCE_MARK)
                .fetch_one(self.pool())
                .await?)
        })
        .await
    }

    pub async fn replace_lesson_receipt_records(
        self,
        records: &[LessonRecord],
        known_at: DateTime<Utc>,
        model: &str,
        basis: &Basis,
    ) -> Result<u64, PersistError> {
        let reworded: HashMap<i64, i32> = basis.reworded.iter().copied().collect();
        let rows: Vec<Value> = records
            .iter()
            .map(|lesson| record_row(lesson, &reworded))
            .collect();
        crate::metrics::time_db("replace_lesson_receipt_records", async move {
            let done = sqlx::query(REPLACE_RECORDS)
                .bind(Value::Array(rows))
                .bind(known_at)
                .bind(model)
                .bind(&basis.exclusions)
                .execute(self.pool())
                .await?;
            Ok(done.rows_affected())
        })
        .await
    }

    pub async fn lesson_history_stands(self) -> Result<bool, PersistError> {
        crate::metrics::time_db("lesson_history_stands", async move {
            Ok(sqlx::query_scalar(HISTORY_STANDS)
                .fetch_one(self.pool())
                .await?)
        })
        .await
    }

    pub async fn newest_selection_fit(self) -> Result<Option<NewestFit>, PersistError> {
        Ok(sqlx::query_as(NEWEST_FIT)
            .bind(FEATURE_VERSION)
            .bind(GATES)
            .fetch_optional(self.pool())
            .await?)
    }

    pub async fn selection_fits(self, limit: i64) -> Result<Vec<KeptFit>, PersistError> {
        crate::metrics::time_db("selection_fits", async move {
            Ok(sqlx::query_as(FITS)
                .bind(limit)
                .fetch_all(self.pool())
                .await?)
        })
        .await
    }

    pub async fn selection_in_force(self) -> Result<Option<ActiveSelection>, PersistError> {
        let found = crate::metrics::time_db("selection_in_force", in_force(self.pool())).await?;
        Ok(told(found))
    }

    pub async fn selection_on_trial(self) -> Result<Option<ActiveSelection>, PersistError> {
        let found = crate::metrics::time_db("selection_on_trial", on_trial(self.pool())).await?;
        Ok(told(found))
    }

    pub async fn standing_selections(self) -> Result<Vec<Standing>, PersistError> {
        crate::metrics::time_db("standing_selections", async move {
            let stored = standing(self.pool(), ACTIVATED).await?;
            let fits = stored.into_iter().filter_map(|fit| fit.read().ok());
            with_what_it_learnt_from(self.pool(), fits.collect()).await
        })
        .await
    }

    pub async fn candidate_on_trial(self) -> Result<Option<Standing>, PersistError> {
        let candidate = self.selection_on_trial().await?;
        let found = with_what_it_learnt_from(self.pool(), candidate.into_iter().collect()).await?;
        Ok(found.into_iter().next())
    }

    pub async fn store_selection_fit(self, fit: &FitRow) -> Result<i64, PersistError> {
        let (decision, reason) = as_it_may_be_stored(fit);
        let mut tx = self.pool().begin().await?;
        let id = sqlx::query_scalar(STORE_FIT)
            .bind(fit.known_at)
            .bind(FEATURE_VERSION)
            .bind(&fit.manifest)
            .bind(decision)
            .bind(reason)
            .bind(fit.compared_with)
            .bind(&fit.model)
            .bind(&fit.report)
            .bind(&fit.exclusions_known)
            .bind(GATES)
            .fetch_one(&mut *tx)
            .await?;
        take_back(&mut tx, &fit.retired, TakenBackBy::Mike).await?;
        let is_candidate = decision == CANDIDATE;
        if is_candidate {
            keep_learnt_from(&mut tx, id, &fit.learnt_from).await?;
        }
        let out = cannot_run(&mut tx).await?;
        take_back(&mut tx, &out, TakenBackBy::Mike).await?;
        if is_candidate || !fit.retired.is_empty() || !out.is_empty() {
            tell_every_machine(&mut tx).await?;
        }
        tx.commit().await?;
        Ok(id)
    }

    pub async fn fits_that_cannot_run(self) -> Result<Vec<Retired>, PersistError> {
        crate::metrics::time_db("fits_that_cannot_run", async move {
            let mut db = self.pool().acquire().await?;
            cannot_run(&mut db).await
        })
        .await
    }

    pub async fn take_back_selection_fits(
        self,
        retired: &[Retired],
        by: TakenBackBy,
    ) -> Result<bool, PersistError> {
        let mut tx = self.pool().begin().await?;
        let is_taken_back = take_back(&mut tx, retired, by).await? > 0;
        if is_taken_back {
            tell_every_machine(&mut tx).await?;
        }
        tx.commit().await?;
        Ok(is_taken_back)
    }
}

#[cfg(test)]
#[path = "selection_tests.rs"]
pub(super) mod selection_tests;

#[cfg(test)]
#[path = "selection_exclusion_tests.rs"]
mod selection_exclusion_tests;
