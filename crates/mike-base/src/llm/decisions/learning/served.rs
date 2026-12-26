use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, LazyLock};

use arc_swap::ArcSwap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::types::Json;

use super::cutoffs::Cutoffs;
use super::model::{FORMAT, Model, Told};
use crate::store::persistence::{PersistError, PersistHandle};

pub const NO_CUT_OFF_KNOWN: &str = "no_cut_off_known";
pub const CALLER_CUT_OFF: &str = "caller_cut_off";
pub const CALL_NOT_WHOLE: &str = "call_not_whole";
pub const NOT_SURE_ENOUGH: &str = "not_sure_enough";

type Question = (String, String, String);
type InForce = BTreeMap<Question, Arc<Served>>;

static IN_FORCE: LazyLock<ArcSwap<InForce>> = LazyLock::new(ArcSwap::default);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Served {
    pub point: String,
    pub variant: String,
    pub axis: String,
    pub artifact_id: i64,
    pub digest: String,
    pub model: Model,
    pub cutoffs_now: Option<Cutoffs>,
    #[serde(default)]
    pub whole_call: bool,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
struct Stored {
    point: String,
    variant: String,
    axis: String,
    artifact_id: i64,
    digest: String,
    format: i32,
    model: Value,
    cutoffs_now: Option<Json<Cutoffs>>,
    whole_call: bool,
    stands: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reloaded {
    pub in_force: usize,
    pub refused: usize,
    pub changed: bool,
}

struct Refused {
    status: &'static str,
    error: String,
}

impl Served {
    pub fn set_aside_by(&self, told: &Told) -> Option<&'static str> {
        if told.confidence < self.model.decides_from {
            return Some(NOT_SURE_ENOUGH);
        }
        if self.whole_call {
            return None;
        }
        let Some(now) = &self.cutoffs_now else {
            return Some(NO_CUT_OFF_KNOWN);
        };
        let reaches =
            self.model.reaches_the_caller(told) && now.lets_through(&told.answer, told.confidence);
        (!reaches).then_some(CALLER_CUT_OFF)
    }

    fn version(&self) -> String {
        let cutoffs = serde_json::to_string(&self.cutoffs_now).unwrap_or_default();
        let made_of = format!("{}:{cutoffs}:{}", self.digest, self.whole_call);
        hex::encode(Sha256::digest(made_of))
            .chars()
            .take(16)
            .collect()
    }

    fn question(&self) -> Question {
        (self.point.clone(), self.variant.clone(), self.axis.clone())
    }

    fn checked(self) -> Result<Self, Refused> {
        let corrupt = |error: String| Refused {
            status: "corrupt",
            error,
        };
        if let Some(fault) = self.model.fault() {
            return Err(corrupt(fault.to_owned()));
        }
        let digest = self.model.digest();
        if digest != self.digest {
            return Err(corrupt(format!("its digest is {digest}")));
        }
        Ok(self)
    }
}

impl Stored {
    fn question(&self) -> Question {
        (self.point.clone(), self.variant.clone(), self.axis.clone())
    }

    fn read(self) -> Result<Served, Refused> {
        if self.format > FORMAT {
            return Err(Refused {
                status: "too_new",
                error: format!("format {}, this mike reads {FORMAT}", self.format),
            });
        }
        let model = serde_json::from_value(self.model).map_err(|error| Refused {
            status: "corrupt",
            error: error.to_string(),
        })?;
        Served {
            point: self.point,
            variant: self.variant,
            axis: self.axis,
            artifact_id: self.artifact_id,
            digest: self.digest,
            model,
            cutoffs_now: self.cutoffs_now.map(|cutoffs| cutoffs.0),
            whole_call: self.whole_call,
        }
        .checked()
    }
}

pub fn served(point: &str, variant: &str, axis: &str) -> Option<Arc<Served>> {
    let in_force = IN_FORCE.load();
    if in_force.is_empty() {
        return None;
    }
    in_force
        .get(&(point.to_owned(), variant.to_owned(), axis.to_owned()))
        .cloned()
}

pub fn version(point: &str, variant: &str) -> Option<String> {
    let in_force = IN_FORCE.load();
    let versions: Vec<String> = in_force
        .values()
        .filter(|served| served.point == point && served.variant == variant)
        .map(|served| served.version())
        .collect();
    (!versions.is_empty()).then(|| versions.join("+"))
}

pub fn put_in_force(models: Vec<Served>) {
    let in_force = models
        .into_iter()
        .map(|served| (served.question(), Arc::new(served)))
        .collect();
    IN_FORCE.store(Arc::new(in_force));
}

async fn stored(persist: &PersistHandle) -> Result<Vec<Stored>, PersistError> {
    crate::metrics::time_db("learning_in_force", async {
        Ok(sqlx::query_as(
            "SELECT f.point, f.variant, f.axis, a.id AS artifact_id, a.digest, a.format, a.model,
                    p.cutoffs AS cutoffs_now, coalesce(p.whole_call, false) AS whole_call,
                    decisions.learning_artifact_stands(a.id) AS stands
               FROM decisions.learning_in_force f
               JOIN decisions.learning_artifacts a ON a.id = f.artifact_id
               LEFT JOIN LATERAL (
                    SELECT l.cutoffs, l.whole_call FROM decisions.learning_policies l
                     WHERE l.point = f.point AND l.axis IN (f.axis, '*')
                     ORDER BY l.axis = '*'
                     LIMIT 1) p ON true",
        )
        .fetch_all(persist.pool())
        .await?)
    })
    .await
}

#[derive(Serialize)]
struct Load {
    point: String,
    variant: String,
    axis: String,
    artifact_id: i64,
    status: &'static str,
    error: Option<String>,
}

async fn report(persist: &PersistHandle, loads: &[Load]) -> Result<(), PersistError> {
    let Some(machine) = persist.host_machine() else {
        return Ok(());
    };
    crate::metrics::time_db("learning_report_loads", async {
        sqlx::query(include_str!("sql/report_loads.sql"))
            .bind(machine)
            .bind(serde_json::to_value(loads)?)
            .execute(persist.pool())
            .await?;
        Ok(())
    })
    .await
}

pub async fn stop(persist: &PersistHandle) -> Result<(), PersistError> {
    if !IN_FORCE.load().is_empty() {
        put_in_force(Vec::new());
        report(persist, &[]).await?;
    }
    Ok(())
}

async fn still_stand(
    persist: &PersistHandle,
    before: &InForce,
) -> Result<BTreeSet<i64>, PersistError> {
    let ids: Vec<i64> = before.values().map(|served| served.artifact_id).collect();
    crate::metrics::time_db("learning_models_that_stand", async {
        let standing: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM unnest($1::bigint[]) AS loaded (id)
              WHERE decisions.learning_artifact_stands(id)",
        )
        .bind(ids)
        .fetch_all(persist.pool())
        .await?;
        Ok(standing.into_iter().collect())
    })
    .await
}

fn taken_up(stored: Vec<Stored>, last_good: &InForce) -> (InForce, Vec<Load>) {
    let mut after = InForce::new();
    let loads = stored
        .into_iter()
        .map(|row| {
            let question = row.question();
            let artifact_id = row.artifact_id;
            let (model, status, error) = match row.read() {
                Ok(served) => (Some(Arc::new(served)), "loaded", None),
                Err(refused) => {
                    let last_good = last_good.get(&question).cloned();
                    (last_good, refused.status, Some(refused.error))
                }
            };
            if let Some(model) = model {
                after.insert(question.clone(), model);
            }
            let (point, variant, axis) = question;
            Load {
                point,
                variant,
                axis,
                artifact_id,
                status,
                error,
            }
        })
        .collect();
    (after, loads)
}

fn warn_of_refused(loads: &[Load]) -> usize {
    let refused = loads.iter().filter(|load| load.error.is_some());
    refused
        .inspect(|load| {
            tracing::warn!(
                point = load.point,
                axis = load.axis,
                artifact_id = load.artifact_id,
                error = load.error,
                "decisions: a fitted model was refused"
            );
        })
        .count()
}

async fn read_and_checked(
    persist: &PersistHandle,
    before: &InForce,
) -> Result<(InForce, Vec<Load>), PersistError> {
    let (usable, revoked): (Vec<Stored>, Vec<Stored>) = stored(persist)
        .await?
        .into_iter()
        .partition(|row| row.stands);
    for row in &revoked {
        tracing::warn!(
            point = row.point,
            axis = row.axis,
            artifact_id = row.artifact_id,
            "decisions: a fitted model stays out, because something it learned from no longer stands"
        );
    }
    let standing = still_stand(persist, before).await?;
    let last_good = before
        .iter()
        .filter(|(_, served)| standing.contains(&served.artifact_id))
        .map(|(question, served)| (question.clone(), served.clone()))
        .collect();
    Ok(taken_up(usable, &last_good))
}

pub async fn reload(persist: &PersistHandle) -> Result<Reloaded, PersistError> {
    let before = IN_FORCE.load_full();
    let (after, loads) = read_and_checked(persist, &before)
        .await
        .inspect_err(|_| put_in_force(Vec::new()))?;
    let found = Reloaded {
        in_force: after.len(),
        refused: warn_of_refused(&loads),
        changed: *before != after,
    };
    if found.changed {
        IN_FORCE.store(Arc::new(after));
    }
    report(persist, &loads).await?;
    Ok(found)
}
