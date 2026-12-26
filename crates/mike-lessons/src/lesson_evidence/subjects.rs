use chrono::{DateTime, Utc};

use super::keys;
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct LessonSubject {
    pub id: i64,
    pub revision: i32,
    pub project_id: Option<i64>,
    pub topic: Option<String>,
    pub audience: Option<String>,
    pub placement: Option<String>,
    pub covered_by: Option<String>,
    pub archived: Option<String>,
    pub duplicate_of: Option<i64>,
    pub created_at: DateTime<Utc>,
    pub proposal: Option<String>,
}

const SUBJECTS: &str = "SELECT l.id, l.revision, l.project_id, l.topic,
        COALESCE(l.audience_role, l.audience) AS audience, lp.code AS placement,
        l.placement_covered_by AS covered_by, ar.code AS archived,
        l.duplicate_of_id AS duplicate_of, l.created_at, e.proposal
   FROM memory.lessons l
   LEFT JOIN memory.lesson_placements lp ON lp.id = l.placement_id
   LEFT JOIN memory.lesson_archived_reasons ar ON ar.id = l.archived_reason_id
   LEFT JOIN LATERAL (
        SELECT CASE WHEN p.verdict_id IS NOT NULL THEN 'proposal:verdict:' || p.verdict_id
                    WHEN p.interjection_id IS NOT NULL THEN 'proposal:interjection:' || p.interjection_id
                    ELSE 'proposal:finish_check:' || p.finish_check_turn_id END AS proposal
          FROM (SELECT min(q.verdict_id) AS verdict_id, min(q.interjection_id) AS interjection_id,
                       min(q.finish_check_turn_id) AS finish_check_turn_id
                  FROM memory.lesson_proposal_evidence q
                 WHERE q.operator_turn_id = l.source_turn_id
                   AND q.lesson_id IS NOT DISTINCT FROM
                       CASE WHEN ar.code = 'covered' THEN NULL
                            ELSE COALESCE(l.duplicate_of_id, l.id) END
                HAVING count(*) = 1) p) e ON true
  WHERE l.id = ANY($1)";

pub async fn subjects(
    persist: &PersistHandle,
    ids: &[i64],
) -> Result<Vec<LessonSubject>, PersistError> {
    crate::metrics::time_db("lesson_review_subjects", async move {
        Ok(sqlx::query_as(SUBJECTS)
            .bind(ids)
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

impl LessonSubject {
    pub fn key(&self) -> String {
        keys::lesson(self.id, self.revision)
    }
}
