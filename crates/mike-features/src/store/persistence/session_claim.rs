use super::PersistError;
use super::proposal_claim::ProposalAllowance;
use super::scoped_work::inputs::Input;
use crate::scoped_work::{ActorId, Executor, SubjectRef, WorkClaim, WorkKey};

#[derive(Default)]
pub struct Selection<'a> {
    pub only_session: Option<i64>,
    pub model: &'a str,
    pub rubric: i32,
    pub daily_limit: i64,
    pub min_confidence: f32,
    pub evidence_only: bool,
}

pub(super) struct Claimed {
    pub input: Input,
    pub needs_call: bool,
}

impl super::eval_repo::EvalDb<'_> {
    pub async fn claim_correction(
        self,
        allowance: ProposalAllowance,
    ) -> Result<Option<Input>, PersistError> {
        let (Some(machine), Some(boot_id)) =
            (self.host_machine(), crate::mike_state::current_boot())
        else {
            return Ok(None);
        };
        if !self
            .may_execute_worker(&crate::worker_roles::LESSON_PROPOSER)
            .await
        {
            return Ok(None);
        }
        self.recover_session_work("lesson_proposer").await?;
        self.claim_proposal(Executor { machine, boot_id }, allowance)
            .await
    }

    pub(crate) async fn end_turnless_steps(self, waited_secs: i32) -> Result<i64, PersistError> {
        crate::metrics::time_db("end_turnless_steps", async move {
            let mut tx = self.pool.begin().await?;
            let work = sqlx::query_file_scalar!(
                "src/store/persistence/lock_turnless_steps.sql",
                waited_secs
            )
            .fetch_all(&mut *tx)
            .await?;
            if work.is_empty() {
                return Ok(0);
            }
            let ended = sqlx::query_file_scalar!(
                "src/store/persistence/end_turnless_steps.sql",
                &work,
                waited_secs
            )
            .fetch_one(&mut *tx)
            .await?;
            tx.commit().await?;
            Ok(ended)
        })
        .await
    }

    pub(crate) async fn settle_left_out(
        self,
        actor: &str,
        batch: u32,
    ) -> Result<u64, PersistError> {
        crate::metrics::time_db("settle_left_out", async move {
            let settled = sqlx::query_file!(
                "src/store/persistence/settle_left_out.sql",
                actor,
                i64::from(batch)
            )
            .execute(&self.pool)
            .await?;
            Ok(settled.rows_affected())
        })
        .await
    }

    pub(crate) async fn claim_input(
        self,
        actor: &str,
        executor: Executor,
        q: Selection<'_>,
    ) -> Result<Option<Input>, PersistError> {
        crate::metrics::time_db("claim_session_input", async move {
            let mut conn = self.pool.acquire().await?;
            let claimed = claim_on(&mut conn, actor, executor, q).await?;
            Ok(claimed.map(|c| c.input))
        })
        .await
    }
}

pub(super) async fn claim_on(
    conn: &mut sqlx::PgConnection,
    actor: &str,
    executor: Executor,
    q: Selection<'_>,
) -> Result<Option<Claimed>, PersistError> {
    let row = sqlx::query_file!(
        "src/store/persistence/claim_input.sql",
        actor,
        executor.machine,
        executor.boot_id,
        q.only_session,
        q.model,
        q.rubric,
        q.daily_limit,
        q.min_confidence,
        q.evidence_only
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|r| Claimed {
        needs_call: r.needs_call,
        input: Input {
            claim: WorkClaim {
                id: r.id,
                key: WorkKey {
                    subject: SubjectRef::Session(r.session_id),
                    actor: ActorId {
                        kind: actor.to_owned(),
                        instance: r.actor_instance,
                    },
                    purpose: r.purpose,
                },
                fence: r.fence,
                generation: r.claimed_generation,
                executor,
                expires_at: r.expires_at,
                input_changed_at: r.changed_at,
                input_turn_id: r.turn_id,
            },
            item: r.item,
            revision: r.revision,
            event: r.event,
            source_id: r.source_id,
            request_id: r.request_id,
            failures: r.failures,
            session_uuid: r.session_uuid,
            answers: r.answers,
            paid_call: None,
        },
    }))
}
