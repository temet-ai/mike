use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use sqlx::PgConnection;
use sqlx::types::Json;

use crate::lesson_proposer::techniques::draft::Draft;
use crate::lesson_shape::Assessment;
use crate::store::persistence::PersistError;
use crate::store::persistence::lessons::shape::insert_shape_finding;
use crate::store::persistence::lessons::write_time::{PlannedRelation, insert_planned_relations};
use crate::store::persistence::operator_turns::vector_to_text_literal;

pub const SESSIONS_TO_CORROBORATE: i64 = 2;
const FIRST_STEPS: i64 = 6;
const LAST_STEPS: i64 = 12;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkedFind {
    pub project_id: i64,
    pub session_id: i64,
    pub turn_id: i64,
    pub request_id: i64,
    pub signal: String,
    pub kind: String,
    pub request_ids: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SavedExample {
    pub find: WorkedFind,
    pub draft: Draft,
    pub model: String,
    pub cost_usd: Option<f64>,
    pub generation_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct CapturedStep {
    pub tool: String,
    pub input: String,
    pub output: String,
    pub failed: bool,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct NearLesson {
    pub lesson_id: i64,
    pub text: String,
    pub is_example: bool,
    pub withdrawn: bool,
    pub distance: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct NearSearch<'a> {
    pub project_id: i64,
    pub embedding: &'a [f32],
    pub embedding_model: &'a str,
    pub max_distance: f32,
    pub limit: i64,
}

#[derive(Debug, Clone, Copy)]
pub struct NewExample<'a> {
    pub text: &'a str,
    pub topic: &'a str,
    pub embedding: &'a [f32],
    pub embedding_model: &'a str,
    pub shape: &'a Assessment,
    pub disagrees_with: &'a [PlannedRelation],
    pub reason: &'a str,
}

#[derive(sqlx::FromRow)]
struct PendingRow {
    find: Json<WorkedFind>,
    draft: Json<Draft>,
    model: String,
    cost_usd: Option<f64>,
    generation_id: Option<String>,
}

async fn take_draft(conn: &mut PgConnection, find: &WorkedFind) -> Result<bool, PersistError> {
    let taken = sqlx::query(include_str!("worked_examples/take_draft.sql"))
        .bind(find.turn_id)
        .bind(&find.kind)
        .bind(find.project_id)
        .bind(&find.request_ids)
        .execute(conn)
        .await?;
    Ok(taken.rows_affected() == 1)
}

async fn insert_proof(
    conn: &mut PgConnection,
    saved: &SavedExample,
    lesson_id: i64,
    reason: &str,
    independent: bool,
) -> Result<(), PersistError> {
    sqlx::query(
        "INSERT INTO memory.lesson_proposal_evidence
                (lesson_id, operator_turn_id, model, cost_usd, generation_id, reason,
                 worked_turn_id, worked_kind, worked_request_ids, worked_independent)
         VALUES ($1, $2, $3, $4, $5, $6, $2, $7, $8, $9)",
    )
    .bind(lesson_id)
    .bind(saved.find.turn_id)
    .bind(&saved.model)
    .bind(saved.cost_usd)
    .bind(saved.generation_id.as_deref())
    .bind(reason)
    .bind(&saved.find.kind)
    .bind(&saved.find.request_ids)
    .bind(independent)
    .execute(conn)
    .await?;
    Ok(())
}

async fn insert_example(
    conn: &mut PgConnection,
    find: &WorkedFind,
    new: &NewExample<'_>,
) -> Result<i64, PersistError> {
    let sha = Sha256::digest(new.text.trim().to_lowercase().as_bytes()).to_vec();
    let lesson_id: i64 = sqlx::query_scalar(include_str!("worked_examples/create.sql"))
        .bind(find.project_id)
        .bind(new.text)
        .bind(sha)
        .bind(find.turn_id)
        .bind(find.session_id)
        .bind(find.request_id)
        .bind(vector_to_text_literal(new.embedding))
        .bind(new.embedding_model)
        .bind(new.topic)
        .fetch_one(&mut *conn)
        .await?;
    sqlx::query(
        "INSERT INTO memory.lesson_routes (lesson_id, project_id, route, revision, prompt_only_at)
         SELECT l.id, l.project_id, 'injection', l.revision, now()
           FROM memory.lessons l WHERE l.id = $1",
    )
    .bind(lesson_id)
    .execute(conn)
    .await?;
    Ok(lesson_id)
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn unread_worked_finds(
        self,
        finds: Vec<WorkedFind>,
    ) -> Result<Vec<WorkedFind>, PersistError> {
        if finds.is_empty() {
            return Ok(finds);
        }
        crate::metrics::time_db("unread_worked_finds", async move {
            let turns: Vec<i64> = finds.iter().map(|find| find.turn_id).collect();
            let kinds: Vec<&str> = finds.iter().map(|find| find.kind.as_str()).collect();
            let projects: Vec<i64> = finds.iter().map(|find| find.project_id).collect();
            let mut steps = Vec::new();
            let mut first = Vec::with_capacity(finds.len());
            let mut last = Vec::with_capacity(finds.len());
            for find in &finds {
                first.push(steps.len() as i64 + 1);
                steps.extend_from_slice(&find.request_ids);
                last.push(steps.len() as i64);
            }
            let unread: HashSet<(i64, String)> =
                sqlx::query_as(include_str!("worked_examples/unread.sql"))
                    .bind(&turns)
                    .bind(&kinds)
                    .bind(&projects)
                    .bind(&first)
                    .bind(&last)
                    .bind(&steps)
                    .fetch_all(&self.pool)
                    .await?
                    .into_iter()
                    .collect();
            Ok(finds
                .into_iter()
                .filter(|find| unread.contains(&(find.turn_id, find.kind.clone())))
                .collect())
        })
        .await
    }

    pub async fn worked_find_stands(self, find: &WorkedFind) -> Result<bool, PersistError> {
        crate::metrics::time_db("worked_find_stands", async move {
            Ok(
                sqlx::query_scalar(include_str!("worked_examples/stands.sql"))
                    .bind(find.turn_id)
                    .bind(find.project_id)
                    .bind(&find.request_ids)
                    .fetch_one(&self.pool)
                    .await?,
            )
        })
        .await
    }

    pub async fn worked_steps(self, find: &WorkedFind) -> Result<Vec<CapturedStep>, PersistError> {
        crate::metrics::time_db("worked_steps", async move {
            Ok(sqlx::query_as(include_str!("worked_examples/steps.sql"))
                .bind(&find.request_ids)
                .bind(find.session_id)
                .bind(FIRST_STEPS)
                .bind(LAST_STEPS)
                .fetch_all(&self.pool)
                .await?)
        })
        .await
    }

    pub async fn worked_prompt(self, turn_id: i64) -> Result<Option<String>, PersistError> {
        crate::metrics::time_db("worked_prompt", async move {
            let prompt: Option<Option<String>> =
                sqlx::query_scalar("SELECT user_prompt FROM memory.operator_turns WHERE id = $1")
                    .bind(turn_id)
                    .fetch_optional(&self.pool)
                    .await?;
            Ok(prompt.flatten())
        })
        .await
    }

    pub async fn save_worked_draft(self, saved: &SavedExample) -> Result<(), PersistError> {
        crate::metrics::time_db("save_worked_draft", async move {
            sqlx::query(
                "INSERT INTO memory.lesson_proposal_jobs
                        (candidate, proposed, \"similar\", model, cost_usd, generation_id, status,
                         worked_turn_id, worked_kind)
                 VALUES ($1, $2, '[]', $3, $4, $5, 'awaiting_embedding', $6, $7)
                 ON CONFLICT (worked_turn_id, worked_kind) DO NOTHING",
            )
            .bind(Json(&saved.find))
            .bind(Json(&saved.draft))
            .bind(&saved.model)
            .bind(saved.cost_usd)
            .bind(saved.generation_id.as_deref())
            .bind(saved.find.turn_id)
            .bind(&saved.find.kind)
            .execute(&self.pool)
            .await?;
            Ok(())
        })
        .await
    }

    pub async fn turn_down_worked_find(
        self,
        saved: &SavedExample,
        reason: &str,
    ) -> Result<(), PersistError> {
        crate::metrics::time_db("turn_down_worked_find", async move {
            sqlx::query(include_str!("worked_examples/turn_down.sql"))
                .bind(Json(&saved.find))
                .bind(&saved.model)
                .bind(saved.cost_usd)
                .bind(saved.generation_id.as_deref())
                .bind(saved.find.turn_id)
                .bind(&saved.find.kind)
                .bind(reason)
                .bind(&saved.find.request_ids)
                .execute(&self.pool)
                .await?;
            Ok(())
        })
        .await
    }

    pub async fn pending_worked_drafts(
        self,
        limit: i64,
    ) -> Result<Vec<SavedExample>, PersistError> {
        crate::metrics::time_db("pending_worked_drafts", async move {
            let rows: Vec<PendingRow> = sqlx::query_as(include_str!("worked_examples/pending.sql"))
                .bind(limit)
                .fetch_all(&self.pool)
                .await?;
            Ok(rows
                .into_iter()
                .map(|row| SavedExample {
                    find: row.find.0,
                    draft: row.draft.0,
                    model: row.model,
                    cost_usd: row.cost_usd,
                    generation_id: row.generation_id,
                })
                .collect())
        })
        .await
    }

    pub async fn put_off_worked_draft(self, find: &WorkedFind) -> Result<i32, PersistError> {
        crate::metrics::time_db("put_off_worked_draft", async move {
            let tries: Option<i32> = sqlx::query_scalar(
                "UPDATE memory.lesson_proposal_jobs
                    SET updated_at = now(), retry_count = retry_count + 1,
                        next_attempt_at = now() + interval '1 minute' * least(360, 2 ^ least(retry_count + 1, 9))
                  WHERE worked_turn_id = $1 AND worked_kind = $2 AND status = 'awaiting_embedding'
                 RETURNING retry_count",
            )
            .bind(find.turn_id)
            .bind(&find.kind)
            .fetch_optional(&self.pool)
            .await?;
            Ok(tries.unwrap_or_default())
        })
        .await
    }

    pub async fn lessons_near_example(
        self,
        search: NearSearch<'_>,
    ) -> Result<Vec<NearLesson>, PersistError> {
        crate::metrics::time_db("lessons_near_example", async move {
            Ok(sqlx::query_as(include_str!("worked_examples/near.sql"))
                .bind(search.project_id)
                .bind(search.embedding_model)
                .bind(vector_to_text_literal(search.embedding))
                .bind(f64::from(search.max_distance))
                .bind(search.limit)
                .fetch_all(&self.pool)
                .await?)
        })
        .await
    }

    pub async fn create_worked_example(
        self,
        saved: &SavedExample,
        new: NewExample<'_>,
    ) -> Result<Option<i64>, PersistError> {
        crate::metrics::time_db("create_worked_example", async move {
            let mut tx = self.pool.begin().await?;
            if !take_draft(&mut tx, &saved.find).await? {
                return Ok(None);
            }
            let lesson_id = insert_example(&mut tx, &saved.find, &new).await?;
            insert_shape_finding(&mut tx, lesson_id, new.shape, false).await?;
            insert_proof(&mut tx, saved, lesson_id, new.reason, true).await?;
            insert_planned_relations(&mut tx, lesson_id, &saved.model, new.disagrees_with).await?;
            tx.commit().await?;
            Ok(Some(lesson_id))
        })
        .await
    }

    pub async fn back_worked_example(
        self,
        saved: &SavedExample,
        lesson_id: i64,
        reason: &str,
    ) -> Result<bool, PersistError> {
        crate::metrics::time_db("back_worked_example", async move {
            let mut tx = self.pool.begin().await?;
            if !take_draft(&mut tx, &saved.find).await? {
                return Ok(false);
            }
            let backed = sqlx::query(include_str!("worked_examples/back.sql"))
                .bind(lesson_id)
                .bind(saved.find.project_id)
                .execute(&mut *tx)
                .await?;
            if backed.rows_affected() == 0 {
                return Ok(false);
            }
            let independent: bool =
                sqlx::query_scalar(include_str!("worked_examples/independent.sql"))
                    .bind(lesson_id)
                    .bind(saved.find.session_id)
                    .bind(saved.find.request_id)
                    .fetch_one(&mut *tx)
                    .await?;
            insert_proof(&mut tx, saved, lesson_id, reason, independent).await?;
            tx.commit().await?;
            Ok(true)
        })
        .await
    }

    pub async fn corroborated_examples(self, min_evidence: i64) -> Result<Vec<i64>, PersistError> {
        if min_evidence <= 0 {
            return Ok(Vec::new());
        }
        crate::metrics::time_db("corroborated_examples", async move {
            Ok(
                sqlx::query_scalar(include_str!("worked_examples/corroborated.sql"))
                    .bind(min_evidence.max(SESSIONS_TO_CORROBORATE))
                    .fetch_all(&self.pool)
                    .await?,
            )
        })
        .await
    }
}
