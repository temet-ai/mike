use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgConnection;
use uuid::Uuid;

use super::changes::Cause;
use crate::store::persistence::PersistError;

pub const MERGED: &str = "merged";
pub const SUGGESTED: &str = "suggested";
pub const UNDONE: &str = "undone";
pub const KEPT_APART: &str = "kept_apart";
const MERGE_CAUSE: &str = "topic_merge";
const UNDO_CAUSE: &str = "topic_merge_undone";

#[derive(Debug, Clone, PartialEq)]
pub struct PlannedMerge {
    pub from: String,
    pub to: String,
    pub found_by: &'static str,
    pub probability: Option<f64>,
    pub attempt_id: Option<Uuid>,
    pub sure: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct TopicMergeRow {
    pub id: i64,
    pub project_id: i64,
    pub from_topic: String,
    pub to_topic: String,
    pub status: String,
    pub found_by: String,
    pub probability: Option<f64>,
    pub attempt_id: Option<Uuid>,
    pub batch: Option<Uuid>,
    pub lessons: i64,
    pub decided_by: String,
    pub created_at: DateTime<Utc>,
    pub decided_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct ListedMerge {
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub merge: TopicMergeRow,
    pub project_path: String,
    pub from_lessons: i64,
    pub to_lessons: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct MergeLesson {
    pub id: i64,
    pub topic: String,
    pub kind: String,
    pub text: String,
    pub created_at: DateTime<Utc>,
    pub moved: bool,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct NearTopicPair {
    pub project_id: i64,
    pub one: String,
    pub other: String,
    pub distance: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Applied {
    pub merged: u64,
    pub moved: u64,
    pub suggested: u64,
}

const LISTED: &str = "WITH chosen AS (
     SELECT id, project_id, from_topic, to_topic, status, found_by, probability,
            attempt_id, batch, lessons, decided_by, created_at, decided_at
       FROM memory.topic_merges
      WHERE ($1::bigint IS NULL OR project_id = $1)
        AND ($2::text IS NULL OR status = $2)
        AND ($4::bigint IS NULL OR id = $4)
      ORDER BY decided_at DESC, id DESC LIMIT $3
 ), filed AS (
     SELECT l.project_id, l.topic, count(*) AS lessons
       FROM memory.lessons l
       JOIN memory.lesson_placements p ON p.id = l.placement_id AND p.code = 'skill'
      WHERE l.archived_at IS NULL
        AND (l.project_id, l.topic) IN (SELECT project_id, from_topic FROM chosen
                                        UNION SELECT project_id, to_topic FROM chosen)
      GROUP BY l.project_id, l.topic
 )
 SELECT c.*, p.project_path, coalesce(f.lessons, 0) AS from_lessons,
        coalesce(t.lessons, 0) AS to_lessons
   FROM chosen c
   JOIN projects.projects p ON p.id = c.project_id
   LEFT JOIN filed f ON f.project_id = c.project_id AND f.topic = c.from_topic
   LEFT JOIN filed t ON t.project_id = c.project_id AND t.topic = c.to_topic
  ORDER BY c.decided_at DESC, c.id DESC";

const LESSONS_OF: &str = "SELECT l.id, l.topic, k.code AS kind, l.text, l.created_at,
        c.id IS NOT NULL AS moved
   FROM memory.topic_merges m
   JOIN memory.lessons l ON l.project_id = m.project_id AND l.archived_at IS NULL
                        AND l.topic IN (m.from_topic, m.to_topic)
   JOIN memory.lesson_placements p ON p.id = l.placement_id AND p.code = 'skill'
   JOIN memory.lesson_kinds k ON k.id = l.kind_id
   LEFT JOIN memory.lesson_changes c
          ON c.lesson_id = l.id AND c.batch = m.batch AND c.field = 'topic'
         AND c.cause = 'topic_merge' AND m.status = 'merged'
  WHERE m.id = $1
  ORDER BY l.topic = m.to_topic, l.id";

const LOCKED: &str = "SELECT id, project_id, from_topic, to_topic, status, found_by, probability,
     attempt_id, batch, lessons, decided_by, created_at, decided_at
  FROM memory.topic_merges WHERE id = $1 FOR UPDATE";

const DECIDE: &str = "UPDATE memory.topic_merges
    SET status = $2, batch = $3, lessons = $4, decided_by = $5, decided_at = now()
  WHERE id = $1";

const NEAR_PAIRS: &str = "WITH centres AS (
     SELECT l.project_id, l.topic, l.embedding_model, avg(l.embedding) AS centre
       FROM memory.lessons l
       JOIN memory.lesson_placements p ON p.id = l.placement_id AND p.code = 'skill'
       JOIN memory.lesson_stages s ON s.id = l.stage_id AND s.code IN ('daily', 'long_term')
      WHERE l.archived_at IS NULL AND l.topic IS NOT NULL AND l.embedding IS NOT NULL
        AND l.project_id IS NOT NULL
        AND l.topic NOT LIKE 'shared:%' AND l.topic NOT LIKE 'verifier:%'
      GROUP BY l.project_id, l.topic, l.embedding_model)
 SELECT a.project_id, a.topic AS one, b.topic AS other, min(a.centre <=> b.centre)::float8 AS distance
   FROM centres a
   JOIN centres b ON b.project_id = a.project_id AND b.embedding_model = a.embedding_model
                 AND a.topic < b.topic
  WHERE (a.centre <=> b.centre) <= $1
  GROUP BY a.project_id, a.topic, b.topic";

const MOVE: &str = "UPDATE memory.lessons l SET topic = $3
   FROM memory.lesson_placements lp
  WHERE lp.id = l.placement_id AND lp.code = 'skill'
    AND l.project_id = $1 AND l.topic = $2 AND l.archived_at IS NULL";

const MOVE_BACK: &str = "UPDATE memory.lessons l SET topic = c.old_value
   FROM memory.lesson_changes c
  WHERE c.batch = $1 AND c.field = 'topic' AND c.cause = 'topic_merge'
    AND l.id = c.lesson_id AND l.topic IS NOT DISTINCT FROM c.new_value";

const RECORD: &str = "INSERT INTO memory.topic_merges
        (project_id, from_topic, to_topic, status, found_by, probability, attempt_id, batch, lessons,
         decided_by)
 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, 'mike')
 ON CONFLICT (project_id, from_topic, to_topic) DO UPDATE
    SET status = EXCLUDED.status, found_by = EXCLUDED.found_by,
        probability = EXCLUDED.probability, attempt_id = EXCLUDED.attempt_id,
        batch = EXCLUDED.batch, lessons = EXCLUDED.lessons, decided_by = EXCLUDED.decided_by,
        decided_at = now()
  WHERE memory.topic_merges.status NOT IN ('undone', 'kept_apart')
 RETURNING id";

async fn move_topic(
    conn: &mut PgConnection,
    project: i64,
    (from, to): (&str, &str),
    attempt_id: Option<Uuid>,
) -> Result<(Uuid, u64), PersistError> {
    let batch = Uuid::new_v4();
    Cause::of(MERGE_CAUSE, attempt_id)
        .in_batch(batch)
        .say(&mut *conn)
        .await?;
    let moved = sqlx::query(MOVE)
        .bind(project)
        .bind(from)
        .bind(to)
        .execute(conn)
        .await?
        .rows_affected();
    Ok((batch, moved))
}

async fn record(
    conn: &mut PgConnection,
    project: i64,
    merge: &PlannedMerge,
    moved: Option<(Uuid, u64)>,
) -> Result<bool, PersistError> {
    let status = if moved.is_some() { MERGED } else { SUGGESTED };
    let lessons = moved.map_or(0, |(_, n)| i64::try_from(n).unwrap_or(i64::MAX));
    let id: Option<i64> = sqlx::query_scalar(RECORD)
        .bind(project)
        .bind(&merge.from)
        .bind(&merge.to)
        .bind(status)
        .bind(merge.found_by)
        .bind(merge.probability)
        .bind(merge.attempt_id)
        .bind(moved.map(|(batch, _)| batch))
        .bind(lessons)
        .fetch_optional(conn)
        .await?;
    Ok(id.is_some())
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn near_topic_pairs(self, within: f64) -> Result<Vec<NearTopicPair>, PersistError> {
        crate::metrics::time_db("near_topic_pairs", async move {
            Ok(sqlx::query_as(NEAR_PAIRS)
                .bind(within)
                .fetch_all(self.pool())
                .await?)
        })
        .await
    }

    pub async fn topics_kept_apart(self) -> Result<BTreeSet<(i64, String, String)>, PersistError> {
        crate::metrics::time_db("topics_kept_apart", async move {
            let rows: Vec<(i64, String, String)> = sqlx::query_as(
                "SELECT project_id, from_topic, to_topic FROM memory.topic_merges
                  WHERE status IN ('undone', 'kept_apart')",
            )
            .fetch_all(self.pool())
            .await?;
            Ok(rows
                .into_iter()
                .flat_map(|(project, from, to)| {
                    [(project, from.clone(), to.clone()), (project, to, from)]
                })
                .collect())
        })
        .await
    }

    pub async fn apply_topic_merges(
        self,
        project: i64,
        merges: &[PlannedMerge],
    ) -> Result<Applied, PersistError> {
        crate::metrics::time_db("apply_topic_merges", async move {
            let mut applied = Applied::default();
            let mut tx = self.pool().begin().await?;
            for merge in merges {
                if !merge.sure {
                    applied.suggested += u64::from(record(&mut tx, project, merge, None).await?);
                    continue;
                }
                let ends = (merge.from.as_str(), merge.to.as_str());
                let moved = move_topic(&mut tx, project, ends, merge.attempt_id).await?;
                if !record(&mut tx, project, merge, Some(moved)).await? {
                    return Err(PersistError::DataInvariant(format!(
                        "topics {} and {} are kept apart",
                        merge.from, merge.to
                    )));
                }
                applied.merged += 1;
                applied.moved += moved.1;
            }
            tx.commit().await?;
            Ok(applied)
        })
        .await
    }

    pub async fn topic_merges_of(
        self,
        project: Option<Uuid>,
        status: Option<&str>,
        limit: i64,
    ) -> Result<Vec<ListedMerge>, PersistError> {
        let project: Option<i64> = match project {
            Some(uuid) => {
                let found: Option<i64> =
                    sqlx::query_scalar("SELECT id FROM projects.projects WHERE project_uuid = $1")
                        .bind(uuid)
                        .fetch_optional(self.pool())
                        .await?;
                Some(found.unwrap_or(0))
            }
            None => None,
        };
        self.topic_merges(project, status, limit).await
    }

    pub async fn topic_merges(
        self,
        project: Option<i64>,
        status: Option<&str>,
        limit: i64,
    ) -> Result<Vec<ListedMerge>, PersistError> {
        crate::metrics::time_db("topic_merges", async move {
            Ok(sqlx::query_as(LISTED)
                .bind(project)
                .bind(status)
                .bind(limit)
                .bind(None::<i64>)
                .fetch_all(self.pool())
                .await?)
        })
        .await
    }

    pub async fn lessons_of_topic_merge(self, id: i64) -> Result<Vec<MergeLesson>, PersistError> {
        crate::metrics::time_db("lessons_of_topic_merge", async move {
            Ok(sqlx::query_as(LESSONS_OF)
                .bind(id)
                .fetch_all(self.pool())
                .await?)
        })
        .await
    }

    pub async fn decide_topic_merge(
        self,
        id: i64,
        together: bool,
        decided_by: &str,
    ) -> Result<Option<ListedMerge>, PersistError> {
        crate::metrics::time_db("decide_topic_merge", async move {
            let mut tx = self.pool().begin().await?;
            let found: Option<TopicMergeRow> = sqlx::query_as(LOCKED)
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?;
            let Some(row) = found else {
                return Ok(None);
            };
            let (status, batch, lessons) = settle(&mut tx, &row, together).await?;
            sqlx::query(DECIDE)
                .bind(id)
                .bind(status)
                .bind(batch)
                .bind(lessons)
                .bind(decided_by)
                .execute(&mut *tx)
                .await?;
            let decided = sqlx::query_as(LISTED)
                .bind(row.project_id)
                .bind(None::<&str>)
                .bind(1_i64)
                .bind(id)
                .fetch_one(&mut *tx)
                .await?;
            tx.commit().await?;
            Ok(Some(decided))
        })
        .await
    }
}

async fn settle(
    conn: &mut PgConnection,
    row: &TopicMergeRow,
    together: bool,
) -> Result<(&'static str, Option<Uuid>, i64), PersistError> {
    let was_merged = row.status == MERGED;
    if together {
        if was_merged {
            return Ok((MERGED, row.batch, row.lessons));
        }
        let ends = (row.from_topic.as_str(), row.to_topic.as_str());
        let (batch, moved) = move_topic(conn, row.project_id, ends, row.attempt_id).await?;
        let moved = i64::try_from(moved).unwrap_or(i64::MAX);
        return Ok((MERGED, Some(batch), moved));
    }
    let Some(batch) = row.batch.filter(|_| was_merged) else {
        return Ok((KEPT_APART, row.batch, 0));
    };
    Cause::of(UNDO_CAUSE, row.attempt_id)
        .in_batch(Uuid::new_v4())
        .say(&mut *conn)
        .await?;
    let moved_back = sqlx::query(MOVE_BACK)
        .bind(batch)
        .execute(conn)
        .await?
        .rows_affected();
    let moved_back = i64::try_from(moved_back).unwrap_or(i64::MAX);
    Ok((UNDONE, Some(batch), moved_back))
}

#[cfg(test)]
#[path = "topic_merges_tests.rs"]
mod tests;
