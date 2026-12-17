use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{Postgres, Transaction};

use super::inputs::Input;
use super::{PersistError, PersistHandle};

#[derive(Debug, Clone, PartialEq)]
pub struct Checkpoint {
    pub work_id: i64,
    pub version: i32,
    pub input_id: Option<i64>,
    pub input_done: bool,
    pub turn_id: Option<i64>,
    pub through_request_id: i64,
    pub through_ord: i32,
    pub through_ask_id: Option<i64>,
    pub rubric: String,
    pub model: String,
    pub conversation: Option<Value>,
    pub body: Value,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default)]
pub struct NewCheckpoint {
    pub turn_id: Option<i64>,
    pub through_request_id: i64,
    pub through_ord: i32,
    pub through_ask_id: Option<i64>,
    pub rubric: String,
    pub model: String,
    pub conversation: Option<Value>,
    pub read_calls: Vec<i64>,
    pub body: Value,
}

impl PersistHandle {
    pub async fn latest_checkpoint(
        &self,
        work_id: i64,
    ) -> Result<Option<Checkpoint>, PersistError> {
        self.checkpoint_before(work_id, None).await
    }

    pub async fn checkpoint_as_of(
        &self,
        work_id: i64,
        at: DateTime<Utc>,
    ) -> Result<Option<Checkpoint>, PersistError> {
        self.checkpoint_before(work_id, Some(at)).await
    }

    async fn checkpoint_before(
        &self,
        work_id: i64,
        at: Option<DateTime<Utc>>,
    ) -> Result<Option<Checkpoint>, PersistError> {
        crate::metrics::time_db("actor_checkpoint", async {
            Ok(sqlx::query_as!(
                Checkpoint,
                r#"SELECT work_id AS "work_id!",version,input_id,input_done,turn_id,
                        through_request_id AS "through_request_id!",through_ord AS "through_ord!",
                        through_ask_id,rubric,model,conversation,body,created_at
                   FROM state.actor_checkpoints
                  WHERE work_id=$1 AND ($2::timestamptz IS NULL OR created_at<=$2)
                  ORDER BY version DESC LIMIT 1"#,
                work_id,
                at
            )
            .fetch_optional(&self.pool)
            .await?)
        })
        .await
    }
}

impl Input {
    pub async fn save_checkpoint_on(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        expected_version: i32,
        new: &NewCheckpoint,
    ) -> Result<i32, PersistError> {
        let saved = self
            .insert_checkpoint(tx, expected_version, new, true)
            .await?;
        the_newest(saved)
    }

    pub async fn save_portion(
        &self,
        db: &PersistHandle,
        expected_version: i32,
        new: &NewCheckpoint,
    ) -> Result<i32, PersistError> {
        let mut tx = db.pool.begin().await?;
        self.lock(&mut tx).await?;
        let saved = self
            .insert_checkpoint(&mut tx, expected_version, new, false)
            .await?;
        let version = the_newest(saved)?;
        tx.commit().await?;
        Ok(version)
    }

    async fn insert_checkpoint(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        expected_version: i32,
        new: &NewCheckpoint,
        input_done: bool,
    ) -> Result<Option<i32>, sqlx::Error> {
        sqlx::query_scalar!(
            "INSERT INTO state.actor_checkpoints
                 (work_id,version,input_id,input_done,turn_id,through_request_id,through_ord,
                  through_ask_id,fence,rubric,model,conversation,read_calls,body)
             SELECT w.id,$2::int+1,$3,$4,$5,$6,$7,$8,w.fence,$9,$10,$11,$12,$13
               FROM state.session_work w
              WHERE w.id=$1 AND (SELECT coalesce(max(version),0) FROM state.actor_checkpoints
                                  WHERE work_id=$1)=$2
             RETURNING version",
            self.claim.id,
            expected_version,
            self.item,
            input_done,
            new.turn_id,
            new.through_request_id,
            new.through_ord,
            new.through_ask_id,
            new.rubric,
            new.model,
            new.conversation,
            &new.read_calls,
            new.body
        )
        .fetch_optional(&mut **tx)
        .await
    }
}

fn the_newest(saved: Option<i32>) -> Result<i32, PersistError> {
    saved.ok_or_else(|| {
        PersistError::DataInvariant("a newer version of this assessment was accepted".into())
    })
}

#[cfg(test)]
#[path = "checkpoints_tests.rs"]
mod tests;
