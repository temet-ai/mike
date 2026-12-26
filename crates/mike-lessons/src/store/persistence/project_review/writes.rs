use sqlx::PgConnection;
use sqlx::types::Json;

use super::super::PersistError;
use super::super::project_work::Claim;
use crate::project_review::assessment::{Assessment, Key};
use crate::project_review::decide::{NewQuestion, Settled};

pub struct NewVersion<'a> {
    pub body: &'a Assessment,
    pub read: &'a [i64],
    pub model: &'a str,
    pub rubric: &'a str,
}

pub async fn lock_lessons(conn: &mut PgConnection, ids: &[i64]) -> Result<(), PersistError> {
    sqlx::query("SELECT id FROM memory.lessons WHERE id = ANY($1) ORDER BY id FOR UPDATE")
        .bind(ids)
        .execute(conn)
        .await?;
    Ok(())
}

pub async fn retire_disputed(conn: &mut PgConnection, ids: &[i64]) -> Result<(), PersistError> {
    sqlx::query(
        "UPDATE memory.lessons
            SET retired_at = now(), retired_kind = 'outcome',
                retired_reason = 'Project review withdrew this rule after a correction to its use. See the review for the cited verdict.'
          WHERE id = ANY($1) AND retired_at IS NULL AND archived_at IS NULL",
    )
    .bind(ids)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn give_only_for_prompts(
    conn: &mut PgConnection,
    ids: &[i64],
) -> Result<(), PersistError> {
    sqlx::query(
        "INSERT INTO memory.lesson_routes AS r (lesson_id, project_id, route, revision, prompt_only_at)
         SELECT l.id, l.project_id, 'injection', l.revision, now()
           FROM memory.lessons l
          WHERE l.id = ANY($1) AND l.project_id IS NOT NULL
         ON CONFLICT (lesson_id) DO UPDATE SET prompt_only_at = EXCLUDED.prompt_only_at
          WHERE r.prompt_only_at IS NULL",
    )
    .bind(ids)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn insert_version(
    conn: &mut PgConnection,
    claim: &Claim,
    new: &NewVersion<'_>,
) -> Result<i64, PersistError> {
    let id: Option<i64> = sqlx::query_scalar(
        "INSERT INTO state.actor_checkpoints
             (project_work_id, version, input_done, fence, rubric, model, read_calls, body)
         SELECT $1, $2, false, $3, $4, $5, $6, $7
          WHERE (SELECT coalesce(max(version), 0) FROM state.actor_checkpoints
                  WHERE project_work_id = $1) = $2 - 1
         RETURNING id",
    )
    .bind(claim.id)
    .bind(new.body.version)
    .bind(claim.fence)
    .bind(new.rubric)
    .bind(new.model)
    .bind(new.read)
    .bind(Json(new.body))
    .fetch_optional(conn)
    .await?;
    id.ok_or_else(|| {
        PersistError::DataInvariant("a newer review of this project was accepted".into())
    })
}

pub async fn close_questions(
    conn: &mut PgConnection,
    work: i64,
    version: i64,
    settled: &[Settled],
) -> Result<(), PersistError> {
    let rows: Vec<serde_json::Value> = settled
        .iter()
        .map(|s| serde_json::json!({"id": s.question, "answer": s.answer, "evidence": s.evidence}))
        .collect();
    sqlx::query(
        "UPDATE state.project_review_questions q
            SET closed_by = $2, closed_reason = coalesce(nullif(s.answer, ''), 'settled'),
                closed_evidence = s.evidence
           FROM jsonb_to_recordset($3) AS s(id bigint, answer text, evidence bigint[])
          WHERE q.id = s.id AND q.project_work_id = $1 AND q.closed_reason IS NULL",
    )
    .bind(work)
    .bind(version)
    .bind(Json(rows))
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn follow_rewordings(conn: &mut PgConnection, work: i64) -> Result<(), PersistError> {
    sqlx::query(
        "UPDATE state.project_review_questions q
            SET lesson_id = n.id, lesson_revision = n.revision
           FROM (SELECT DISTINCT ON (r.to_lesson_id) r.to_lesson_id AS old, l.id, l.revision
                   FROM memory.lesson_relations r
                   JOIN memory.lesson_relation_kinds k ON k.id = r.kind_id AND k.code = 'supersedes'
                   JOIN memory.lesson_relation_methods m ON m.id = r.method_id AND m.code = 'rewritten'
                   JOIN memory.lesson_relation_statuses s ON s.id = r.status_id AND s.code = 'confirmed'
                   JOIN memory.lessons l ON l.id = r.from_lesson_id AND l.archived_at IS NULL
                  WHERE r.to_lesson_id IN (SELECT lesson_id FROM state.project_review_questions
                                            WHERE project_work_id = $1 AND closed_reason IS NULL)
                  ORDER BY r.to_lesson_id, l.id) n
          WHERE q.lesson_id = n.old AND q.project_work_id = $1 AND q.closed_reason IS NULL",
    )
    .bind(work)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn close_unused_questions(
    conn: &mut PgConnection,
    work: i64,
    version: Option<i64>,
) -> Result<(), PersistError> {
    sqlx::query(
        "UPDATE state.project_review_questions q
            SET closed_by = $2, closed_reason = 'the lesson is no longer in use'
           FROM memory.lessons l
          WHERE l.id = q.lesson_id AND (l.archived_at IS NOT NULL OR l.retired_at IS NOT NULL)
            AND q.project_work_id = $1 AND q.closed_reason IS NULL",
    )
    .bind(work)
    .bind(version)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn open_questions(
    conn: &mut PgConnection,
    work: i64,
    version: i64,
    opened: &[NewQuestion],
) -> Result<(), PersistError> {
    let rows: Vec<serde_json::Value> = opened
        .iter()
        .map(|q| {
            serde_json::json!({
                "lesson_id": q.lesson_id, "revision": q.revision, "question": q.question,
                "waits_for": q.waits_for, "evidence": q.evidence,
            })
        })
        .collect();
    sqlx::query(
        "INSERT INTO state.project_review_questions
             (project_work_id, lesson_id, lesson_revision, question, waits_for, evidence, opened_by)
         SELECT $1, n.lesson_id, n.revision, n.question, n.waits_for, n.evidence, $2
           FROM jsonb_to_recordset($3)
                AS n(lesson_id bigint, revision int, question text, waits_for text, evidence bigint[])
           JOIN memory.lessons l ON l.id = n.lesson_id
          WHERE NOT EXISTS (SELECT 1 FROM state.project_review_questions q
                             WHERE q.project_work_id = $1 AND q.lesson_id = n.lesson_id
                               AND q.closed_reason IS NULL)",
    )
    .bind(work)
    .bind(version)
    .bind(Json(rows))
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn mark_questions_shown(
    conn: &mut PgConnection,
    version: i64,
    shown: &[i64],
) -> Result<(), PersistError> {
    sqlx::query("UPDATE state.project_review_questions SET last_shown_by = $1 WHERE id = ANY($2)")
        .bind(version)
        .bind(shown)
        .execute(conn)
        .await?;
    Ok(())
}

pub async fn mark_carries_read(
    conn: &mut PgConnection,
    work: i64,
    version: i64,
    shown: &[i64],
) -> Result<(), PersistError> {
    let marked = sqlx::query(
        "UPDATE state.project_review_carries SET accepted_by = $2
          WHERE checkpoint_id = ANY($3) AND project_work_id = $1 AND accepted_by IS NULL",
    )
    .bind(work)
    .bind(version)
    .bind(shown)
    .execute(conn)
    .await?
    .rows_affected();
    if usize::try_from(marked) == Ok(shown.len()) {
        return Ok(());
    }
    Err(PersistError::DataInvariant(format!(
        "{marked} of {} reviews of merged projects were still to be read",
        shown.len()
    )))
}

pub async fn drop_exceptions(
    conn: &mut PgConnection,
    work: i64,
    through: Key,
    read: &[i64],
) -> Result<(), PersistError> {
    sqlx::query(
        "DELETE FROM state.project_review_exceptions e
          WHERE e.project_work_id = $1
            AND (e.supplied_item_id = ANY($4)
                 OR (NOT e.unread AND (e.judged_at, e.supplied_item_id) <= ($2, $3))
                 OR NOT EXISTS (SELECT 1 FROM decisions.independent_supply_verdicts v
                                 WHERE v.supplied_item_id = e.supplied_item_id
                                   AND v.available_at = e.judged_at))",
    )
    .bind(work)
    .bind(through.judged_at)
    .bind(through.item_id)
    .bind(read)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn settle(
    conn: &mut PgConnection,
    claim: &Claim,
    through: Key,
    due_in: chrono::Duration,
    result: &str,
) -> Result<(), PersistError> {
    sqlx::query(include_str!("settle.sql"))
        .bind(claim.id)
        .bind(claim.fence)
        .bind(through.judged_at)
        .bind(through.item_id)
        .bind(due_in.as_seconds_f64())
        .bind(result)
        .execute(conn)
        .await?;
    Ok(())
}
