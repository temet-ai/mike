use sqlx::{Connection, PgConnection};

use super::PersistError;
use super::scoped_work::allowance::take_proposer_call;
use super::scoped_work::inputs::Input;
use super::session_claim::{Claimed, Selection, claim_on};
use crate::scoped_work::Executor;

const ACTOR: &str = "lesson_proposer";
const ALLOWANCE: &str = "allowance/lesson_proposer";
const CAUSE: &str = "daily_allowance";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProposalAllowance {
    pub min_confidence: f32,
    pub daily_limit: i64,
    pub reopens_secs: i32,
}

enum Paid {
    Claimed(Option<Input>),
    UsedUp(Input),
}

impl super::eval_repo::EvalDb<'_> {
    pub(crate) async fn correction_is_due(self) -> Result<bool, PersistError> {
        Ok(sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM state.session_work
                               WHERE actor_kind=$1 AND status='pending' AND due_at<=now()) AS "due!""#,
            ACTOR
        )
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn claim_proposal(
        self,
        executor: Executor,
        allowance: ProposalAllowance,
    ) -> Result<Option<Input>, PersistError> {
        crate::metrics::time_db("claim_proposal", async move {
            let mut tx = self.pool.begin().await?;
            let claimed = if lock_pause(&mut tx).await? {
                evidence_only(&mut tx, executor, allowance).await?
            } else {
                match with_call(&mut tx, executor, allowance).await? {
                    Paid::Claimed(input) => input,
                    Paid::UsedUp(finder) => {
                        pause(&mut tx, &finder, allowance).await?;
                        evidence_only(&mut tx, executor, allowance).await?
                    }
                }
            };
            tx.commit().await?;
            Ok(claimed)
        })
        .await
    }
}

async fn lock_pause(conn: &mut PgConnection) -> Result<bool, PersistError> {
    sqlx::query!(
        "INSERT INTO state.session_resource_pause(resource,until_at) VALUES ($1,now())
         ON CONFLICT(resource) DO NOTHING",
        ALLOWANCE
    )
    .execute(&mut *conn)
    .await?;
    Ok(sqlx::query_scalar!(
        r#"WITH held AS (SELECT until_at FROM state.session_resource_pause
                          WHERE resource=$1 FOR UPDATE)
           SELECT until_at>clock_timestamp() AS "paused!" FROM held"#,
        ALLOWANCE
    )
    .fetch_one(conn)
    .await?)
}

async fn claim(
    conn: &mut PgConnection,
    executor: Executor,
    allowance: ProposalAllowance,
    evidence_only: bool,
) -> Result<Option<Claimed>, PersistError> {
    let selection = Selection {
        min_confidence: allowance.min_confidence,
        evidence_only,
        ..Selection::default()
    };
    claim_on(conn, ACTOR, executor, selection).await
}

async fn with_call(
    conn: &mut PgConnection,
    executor: Executor,
    allowance: ProposalAllowance,
) -> Result<Paid, PersistError> {
    let mut attempt = conn.begin().await?;
    let Some(claimed) = claim(&mut attempt, executor, allowance, false).await? else {
        return Ok(Paid::Claimed(None));
    };
    let mut input = claimed.input;
    if claimed.needs_call {
        input.paid_call = take_proposer_call(&mut attempt, allowance.daily_limit).await?;
        if input.paid_call.is_none() {
            attempt.rollback().await?;
            return Ok(Paid::UsedUp(input));
        }
    }
    let outcome = if claimed.needs_call {
        "started"
    } else {
        "evidence_only"
    };
    note(&mut attempt, &input, outcome, None).await?;
    attempt.commit().await?;
    Ok(Paid::Claimed(Some(input)))
}

async fn evidence_only(
    conn: &mut PgConnection,
    executor: Executor,
    allowance: ProposalAllowance,
) -> Result<Option<Input>, PersistError> {
    let Some(claimed) = claim(conn, executor, allowance, true).await? else {
        return Ok(None);
    };
    note(conn, &claimed.input, "evidence_only", None).await?;
    Ok(Some(claimed.input))
}

async fn pause(
    conn: &mut PgConnection,
    finder: &Input,
    allowance: ProposalAllowance,
) -> Result<(), PersistError> {
    let until = sqlx::query_scalar!(
        "UPDATE state.session_resource_pause
            SET until_at=clock_timestamp()+make_interval(secs=>$2::int), cause=$3
          WHERE resource=$1 RETURNING until_at",
        ALLOWANCE,
        allowance.reopens_secs.max(1),
        CAUSE
    )
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE state.session_inputs
            SET result='allowance_spent', refused_by=$3, refusals=refusals+1
          WHERE id=$1 AND generation=$2 AND completed_at IS NULL",
        finder.item,
        finder.revision,
        format!("{ALLOWANCE}: {CAUSE}")
    )
    .execute(&mut *conn)
    .await?;
    note(conn, finder, "used_up", Some(until)).await
}

async fn note(
    conn: &mut PgConnection,
    input: &Input,
    outcome: &str,
    until: Option<chrono::DateTime<chrono::Utc>>,
) -> Result<(), PersistError> {
    sqlx::query!(
        "INSERT INTO state.allowance_claims(resource,input_id,outcome,until_at,claimed_at)
         VALUES ($1,$2,$3,$4,clock_timestamp())",
        ALLOWANCE,
        input.item,
        outcome,
        until
    )
    .execute(conn)
    .await?;
    Ok(())
}
