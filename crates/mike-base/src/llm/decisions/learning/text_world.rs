use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::cycle::{Step, Terms, learn_from_new_evidence};
use super::evidence_store::{Today, evidence};
use super::run_store::Asked;
use super::{NewExample, made_from};
use crate::settings::SettingsOverlay;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::seed::seed_project;
use crate::store::persistence::test_support::{TestDb, TestDbHandle};

pub const POINT: &str = "a_point";
pub const AXIS: &str = "right";

pub struct World {
    pub db: TestDbHandle,
    pub persist: PersistHandle,
    pub sessions: Vec<i64>,
}

pub fn asked() -> Asked {
    Asked {
        point: POINT.to_owned(),
        variant: "v1".to_owned(),
        axis: AXIS.to_owned(),
        newest_example: 0,
    }
}

pub fn example(item: &str, session: i64, at: DateTime<Utc>) -> NewExample {
    NewExample {
        point: POINT.to_owned(),
        variant: "v1".to_owned(),
        axis: AXIS.to_owned(),
        item_key: item.to_owned(),
        group_key: item.to_owned(),
        session_id: Some(session),
        decided_at: at,
        available_at: at,
        features: json!({"signal": 0.5}),
        target: "true".to_owned(),
        incumbent: None,
        ask: None,
        writer: "session".to_owned(),
        source: "receipt".to_owned(),
        source_version: 1,
        source_key: item.to_owned(),
    }
}

pub(super) fn saying(words: &str, origins: Vec<Value>) -> Option<Value> {
    Some(made_from(
        json!({"state": {"text": words}, "questions": {AXIS: {}}}),
        origins,
    ))
}

impl World {
    pub async fn new() -> anyhow::Result<Option<Self>> {
        let Some(factory) = TestDb::bootstrap().await? else {
            return Ok(None);
        };
        let db = factory.acquire_isolated().await?;
        let persist = db.persist().await?;
        let project = seed_project(persist.pool(), "/a").await?;
        let sessions = sqlx::query_scalar(
            "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
             SELECT gen_random_uuid(), $1, now(), now() FROM generate_series(1, 3)
             RETURNING id",
        )
        .bind(project)
        .fetch_all(persist.pool())
        .await?;
        sqlx::query(
            "WITH allowed AS (
                INSERT INTO decisions.learning_sources
                       (point, source, version, writer, role, observes, reason, whole_point)
                VALUES ('a_point', 'receipt', 1, 'session', 'fit', 'a test event', 'a test', true)
            ), judged_by AS (
                INSERT INTO decisions.learning_policies (point, cutoffs)
                VALUES ('a_point', '{\"*\": 0}')
            ), asked_live AS (
                INSERT INTO decisions.opportunities
                       (id, point, variant, subject_key, group_key, eligibility, first_asked_at,
                        known_until)
                VALUES (gen_random_uuid(), 'a_point', 'v1', 'case', 'case', 'eligible', now(), now())
            )
            INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
            VALUES ('a test', '{}', '{}', 'a test')",
        )
        .execute(persist.pool())
        .await?;
        Ok(Some(Self {
            db,
            persist,
            sessions,
        }))
    }

    pub async fn exclude(&self, session: i64) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO eval.population_exclusions (session_id, reason, import_batch_id)
             SELECT $1, 'scratch_project', id FROM eval.import_batches",
        )
        .bind(session)
        .execute(self.persist.pool())
        .await?;
        Ok(())
    }

    pub async fn message(&self, body: &str) -> anyhow::Result<(i64, String)> {
        Ok(sqlx::query_as(
            "INSERT INTO mailbox.messages (message_uuid, to_session_id, from_session_id, body, queued_at)
             VALUES (gen_random_uuid(), $1, $2, $3, now())
             RETURNING id, message_uuid::text",
        )
        .bind(self.sessions[0])
        .bind(self.sessions[1])
        .bind(body)
        .fetch_one(self.persist.pool())
        .await?)
    }

    pub async fn texts(&self) -> anyhow::Result<Vec<(Option<String>, Option<String>)>> {
        Ok(sqlx::query_as(
            "SELECT ask #>> '{state,text}', erased_why FROM decisions.learning_texts ORDER BY example_id",
        )
        .fetch_all(self.persist.pool())
        .await?)
    }

    pub async fn ids(&self) -> anyhow::Result<Vec<i64>> {
        let rows = evidence(&self.persist, &asked(), &Today::default(), false).await?;
        Ok(rows.iter().map(|row| row.id).collect())
    }

    pub async fn learn(&self) -> anyhow::Result<(Step, String)> {
        let overlay = SettingsOverlay::default();
        let terms = Terms {
            overlay: &overlay,
            decisions_are_on: true,
            missing_evidence: None,
            now: Utc::now(),
        };
        Ok(learn_from_new_evidence(&self.persist, &asked(), &terms).await?)
    }

    pub async fn close(self) -> anyhow::Result<()> {
        self.persist.pool().close().await;
        self.db.cleanup().await
    }
}

pub fn kept(words: &str) -> (Option<String>, Option<String>) {
    (Some(words.to_owned()), None)
}

pub fn erased(why: &str) -> (Option<String>, Option<String>) {
    (None, Some(why.to_owned()))
}
