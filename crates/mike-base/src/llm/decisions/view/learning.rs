use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;

use crate::llm::decisions::DecisionStore;
use crate::llm::decisions::learning::only_compared::TRAINS_SEPARATELY;
use crate::store::persistence::PersistError;
use crate::store::persistence::lesson_fits::{InForce, UnusableFit, in_force};

const LESSONS: &str = "lesson_supply";

#[derive(Debug, Clone, Default, PartialEq, sqlx::FromRow)]
pub struct Learning {
    pub point: String,
    pub examples: i64,
    pub groups: i64,
    pub checked: i64,
    pub right: i64,
    pub last_fit_at: Option<DateTime<Utc>>,
    pub last_fit_decision: Option<String>,
    pub last_fit_reason: Option<String>,
    pub taken_out_why: Option<String>,
    #[sqlx(default)]
    pub unusable: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct Training {
    pub variant: String,
    pub axis: String,
    pub target: String,
    pub writer: String,
    pub source: String,
    pub observes: Option<String>,
    pub role: String,
    pub examples: i64,
    pub groups: i64,
    pub answered: i64,
    pub answered_right: i64,
    pub window_answered: i64,
    pub window_answered_right: i64,
    pub first_at: DateTime<Utc>,
    pub last_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct Source {
    pub axis: String,
    pub source: String,
    pub version: i32,
    pub writer: String,
    pub role: String,
    pub observes: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Terms {
    pub variant: String,
    pub axis: String,
    pub ranked: bool,
    pub groups: Option<i32>,
    pub per_answer: Option<i32>,
    pub has_run: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct Selected {
    #[serde(skip)]
    pub point: String,
    pub variant: String,
    pub axis: String,
    pub model: i64,
    pub digest: Option<String>,
    pub since: DateTime<Utc>,
    pub reason: String,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Served {
    pub point: String,
    pub variant: String,
    pub axis: String,
    pub machine: String,
    pub model: Option<i64>,
    pub served: i64,
    pub served_lately: i64,
    pub last_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct Fit {
    pub key: String,
    pub id: i64,
    pub variant: String,
    pub axis: String,
    pub at: DateTime<Utc>,
    pub manifest: String,
    pub decision: String,
    pub reason: String,
    pub windows: Value,
    pub counts: Value,
    pub metrics: Value,
    pub policy: Value,
    pub artifact_id: Option<i64>,
    pub compared_with: Option<i64>,
    pub code_version: Option<String>,
    pub train: Option<i32>,
    pub calibration: Option<i32>,
    pub test: Option<i32>,
    pub reserved: Option<i32>,
    #[sqlx(default)]
    pub unusable: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct Activation {
    pub key: String,
    pub id: i64,
    pub variant: String,
    pub axis: String,
    pub artifact_id: Option<i64>,
    pub previous_id: Option<i64>,
    pub cause: String,
    pub reason: String,
    pub run_id: Option<i64>,
    pub at: DateTime<Utc>,
    pub digest: Option<String>,
    pub in_force: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct Load {
    #[serde(skip)]
    pub point: String,
    pub machine: String,
    pub variant: String,
    pub axis: String,
    pub artifact_id: Option<i64>,
    pub digest: Option<String>,
    pub status: String,
    pub error: Option<String>,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Learned {
    pub training: Vec<Training>,
    pub sources: Vec<Source>,
    pub terms: Vec<Terms>,
    pub fits: Vec<Fit>,
    pub activations: Vec<Activation>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct InUse {
    pub selected: Vec<Selected>,
    pub loads: Vec<Load>,
    pub served: Vec<Served>,
}

fn with_what_is_wrong(mut fits: Vec<Fit>, passed_over: &[UnusableFit]) -> Vec<Fit> {
    for one in passed_over {
        let key = format!("lessons:{}", one.fit_id);
        if let Some(fit) = fits.iter_mut().find(|fit| fit.key == key) {
            fit.unusable = Some(one.fault.clone());
        }
    }
    fits
}

impl DecisionStore<'_> {
    pub async fn learning_by_point(
        &self,
        since: DateTime<Utc>,
        points: &[&str],
    ) -> Result<Vec<Learning>, PersistError> {
        let mut rows: Vec<Learning> = crate::metrics::time_db("decision_view_learning", async {
            Ok::<_, PersistError>(
                sqlx::query_as(include_str!("sql/learning.sql"))
                    .bind(since)
                    .bind(points)
                    .bind(TRAINS_SEPARATELY)
                    .fetch_all(self.0.pool())
                    .await?,
            )
        })
        .await?;
        let lessons = self.lesson_fits(points).await?;
        let passed_over = lessons
            .passed_over
            .first()
            .filter(|_| lessons.fit.is_none());
        if let Some(row) = rows.iter_mut().find(|row| row.point == LESSONS) {
            let fault = passed_over.map(|one| one.fault.clone());
            row.unusable = fault.filter(|_| row.taken_out_why.is_none());
        }
        Ok(rows)
    }

    async fn lesson_fits(&self, points: &[&str]) -> Result<InForce, PersistError> {
        if !points.contains(&LESSONS) {
            return Ok(InForce::default());
        }
        crate::metrics::time_db("decision_view_lesson_fits", in_force(self.0.pool())).await
    }

    async fn learned_rows<T>(
        &self,
        name: &'static str,
        sql: &'static str,
        point: &str,
    ) -> Result<Vec<T>, PersistError>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow> + Send + Unpin,
    {
        crate::metrics::time_db(name, async move {
            Ok(sqlx::query_as(sql)
                .bind(point)
                .fetch_all(self.0.pool())
                .await?)
        })
        .await
    }

    async fn fits_at(&self, point: &str) -> Result<Vec<Fit>, PersistError> {
        crate::metrics::time_db("decision_view_fits", async move {
            Ok(sqlx::query_as(include_str!("sql/fits.sql"))
                .bind(point)
                .bind(TRAINS_SEPARATELY)
                .fetch_all(self.0.pool())
                .await?)
        })
        .await
    }

    async fn changes_at(
        &self,
        point: &str,
        lesson_fit: Option<i64>,
    ) -> Result<Vec<Activation>, PersistError> {
        crate::metrics::time_db("decision_view_activations", async move {
            Ok(sqlx::query_as(include_str!("sql/activations.sql"))
                .bind(point)
                .bind(lesson_fit)
                .fetch_all(self.0.pool())
                .await?)
        })
        .await
    }

    pub async fn own_machine(&self) -> Result<Option<String>, PersistError> {
        let machine = self.0.host_machine();
        crate::metrics::time_db("decision_view_own_machine", async move {
            Ok(
                sqlx::query_scalar("SELECT name FROM projects.machines WHERE machine_uuid = $1")
                    .bind(machine)
                    .fetch_optional(self.0.pool())
                    .await?,
            )
        })
        .await
    }

    pub async fn fits_in_use(
        &self,
        (since, lately): (DateTime<Utc>, DateTime<Utc>),
        points: &[&str],
    ) -> Result<InUse, PersistError> {
        let lesson_fit = self.lesson_fits(points).await?.fit.map(|fit| fit.fit_id);
        crate::metrics::time_db("decision_view_fits_in_use", async move {
            let pool = self.0.pool();
            let (selected, loads, served) = tokio::try_join!(
                sqlx::query_as(include_str!("sql/selected.sql"))
                    .bind(points)
                    .bind(lesson_fit)
                    .fetch_all(pool),
                sqlx::query_as(include_str!("sql/loads.sql"))
                    .bind(points)
                    .fetch_all(pool),
                sqlx::query_as(include_str!("sql/served.sql"))
                    .bind(since)
                    .bind(lately)
                    .bind(points)
                    .fetch_all(pool),
            )?;
            Ok(InUse {
                selected,
                loads,
                served,
            })
        })
        .await
    }

    pub async fn learned_at(
        &self,
        point: &str,
        since: DateTime<Utc>,
    ) -> Result<Learned, PersistError> {
        let lessons = self.lesson_fits(&[point]).await?;
        let lesson_fit = lessons.fit.map(|fit| fit.fit_id);
        let (training, sources, terms, fits, activations) = tokio::try_join!(
            self.of_point(
                "decision_view_training",
                include_str!("sql/training.sql"),
                point,
                since
            ),
            self.learned_rows(
                "decision_view_sources",
                include_str!("sql/sources.sql"),
                point
            ),
            self.learned_rows("decision_view_needs", include_str!("sql/needs.sql"), point),
            self.fits_at(point),
            self.changes_at(point, lesson_fit),
        )?;
        Ok(Learned {
            training,
            sources,
            terms,
            fits: with_what_is_wrong(fits, &lessons.passed_over),
            activations,
        })
    }
}
