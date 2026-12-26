use serde::Serialize;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::PersistError;
use crate::store::persistence::project_state::Selection;

#[derive(Debug, Serialize)]
pub(crate) struct ProjectMerge {
    pub(crate) source_path: String,
    pub(crate) target_uuid: Uuid,
    pub(crate) target_path: String,
    pub(crate) sessions_moved: i64,
}

#[derive(Debug)]
pub(crate) enum ProjectMergeError {
    UnknownSource,
    UnknownTarget,
    SameProject,
    Db(PersistError),
}

impl From<sqlx::Error> for ProjectMergeError {
    fn from(error: sqlx::Error) -> Self {
        Self::Db(PersistError::Database(error))
    }
}

impl crate::store::persistence::web_repo::WebDb<'_> {
    pub(crate) async fn merge_project_into(
        self,
        source_path: &str,
        target_uuid: Uuid,
    ) -> Result<ProjectMerge, ProjectMergeError> {
        let selected = self
            .select_project_id(source_path, self.host_machine())
            .await
            .map_err(|selection| match selection {
                Selection::Db(error) => ProjectMergeError::Db(error),
                _ => ProjectMergeError::UnknownSource,
            })?;
        let mut tx = self.pool().begin().await?;
        let source = sqlx::query_scalar!(
            "SELECT id FROM projects.projects
              WHERE id = $1 AND id IS DISTINCT FROM projects.sentinel_id() AND merged_into_id IS NULL
             FOR UPDATE",
            selected,
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(ProjectMergeError::UnknownSource)?;
        let (target, target_path) = lock_target(&mut tx, target_uuid).await?;
        if source == target {
            return Err(ProjectMergeError::SameProject);
        }
        crate::store::persistence::project_review::carry_review(&mut tx, source, target).await?;
        crate::store::persistence::project_work::close(&mut tx, source, "merged").await?;
        let sessions_moved = move_project_rows(&mut tx, source, target).await?;
        move_scoped_rows(&mut tx, source, target).await?;
        mark_merged(&mut tx, source, target).await?;
        tx.commit().await?;
        Ok(ProjectMerge {
            source_path: source_path.to_string(),
            target_uuid,
            target_path,
            sessions_moved,
        })
    }
}

async fn lock_target(
    tx: &mut Transaction<'_, Postgres>,
    target_uuid: Uuid,
) -> Result<(i64, String), ProjectMergeError> {
    let mut target = resolve_target(tx, target_uuid).await?;
    while !hold_unless_merged(tx, target.0).await? {
        target = resolve_target(tx, target_uuid).await?;
    }
    Ok(target)
}

async fn resolve_target(
    tx: &mut Transaction<'_, Postgres>,
    target_uuid: Uuid,
) -> Result<(i64, String), ProjectMergeError> {
    let resolved = sqlx::query!(
            r#"SELECT COALESCE(t.id, p.id) AS "id!", COALESCE(t.project_path, p.project_path) AS "project_path!"
             FROM projects.projects p LEFT JOIN projects.projects t ON t.id = p.merged_into_id
             WHERE p.project_uuid = $1 AND p.id IS DISTINCT FROM projects.sentinel_id()"#,
            target_uuid,
    )
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(ProjectMergeError::UnknownTarget)?;
    Ok((resolved.id, resolved.project_path))
}

async fn hold_unless_merged(
    tx: &mut Transaction<'_, Postgres>,
    project: i64,
) -> Result<bool, sqlx::Error> {
    let held = sqlx::query(
        "SELECT 1 FROM projects.projects WHERE id = $1 AND merged_into_id IS NULL FOR KEY SHARE",
    )
    .bind(project)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(held.is_some())
}

async fn move_project_rows(
    tx: &mut Transaction<'_, Postgres>,
    source: i64,
    target: i64,
) -> Result<i64, sqlx::Error> {
    let sessions = sqlx::query!(
        "UPDATE sessions.sessions SET project_id = $2 WHERE project_id = $1",
        source,
        target
    )
    .execute(&mut **tx)
    .await?
    .rows_affected();
    sqlx::query!(
        "WITH
    t0 AS (UPDATE requests.requests SET project_id = $2 WHERE project_id = $1),
    t1 AS (UPDATE memory.operator_turns SET project_id = $2 WHERE project_id = $1),
    t2 AS (UPDATE memory.lessons SET project_id = $2 WHERE project_id = $1),
    t3 AS (UPDATE memory.directive_lessons SET project_id = $2 WHERE project_id = $1),
    t4 AS (UPDATE memory.directive_proposals SET project_id = $2 WHERE project_id = $1),
    t5 AS (UPDATE memory.lesson_file_changes SET project_id = $2 WHERE project_id = $1),
    t6 AS (UPDATE memory.consolidation_actions SET project_id = $2 WHERE project_id = $1),
    t7 AS (UPDATE memory.semantic_items SET project_id = $2 WHERE project_id = $1),
    t8 AS (UPDATE workspace.session_registrations SET project_id = $2 WHERE project_id = $1),
    t9 AS (UPDATE workspace.coordination_events SET project_id = $2 WHERE project_id = $1),
    t10 AS (UPDATE steering.steerers SET project_id = $2 WHERE project_id = $1),
    t11 AS (UPDATE mailbox.threads SET project_id = $2 WHERE project_id = $1),
    t12 AS (UPDATE projects.locations SET project_id = $2 WHERE project_id = $1),
    t13 AS (INSERT INTO projects.project_checks (project_id, kind, command, set_by, updated_at)
            SELECT $2, kind, command, set_by, updated_at FROM projects.project_checks
             WHERE project_id = $1
            ON CONFLICT (project_id, kind) DO NOTHING),
    moved AS (
        UPDATE work.threads t
           SET project_id = $2,
               slug = CASE WHEN taken.id IS NULL THEN t.slug
                           ELSE left(t.slug, 90) || '-merged-' || t.id END,
               updated_at = CASE WHEN taken.id IS NULL THEN t.updated_at ELSE now() END
          FROM work.threads own
          LEFT JOIN work.threads taken ON taken.project_id = $2 AND taken.slug = own.slug
         WHERE own.id = t.id AND own.project_id = $1
        RETURNING old.slug AS former_slug, new.slug)
UPDATE launch.conditions c
   SET project_id = $2, thread_slug = COALESCE(m.slug, own.thread_slug)
  FROM launch.conditions own
  LEFT JOIN moved m ON m.former_slug = own.thread_slug
 WHERE own.id = c.id AND own.project_id = $1",
        source,
        target
    )
    .execute(&mut **tx)
    .await?;
    Ok(i64::try_from(sessions).unwrap_or(i64::MAX))
}

async fn move_scoped_rows(
    tx: &mut Transaction<'_, Postgres>,
    source: i64,
    target: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "WITH
    r AS (UPDATE rules.rules SET project_id = $2 WHERE project_id = $1),
    f AS (UPDATE launch.fleets SET project_id = $2 WHERE project_id = $1)
UPDATE launch.runs SET project_id = $2 WHERE project_id = $1",
        source,
        target
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "INSERT INTO memory.recall_topics (project_id, topic, mapped, seen_at, policy)
         SELECT $2, topic, mapped, seen_at, policy FROM memory.recall_topics WHERE project_id = $1
         ON CONFLICT (project_id, topic) DO UPDATE
            SET mapped = EXCLUDED.mapped, seen_at = EXCLUDED.seen_at, policy = EXCLUDED.policy
          WHERE (EXCLUDED.mapped IS NOT NULL AND memory.recall_topics.mapped IS NULL
                 AND EXCLUDED.seen_at > now() - interval '24 hours')
             OR ((EXCLUDED.mapped IS NULL) = (memory.recall_topics.mapped IS NULL)
                 AND EXCLUDED.seen_at > memory.recall_topics.seen_at)",
    )
    .bind(source)
    .bind(target)
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "WITH own AS (DELETE FROM memory.topic_merges WHERE project_id = $1 RETURNING *)
         INSERT INTO memory.topic_merges
                (project_id, from_topic, to_topic, status, found_by, probability, attempt_id, batch,
                 lessons, decided_by, created_at, decided_at)
         SELECT $2, from_topic, to_topic, status, found_by, probability, attempt_id, batch, lessons,
                decided_by, created_at, decided_at
           FROM own
         ON CONFLICT (project_id, from_topic, to_topic) DO UPDATE
            SET status = EXCLUDED.status, decided_by = EXCLUDED.decided_by,
                decided_at = EXCLUDED.decided_at
          WHERE EXCLUDED.status IN ('undone', 'kept_apart')",
    )
    .bind(source)
    .bind(target)
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "DELETE FROM memory.recall_topics WHERE project_id = $1",
        source
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn mark_merged(
    tx: &mut Transaction<'_, Postgres>,
    source: i64,
    target: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE projects.projects SET merged_into_id = $2, merged_at = now()
         WHERE id = $1 OR merged_into_id = $1",
        source,
        target
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "UPDATE projects.projects t
         SET first_seen = LEAST(t.first_seen, s.first_seen),
             last_seen = GREATEST(t.last_seen, s.last_seen)
         FROM projects.projects s WHERE t.id = $2 AND s.id = $1",
        source,
        target
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[cfg(test)]
#[path = "project_merge_db_tests.rs"]
mod db_tests;

#[cfg(test)]
#[path = "project_merge_review_tests.rs"]
mod review_tests;
