use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{CorrectionCandidate, ProposalSource};
use crate::lesson_proposer::prompt::ProposedLesson;
use crate::store::persistence::PersistError;
use crate::store::persistence::scoped_work::allowance::take_proposer_call;

#[derive(Debug, Serialize, Deserialize)]
pub struct SavedProposal {
    pub candidate: CorrectionCandidate,
    pub proposed: ProposedLesson,
    pub similar: Value,
    pub model: String,
    pub cost_usd: Option<f64>,
    pub generation_id: Option<String>,
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn lock_lesson_proposer(
        self,
    ) -> Result<Option<sqlx::Transaction<'static, sqlx::Postgres>>, PersistError> {
        let mut tx = self.pool.begin().await?;
        let locked: bool =
            sqlx::query_scalar!(r#"SELECT pg_try_advisory_xact_lock(739104721) AS "locked!""#)
                .fetch_one(&mut *tx)
                .await?;
        if locked { Ok(Some(tx)) } else { Ok(None) }
    }

    pub async fn reserve_lesson_proposer_call(self, cap: i64) -> Result<bool, PersistError> {
        let mut conn = self.pool.acquire().await?;
        Ok(take_proposer_call(&mut conn, cap).await?.is_some())
    }

    pub async fn save_lesson_proposal(self, saved: &SavedProposal) -> Result<(), PersistError> {
        let mut tx = self.pool.begin().await?;
        let job = crate::scoped_work::execution::lock_current(&mut tx, "lesson_proposer").await?;
        sqlx::query!(
            "INSERT INTO memory.lesson_proposal_jobs
                (verdict_id, candidate, proposed, \"similar\", model, cost_usd, generation_id, status,
                 interjection_id, finish_check_turn_id)
             VALUES ($1, $2, $3, $4, $5, $6, $7, 'awaiting_embedding', $8, $9)
             ON CONFLICT DO NOTHING",
            saved.candidate.source.verdict_id(),
            sqlx::types::Json(&saved.candidate) as _,
            sqlx::types::Json(&saved.proposed) as _,
            &saved.similar,
            &saved.model,
            saved.cost_usd,
            saved.generation_id.as_deref(),
            saved.candidate.source.interjection_id(),
            saved.candidate.source.finish_check_turn_id(),
        )
        .execute(&mut *tx)
        .await?;
        if let Some(job) = job {
            let result = crate::store::persistence::scoped_work::inputs::Completion::Accepted(
                "proposal",
                saved.candidate.source.id(),
            );
            job.complete_on(&mut tx, result).await?;
            tx.commit().await?;
            crate::scoped_work::execution::postpone(result);
        } else {
            tx.commit().await?;
        }
        Ok(())
    }

    async fn reject_obsolete_lesson_proposals(self) -> Result<(), PersistError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query!(
            "UPDATE memory.lesson_proposal_jobs j SET status = 'rejected', updated_at = NOW()
             WHERE j.status = 'awaiting_embedding' AND j.verdict_id IS NOT NULL AND NOT EXISTS (
                 SELECT 1 FROM memory.lesson_eligible_corrections_v v WHERE v.verdict_id = j.verdict_id
             )",
        ).execute(&mut *tx).await?;
        sqlx::query!(
            "UPDATE memory.lesson_proposal_recovery r SET recovery_state = 'obsolete',
                 disposition_reason = 'No longer the current eligible human correction'
             WHERE r.recovery_state = 'needs_reproposal' AND NOT EXISTS (
                 SELECT 1 FROM memory.lesson_eligible_corrections_v v WHERE v.verdict_id = r.verdict_id
             )",
        ).execute(&mut *tx).await?;
        let followed = super::withdrawn::follow_refutations(&mut tx).await?;
        tx.commit().await?;
        if followed != super::withdrawn::Followed::default() {
            tracing::info!(
                withdrawn = followed.withdrawn,
                restored = followed.restored,
                overruled = followed.overruled,
                "lessons follow what the operator said about the corrections behind them"
            );
        }
        Ok(())
    }

    pub async fn pending_lesson_proposals(
        self,
        limit: i64,
    ) -> Result<Vec<SavedProposal>, PersistError> {
        self.reject_obsolete_lesson_proposals().await?;
        let rows: Vec<sqlx::types::Json<SavedProposal>> = sqlx::query_scalar(
            r#"SELECT jsonb_build_object(
                'candidate', jsonb_set(j.candidate, '{project_id}', to_jsonb(s.project_id)),
                'proposed', j.proposed, 'similar', j."similar", 'model', j.model,
                'cost_usd', j.cost_usd,
                'generation_id', j.generation_id) AS saved
             FROM memory.lesson_proposal_jobs j
             LEFT JOIN memory.turn_verdicts v ON v.id = j.verdict_id
             LEFT JOIN memory.interjections i ON i.id = j.interjection_id
             LEFT JOIN memory.operator_turns c ON c.id = j.finish_check_turn_id
             JOIN sessions.sessions s ON s.id = COALESCE(v.session_id, i.session_id, c.session_id)
             WHERE j.status = 'awaiting_embedding' AND j.next_attempt_at <= NOW()
               AND (j.finish_check_turn_id IS NOT NULL OR s.project_id <> projects.sentinel_id())
             AND (j.interjection_id IS NULL OR EXISTS (
                   SELECT 1 FROM memory.interjection_kinds_v k
                    WHERE k.id = j.interjection_id AND k.kind = 'stage_correction'
                      AND k.refuted_by IS NULL))
             ORDER BY j.updated_at, j.id LIMIT $1"#,
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|row| row.0).collect())
    }

    pub async fn leave_lesson_proposal_open(
        self,
        source: &ProposalSource,
    ) -> Result<(), PersistError> {
        sqlx::query!(
            "UPDATE memory.lesson_proposal_jobs SET updated_at = NOW()
             WHERE verdict_id = $1 OR interjection_id = $2 OR finish_check_turn_id = $3",
            source.verdict_id(),
            source.interjection_id(),
            source.finish_check_turn_id(),
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn touch_lesson_proposal(self, source: &ProposalSource) -> Result<(), PersistError> {
        sqlx::query!(
            "UPDATE memory.lesson_proposal_jobs SET updated_at = NOW(),
                retry_count = least(retry_count + 1, 16),
                next_attempt_at = NOW() + make_interval(secs => least(3600, 15 * power(2, least(retry_count + 1, 12))::integer))
             WHERE verdict_id = $1 OR interjection_id = $2 OR finish_check_turn_id = $3",
            source.verdict_id(),
            source.interjection_id(),
            source.finish_check_turn_id(),
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
