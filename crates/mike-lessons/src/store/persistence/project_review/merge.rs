use sqlx::PgConnection;

const SURVIVOR: &str =
    "INSERT INTO state.project_work (project_id, purpose, read_judged_at, read_item_id)
 SELECT $2, 'memory_review', now() - interval '24 hours', 0
  WHERE EXISTS (SELECT 1 FROM state.project_work w
                 WHERE w.project_id = $1 AND w.purpose = 'memory_review' AND w.closed_at IS NULL)
 ON CONFLICT (project_id, purpose) DO NOTHING";

const LOCK: &str = "SELECT id, project_id FROM state.project_work
 WHERE project_id IN ($1, $2) AND purpose = 'memory_review' AND closed_at IS NULL
 ORDER BY id FOR UPDATE";

const FENCE: &str = "UPDATE state.project_work
   SET fence = fence + 1, machine_uuid = NULL, boot_id = NULL, expires_at = NULL, updated_at = now()
 WHERE id = $1";

const QUESTIONS: &str = "UPDATE state.project_review_questions
   SET project_work_id = $2, source_work_id = coalesce(source_work_id, $1), last_shown_by = NULL
 WHERE project_work_id = $1 AND closed_reason IS NULL";

const CARRIES: &str = "UPDATE state.project_review_carries SET project_work_id = $2
 WHERE project_work_id = $1 AND accepted_by IS NULL";

const LAST_VERSION: &str =
    "INSERT INTO state.project_review_carries (checkpoint_id, project_work_id)
 SELECT c.id, $2 FROM state.actor_checkpoints c
  WHERE c.project_work_id = $1 ORDER BY c.version DESC LIMIT 1
 ON CONFLICT (checkpoint_id) DO NOTHING";

const EXCEPTIONS: &str = include_str!("merge_exceptions.sql");

pub async fn carry_review(
    conn: &mut PgConnection,
    source: i64,
    target: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(SURVIVOR)
        .bind(source)
        .bind(target)
        .execute(&mut *conn)
        .await?;
    let rows: Vec<(i64, i64)> = sqlx::query_as(LOCK)
        .bind(source)
        .bind(target)
        .fetch_all(&mut *conn)
        .await?;
    let row_of = |project: i64| rows.iter().find(|row| row.1 == project).map(|row| row.0);
    let Some(survivor) = row_of(target) else {
        return Ok(());
    };
    sqlx::query(EXCEPTIONS)
        .bind(source)
        .bind(row_of(source))
        .bind(survivor)
        .execute(&mut *conn)
        .await?;
    sqlx::query(FENCE)
        .bind(survivor)
        .execute(&mut *conn)
        .await?;
    let Some(closing) = row_of(source) else {
        return Ok(());
    };
    sqlx::query(QUESTIONS)
        .bind(closing)
        .bind(survivor)
        .execute(&mut *conn)
        .await?;
    sqlx::query(CARRIES)
        .bind(closing)
        .bind(survivor)
        .execute(&mut *conn)
        .await?;
    sqlx::query(LAST_VERSION)
        .bind(closing)
        .bind(survivor)
        .execute(&mut *conn)
        .await?;
    Ok(())
}
