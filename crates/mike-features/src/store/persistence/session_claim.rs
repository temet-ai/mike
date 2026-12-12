use super::PersistError;
use super::scoped_work::inputs::Input;
use crate::scoped_work::{ActorId, Executor, SubjectRef, WorkClaim, WorkKey};

#[derive(Default)]
pub struct Selection<'a> {
    pub only_session: Option<i64>,
    pub model: &'a str,
    pub rubric: i32,
    pub daily_limit: i64,
}

impl super::eval_repo::EvalDb<'_> {
    pub async fn claim_correction(self) -> Result<Option<Input>, PersistError> {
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
        self.claim_input(
            "lesson_proposer",
            Executor { machine, boot_id },
            Selection::default(),
        )
        .await
    }

    pub(crate) async fn claim_input(
        self,
        actor: &str,
        executor: Executor,
        q: Selection<'_>,
    ) -> Result<Option<Input>, PersistError> {
        crate::metrics::time_db("claim_session_input", async move {
            let row = sqlx::query_file!(
                "src/store/persistence/claim_input.sql",
                actor,
                executor.machine,
                executor.boot_id,
                q.only_session,
                q.model,
                q.rubric,
                q.daily_limit
            )
            .fetch_optional(&self.pool)
            .await?;
            Ok(row.map(|r| Input {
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
            }))
        })
        .await
    }
}
