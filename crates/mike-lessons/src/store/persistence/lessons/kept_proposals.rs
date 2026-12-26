use sha2::{Digest as _, Sha256};

use super::proposals::{EvidenceWrite, insert_evidence, placed_project};
use crate::store::persistence::PersistError;
use crate::store::persistence::operator_turns::vector_to_text_literal;

pub struct CoveredProposal<'a> {
    pub kind: &'a str,
    pub text: &'a str,
    pub session_db_id: i64,
    pub embedding: Option<(&'a [f32], &'a str)>,
    pub covered_by: &'a str,
    pub reason: &'a str,
}

const KEEP_COVERED: &str = "INSERT INTO memory.lessons
        (project_id, kind_id, text, text_sha256, stage_id, source_turn_id, source_id, session_id,
         embedding, embedding_model, embedded_at, archived_at, archived_reason_id,
         placement_id, placement_covered_by, placement_reason, placed_at)
 SELECT $1, lk.id, $3, $4, ls.id, $5, src.id, $6,
        $7::text::vector, $8::text, CASE WHEN $7::text IS NULL THEN NULL ELSE now() END,
        now(), ar.id, lp.id, $9, $10, now()
   FROM memory.lesson_kinds lk, memory.lesson_stages ls, memory.lesson_sources src,
        memory.lesson_archived_reasons ar, memory.lesson_placements lp
  WHERE lk.code = $2 AND ls.code = 'archived' AND src.code = 'judge'
    AND ar.code = 'covered' AND lp.code = 'nowhere'
 RETURNING id";

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn keep_covered_proposal(
        self,
        covered: CoveredProposal<'_>,
        evidence: EvidenceWrite<'_>,
    ) -> Result<Option<i64>, PersistError> {
        crate::metrics::time_db("keep_covered_proposal", async move {
            let mut tx = self.pool().begin().await?;
            crate::scoped_work::execution::lock_current(&mut tx, "lesson_proposer").await?;
            let Some(project) = placed_project(&mut tx, evidence.operator_turn_id).await? else {
                return Ok(None);
            };
            let sha = Sha256::digest(covered.text.trim().to_lowercase().as_bytes()).to_vec();
            let id: i64 = sqlx::query_scalar(KEEP_COVERED)
                .bind(project)
                .bind(covered.kind)
                .bind(covered.text)
                .bind(sha)
                .bind(evidence.operator_turn_id)
                .bind(covered.session_db_id)
                .bind(covered.embedding.map(|(v, _)| vector_to_text_literal(v)))
                .bind(covered.embedding.map(|(_, model)| model))
                .bind(covered.covered_by)
                .bind(covered.reason)
                .fetch_one(&mut *tx)
                .await?;
            insert_evidence(&mut tx, &evidence).await?;
            tx.commit().await?;
            Ok(Some(id))
        })
        .await
    }
}
