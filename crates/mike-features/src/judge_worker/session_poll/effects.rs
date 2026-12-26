use super::cycle::SessionJudgeCtx;
use super::digest::{JudgeVerdict, outcome_code_to_id};
use super::{
    CircuitBreaker, OpenRouterClient, SessionJudgeConfig, SessionPollDeps,
    resolve_session_judge_runtime, run_poll,
};
use crate::judge_worker::session_end::{live::LivePoll, run::SessionJudgementV3};
use crate::scoped_work::execution;
use crate::state::AppState;
use crate::store::persistence::operator_turns::projection::{
    ProjectionMode, ProjectionParams, project_turn_outcomes_on,
};
use crate::store::persistence::scoped_work::inputs::{Completion, Input, Step};
use crate::store::persistence::session_embeddings::RelatedSessions;
use crate::store::persistence::{PersistError, SessionForJudgment, judge as store, session_end};
use chrono::Utc;
use std::time::Duration;
use uuid::Uuid;

pub(crate) fn failed() {
    execution::postpone(Completion::Failure("judge_failed"));
}
pub(super) fn deferred() {
    execution::postpone(Completion::Wait("admission", 60));
}

pub(crate) async fn judge(
    state: AppState,
    job: Input,
    llm: OpenRouterClient,
) -> Result<Completion, PersistError> {
    let Some(db) = state.persist.as_ref() else {
        return Ok(Completion::Skip);
    };
    let config = state.config().sections.get::<SessionJudgeConfig>();
    let mut runtime = resolve_session_judge_runtime(&state.in_force.settings(), &config);
    runtime.batch_size = 1;
    if runtime.live_bundle_id <= 0 {
        let age = i32::try_from(runtime.min_session_age_secs).unwrap_or(i32::MAX);
        let remaining = sqlx::query_scalar!(
            "SELECT ceil(extract(epoch FROM last_active_at+make_interval(secs=>$2::int)-now()))::int
             FROM sessions.session_lifecycle WHERE session_id=$1",job.claim.session_id(),age)
        .fetch_optional(db.pool())
        .await?
        .flatten()
        .unwrap_or(0);
        if remaining >= 0 && age > 0 {
            return Ok(Completion::Wait("settling", remaining + 1));
        }
    }
    let mut breaker = CircuitBreaker::new(
        config.circuit_breaker_threshold,
        Duration::from_secs(config.circuit_breaker_cooldown_base_secs),
        Duration::from_secs(config.circuit_breaker_cooldown_max_secs),
    );
    let poll = SessionPollDeps {
        persist: db,
        llm: &llm.with_timeout(Duration::from_secs(config.request_timeout_secs)),
        embedding: &state.embedding_service(),
        key_slot: &state.steerer_openrouter_key,
        config: &config,
        toggles: &state.in_force,
        settings: &state.in_force,
        v3_configs: &Default::default(),
    };
    run_poll(&poll, &runtime, &mut breaker).await;
    Ok(Completion::Empty)
}

pub(crate) async fn legacy(
    ctx: &SessionJudgeCtx<'_>,
    job: &Input,
    session: &SessionForJudgment,
    verdict: &JudgeVerdict,
    neighbours: &[Uuid],
    digest: &[u8],
) -> Result<Option<i64>, PersistError> {
    let mut tx = ctx.persist.pool().begin().await?;
    job.lock(&mut tx).await?;
    let id = if session.needs_verdict {
        Some(
            store::insert_session_verdict(
                &mut *tx,
                store::SessionVerdictInsert {
                    session_db_id: session.session_db_id,
                    outcome_id: outcome_code_to_id(&verdict.outcome),
                    quality_score: (!verdict.quality_unknown)
                        .then_some(verdict.quality_score.clamp(0.0, 1.0)),
                    rationale: Some(&verdict.rationale),
                    judge_model: &ctx.runtime.model,
                    rubric_version: ctx.rubric_version,
                    judged_at: Utc::now(),
                    bundle_id: ctx.runtime.bundle_id,
                },
            )
            .await?,
        )
    } else {
        None
    };
    store::record_judge_attempt(
        &mut *tx,
        session.session_db_id,
        &ctx.runtime.model,
        ctx.rubric_version,
        Utc::now(),
        false,
    )
    .await?;
    sqlx::query!(
        "UPDATE session_judges.attempts SET last_digest_sha256=$4
        WHERE session_id=$1 AND judge_model=$2 AND rubric_version=$3",
        session.session_db_id,
        &ctx.runtime.model,
        ctx.rubric_version,
        digest
    )
    .execute(&mut *tx)
    .await?;
    let related = RelatedSessions::by_centroid(neighbours);
    save(tx, job, id, verdict, related, &[]).await?;
    Ok(id)
}

pub(crate) async fn v3(
    poll: &LivePoll<'_>,
    job: &Input,
    row: &session_end::SessionVerdictV3Row<'_>,
    judged: &SessionJudgementV3,
    previous: Option<i64>,
) -> Result<i64, PersistError> {
    let mut tx = poll.persist.pool().begin().await?;
    job.lock(&mut tx).await?;
    let id = session_end::insert_v3_on(&mut *tx, row).await?;
    store::record_judge_attempt(
        &mut *tx,
        row.session_db_id,
        row.judge_model,
        row.rubric_version,
        Utc::now(),
        false,
    )
    .await?;
    let mut turns = Vec::new();
    if let Some(turn) = row.end_turn_id {
        turns.push(turn);
        turns.extend(previous.filter(|p| *p != turn));
    }
    let verdict = judged.verdict.legacy();
    save(
        tx,
        job,
        Some(id),
        &verdict,
        RelatedSessions::NOT_READ,
        &turns,
    )
    .await?;
    Ok(id)
}

pub(crate) async fn save(
    mut tx: sqlx::Transaction<'_, sqlx::Postgres>,
    job: &Input,
    id: Option<i64>,
    verdict: &JudgeVerdict,
    related: RelatedSessions<'_>,
    turns: &[i64],
) -> Result<(), PersistError> {
    let content =
        serde_json::to_value(verdict).map_err(|e| PersistError::DataInvariant(e.to_string()))?;
    sqlx::query!(
        "INSERT INTO state.session_judge_effects
            (input_id,verdict_id,content,neighbours,turns,related_by)
         VALUES($1,$2,$3,$4,$5,$6)",
        job.item,
        id,
        content,
        related.ids,
        turns,
        related.picked_by
    )
    .execute(&mut *tx)
    .await?;
    job.enqueue(
        &mut tx,
        "judge_effect",
        &Step {
            event: "effect",
            source_id: job.item,
            deadline: Utc::now(),
            instance: "default",
            precedence: 0,
        },
    )
    .await?;
    let done = id.map_or(Completion::Accepted("overview", job.item), |i| {
        Completion::Accepted("session_verdict", i)
    });
    job.complete_on(&mut tx, done).await?;
    tx.commit().await?;
    execution::postpone(done);
    Ok(())
}

pub(crate) async fn apply(state: AppState, job: Input) -> Result<Completion, PersistError> {
    let Some(db) = state.persist.as_ref() else {
        return Ok(Completion::Skip);
    };
    let config = state.config().sections.get::<SessionJudgeConfig>();
    let runtime = resolve_session_judge_runtime(&state.in_force.settings(), &config);
    let params = ProjectionParams {
        live_bundle_id: runtime.turn_judge_live_bundle_id,
        confidence_threshold: runtime.turn_confidence_threshold,
        mode: ProjectionMode::Apply,
        session_judge_live_bundle_id: runtime.live_bundle_id,
    };
    publish(db, &job, &params).await
}

pub(crate) async fn publish(
    db: &crate::store::persistence::PersistHandle,
    job: &Input,
    params: &ProjectionParams,
) -> Result<Completion, PersistError> {
    let mut tx = db.pool().begin().await?;
    job.lock(&mut tx).await?;
    let Some(row) = sqlx::query!(
        r#"SELECT e.*, (w.pending_generation = $3 AND NOT EXISTS (
              SELECT 1 FROM session_judges.verdicts v
               WHERE v.session_id=w.session_id AND v.mode = 'live'
                 AND v.id IS DISTINCT FROM e.verdict_id AND v.judged_at>e.judged_at
           )) AS "latest!"
           FROM state.session_judge_effects e
           JOIN state.session_inputs i ON i.id=e.input_id
           JOIN state.session_work source ON source.id=i.work_id
           JOIN state.session_work w ON w.session_id=source.session_id AND w.id=$2
           WHERE e.input_id=$1 AND w.actor_kind='judge_effect' FOR UPDATE OF e"#,
        job.source_id,
        job.claim.id,
        job.revision,
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(Completion::Skip);
    };
    if row.latest {
        let verdict: JudgeVerdict = serde_json::from_value(row.content)
            .map_err(|e| PersistError::DataInvariant(e.to_string()))?;
        update_summary(
            &mut tx,
            job.session_uuid,
            &verdict,
            RelatedSessions {
                ids: &row.neighbours,
                picked_by: row.related_by.as_deref(),
            },
            row.verdict_id,
            row.judged_at,
        )
        .await?;
    }
    if params.live_bundle_id > 0 && !row.turns.is_empty() {
        project_turn_outcomes_on(&mut tx, &row.turns, params).await?;
    }
    sqlx::query!(
        "DELETE FROM state.session_judge_effects WHERE input_id=$1",
        job.source_id
    )
    .execute(&mut *tx)
    .await?;
    let done = Completion::Accepted("judge_effect", job.source_id);
    job.complete_on(&mut tx, done).await?;
    tx.commit().await?;
    Ok(done)
}

async fn update_summary(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    uuid: Uuid,
    verdict: &JudgeVerdict,
    related: RelatedSessions<'_>,
    verdict_id: Option<i64>,
    judged_at: chrono::DateTime<Utc>,
) -> Result<(), PersistError> {
    let overview = verdict.overview.trim();
    if !overview.is_empty() && verdict.outcome != "unknown" {
        sqlx::query!(
            "UPDATE sessions.sessions SET overview=$2,overview_generated_at=$3
             WHERE session_uuid=$1 AND (overview IS NULL OR overview_generated_at <= $3)",
            uuid,
            overview,
            judged_at
        )
        .execute(&mut **tx)
        .await?;
    }
    sqlx::query!(
        "INSERT INTO memory.session_knowledge AS k
            (session_id,topics,learnings,related_session_ids,verdict_id,generated_at,related_by)
         VALUES ($1,$2,$3,$4,$5,$6,$7)
         ON CONFLICT (session_id) DO UPDATE SET
           topics=EXCLUDED.topics,learnings=EXCLUDED.learnings,
           related_session_ids=EXCLUDED.related_session_ids,verdict_id=EXCLUDED.verdict_id,
           generated_at=EXCLUDED.generated_at,related_by=EXCLUDED.related_by
         WHERE k.generated_at<=EXCLUDED.generated_at",
        uuid,
        &verdict.topics,
        &verdict.learnings,
        related.ids,
        verdict_id,
        judged_at,
        related.picked_by,
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub(super) struct LegacyResult {
    pub session_uuid: Uuid,
    pub verdict: JudgeVerdict,
    pub neighbour_ids: Vec<Uuid>,
    pub digest: Vec<u8>,
    pub attempted_at: chrono::DateTime<Utc>,
}

impl LegacyResult {
    pub(super) async fn store(
        self,
        ctx: &SessionJudgeCtx<'_>,
        breaker: &mut CircuitBreaker,
        session: &SessionForJudgment,
    ) -> Option<i64> {
        if let Some(job) = execution::current() {
            let stored = legacy(
                ctx,
                &job,
                session,
                &self.verdict,
                &self.neighbour_ids,
                &self.digest,
            )
            .await;
            return committed(stored).flatten();
        }
        let written = super::verdict_write::write_verdict_and_related(
            ctx,
            breaker,
            session,
            self.session_uuid,
            self.verdict,
            self.neighbour_ids,
        )
        .await;
        super::verdict_write::record_attempt(ctx, session, self.attempted_at, written.is_err())
            .await;
        if written.is_ok() {
            super::digest_repeat::remember(ctx, session, &self.digest).await;
        }
        written.ok().flatten()
    }
}

pub(crate) fn committed<T>(result: Result<T, PersistError>) -> Option<T> {
    result
        .map_err(|error| {
            tracing::warn!(%error,"session commit failed");
            failed();
        })
        .ok()
}
