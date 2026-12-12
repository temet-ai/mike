use super::cycle::SessionJudgeCtx;
use super::digest::{JudgeVerdict, outcome_code_to_id};
use super::{
    CircuitBreaker, OpenRouterClient, SessionJudgeConfig, SessionPollDeps,
    resolve_session_judge_runtime, run_poll,
};
use crate::judge_worker::session_end::{live::LivePoll, run::SessionJudgementV3};
use crate::scoped_work::execution;
use crate::state::AppState;
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::operator_turns::projection::{ProjectionMode, ProjectionParams};
use crate::store::persistence::scoped_work::inputs::{Completion, Input, Step};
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
) -> Result<(), PersistError> {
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
    save(tx, job, id, verdict, neighbours, &[]).await
}

pub(crate) async fn v3(
    poll: &LivePoll<'_>,
    job: &Input,
    row: &session_end::SessionVerdictV3Row<'_>,
    judged: &SessionJudgementV3,
    previous: Option<i64>,
) -> Result<(), PersistError> {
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
    save(tx, job, Some(id), &judged.verdict.legacy(), &[], &turns).await
}

async fn save(
    mut tx: sqlx::Transaction<'_, sqlx::Postgres>,
    job: &Input,
    id: Option<i64>,
    verdict: &JudgeVerdict,
    neighbours: &[Uuid],
    turns: &[i64],
) -> Result<(), PersistError> {
    let content =
        serde_json::to_value(verdict).map_err(|e| PersistError::DataInvariant(e.to_string()))?;
    sqlx::query!(
        "INSERT INTO state.session_judge_effects(input_id,verdict_id,content,neighbours,turns)
         VALUES($1,$2,$3,$4,$5)",
        job.item,
        id,
        content,
        neighbours,
        turns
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
    let Some(row) = sqlx::query!(
        "SELECT * FROM state.session_judge_effects WHERE input_id=$1",
        job.source_id
    )
    .fetch_optional(db.pool())
    .await?
    else {
        return Ok(Completion::Skip);
    };
    let newer=sqlx::query_scalar!(
        "SELECT id FROM session_judges.verdicts WHERE session_id=$1 AND mode='live' AND judged_at>$2
            AND id IS DISTINCT FROM $3 ORDER BY judged_at DESC LIMIT 1",job.claim.session_id(),row.judged_at,row.verdict_id)
        .fetch_optional(db.pool()).await?;
    let verdict: JudgeVerdict = serde_json::from_value(row.content)
        .map_err(|e| PersistError::DataInvariant(e.to_string()))?;
    let uuid = job.session_uuid;
    if newer.is_none() {
        update_summary(
            db,
            uuid,
            &verdict,
            &row.neighbours,
            row.verdict_id,
            row.judged_at,
        )
        .await?;
    }
    let config = state.config().sections.get::<SessionJudgeConfig>();
    let runtime = resolve_session_judge_runtime(&state.in_force.settings(), &config);
    if runtime.turn_judge_live_bundle_id > 0 && !row.turns.is_empty() {
        let params = ProjectionParams {
            live_bundle_id: runtime.turn_judge_live_bundle_id,
            confidence_threshold: runtime.turn_confidence_threshold,
            mode: ProjectionMode::Apply,
            session_judge_live_bundle_id: runtime.live_bundle_id,
        };
        db.project_turn_outcomes(&row.turns, &params).await?;
    }
    super::verdict_write::refresh_vector_post_verdict(
        db,
        &state.embedding_service(),
        uuid,
        &uuid.to_string(),
    )
    .await;
    complete_effect(db, &job).await
}

async fn complete_effect(
    db: &crate::store::persistence::PersistHandle,
    job: &Input,
) -> Result<Completion, PersistError> {
    let done = Completion::Accepted("judge_effect", job.source_id);
    let mut tx = db.pool().begin().await?;
    job.lock(&mut tx).await?;
    sqlx::query!(
        "DELETE FROM state.session_judge_effects WHERE input_id=$1",
        job.source_id
    )
    .execute(&mut *tx)
    .await?;
    job.complete_on(&mut tx, done).await?;
    tx.commit().await?;
    Ok(done)
}

async fn update_summary(
    db: &crate::store::persistence::PersistHandle,
    uuid: Uuid,
    verdict: &JudgeVerdict,
    neighbours: &[Uuid],
    verdict_id: Option<i64>,
    judged_at: chrono::DateTime<Utc>,
) -> Result<(), PersistError> {
    let overview = verdict.overview.trim();
    if !overview.is_empty() && verdict.outcome != "unknown" {
        db.set_session_overview_generated(uuid, overview, judged_at)
            .await?;
    }
    db.knowledge()
        .upsert_session_knowledge(
            uuid,
            &verdict.topics,
            &verdict.learnings,
            neighbours,
            verdict_id,
        )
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
    ) -> bool {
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
            return committed(stored);
        }
        let stored = super::verdict_write::write_verdict_and_related(
            ctx,
            breaker,
            session,
            self.session_uuid,
            self.verdict,
            self.neighbour_ids,
        )
        .await;
        super::verdict_write::record_attempt(ctx, session, self.attempted_at, !stored).await;
        if stored {
            super::digest_repeat::remember(ctx, session, &self.digest).await;
        }
        stored
    }
}

pub(crate) fn committed(result: Result<(), PersistError>) -> bool {
    if let Err(error) = result {
        tracing::warn!(%error,"session commit failed");
        failed();
        return false;
    }
    true
}
