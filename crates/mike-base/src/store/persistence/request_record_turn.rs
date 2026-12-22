use sqlx::{Postgres, Transaction};

use super::PersistError;
use super::request_ids::reserve_turn_id;
use super::request_lifecycle_close::{close_open_turn_for_session, find_open_turn_for_session};
use super::turn_lifecycle::inheritance::{InheritanceFacts, inherited_turn_for};
use super::turn_lifecycle::{
    self, TurnLifecycleCtx, close_predecessor_turn_and_materialize, extend_open_turn,
    materialize_turn_aggregates, opened_by_code, prompt_in_loop,
};
use crate::wire::genuine::disposition::TurnDisposition;

pub struct TurnFacts<'a> {
    pub inheritance: InheritanceFacts<'a>,
    pub project_id: i64,
    pub disposition: TurnDisposition,
    pub human_prompt: &'a str,
    pub subagent_persona: Option<&'a str>,
    pub inherits_turn: bool,
    pub main_lane_without_agent: bool,
    pub aborted: bool,
}

impl TurnFacts<'_> {
    fn waits_for_dispatch(&self) -> bool {
        self.inherits_turn && self.inheritance.claude_code_agent_id.is_some()
    }

    fn session_db_id(&self) -> i64 {
        self.inheritance.session_db_id
    }

    fn request_db_id(&self) -> i64 {
        self.inheritance.request_db_id
    }
}

#[derive(Debug, Default)]
pub struct TurnPlan {
    pub join: Option<i64>,
    pub closed_turn_id: Option<i64>,
    pub waits_for_dispatch: bool,
    close_with_evidence: Option<i64>,
    open: Option<(i64, &'static str)>,
    extend: Option<i64>,
    bump_end: Option<i64>,
    materialize: Option<i64>,
}

impl TurnPlan {
    fn joined(turn_id: i64) -> Self {
        Self {
            join: Some(turn_id),
            materialize: Some(turn_id),
            ..Self::default()
        }
    }
}

pub async fn plan_turn(
    tx: &mut Transaction<'_, Postgres>,
    facts: &TurnFacts<'_>,
) -> Result<TurnPlan, PersistError> {
    if facts.inherits_turn
        && let Some(turn_id) = inherited_turn_for(tx, &facts.inheritance).await?
    {
        return Ok(TurnPlan::joined(turn_id));
    }
    if facts.waits_for_dispatch() {
        return Ok(TurnPlan {
            waits_for_dispatch: true,
            ..TurnPlan::default()
        });
    }
    let disposition = prompt_in_loop::resolve_disposition_before_row(
        tx,
        facts.disposition,
        &prompt_in_loop::PromptInLoopFacts {
            session_db_id: facts.session_db_id(),
            request_db_id: facts.request_db_id(),
            human_prompt: facts.human_prompt,
        },
        facts.inheritance.claude_code_prompt_id,
    )
    .await?;
    if facts.aborted {
        plan_aborted_turn(tx, facts, disposition).await
    } else {
        plan_completed_turn(tx, facts, disposition).await
    }
}

async fn plan_completed_turn(
    tx: &mut Transaction<'_, Postgres>,
    facts: &TurnFacts<'_>,
    disposition: TurnDisposition,
) -> Result<TurnPlan, PersistError> {
    let open_turn_id = sqlx::query_scalar!(
        "SELECT id FROM memory.operator_turns
          WHERE session_id = $1 AND closed_at IS NULL
          FOR UPDATE",
        facts.session_db_id(),
    )
    .fetch_optional(&mut **tx)
    .await?;
    let mut plan = TurnPlan::default();
    match disposition {
        TurnDisposition::OperatorTurn
        | TurnDisposition::LauncherTurn
        | TurnDisposition::MachineSegment => {
            plan.close_with_evidence = open_turn_id;
            plan.closed_turn_id = open_turn_id;
            if let Some(opened_by) = opened_by_code(disposition) {
                let turn_id = reserve_turn_id(tx).await?;
                plan.open = Some((turn_id, opened_by));
                plan.join = Some(turn_id);
            }
        }
        TurnDisposition::PromptInLoop
        | TurnDisposition::LauncherPromptInLoop
        | TurnDisposition::Attach => {
            plan.extend = open_turn_id;
            plan.join = open_turn_id;
        }
        TurnDisposition::Ignore => {}
    }
    Ok(plan)
}

async fn plan_aborted_turn(
    tx: &mut Transaction<'_, Postgres>,
    facts: &TurnFacts<'_>,
    disposition: TurnDisposition,
) -> Result<TurnPlan, PersistError> {
    let mut plan = TurnPlan::default();
    match disposition {
        TurnDisposition::OperatorTurn
        | TurnDisposition::LauncherTurn
        | TurnDisposition::MachineSegment => {
            let aborted = close_open_turn_for_session(tx, facts.session_db_id()).await?;
            plan.materialize = aborted;
            match opened_by_code(disposition) {
                Some(opened_by) => {
                    let turn_id = reserve_turn_id(tx).await?;
                    plan.open = Some((turn_id, opened_by));
                    plan.join = Some(turn_id);
                }
                None => {
                    plan.join = aborted;
                    plan.bump_end = aborted;
                }
            }
        }
        TurnDisposition::PromptInLoop
        | TurnDisposition::LauncherPromptInLoop
        | TurnDisposition::Attach
            if facts.main_lane_without_agent =>
        {
            let aborted = close_open_turn_for_session(tx, facts.session_db_id()).await?;
            plan.join = aborted;
            plan.bump_end = aborted;
            plan.materialize = aborted;
        }
        TurnDisposition::PromptInLoop
        | TurnDisposition::LauncherPromptInLoop
        | TurnDisposition::Attach => {
            let open = find_open_turn_for_session(tx, facts.session_db_id()).await?;
            plan.join = open;
            plan.bump_end = open;
        }
        TurnDisposition::Ignore => {}
    }
    Ok(plan)
}

pub async fn write_turn_plan(
    tx: &mut Transaction<'_, Postgres>,
    facts: &TurnFacts<'_>,
    plan: &TurnPlan,
    response_body: Option<&[u8]>,
    is_streaming: bool,
) -> Result<(), PersistError> {
    let request_db_id = facts.request_db_id();
    if !facts.aborted {
        let ctx = TurnLifecycleCtx {
            session_db_id: facts.session_db_id(),
            project_id: facts.project_id,
            request_db_id,
            disposition: facts.disposition,
            human_prompt: facts.human_prompt.to_string(),
            is_streaming,
            inherits_turn: facts.inherits_turn,
            has_agent_id: facts.inheritance.claude_code_agent_id.is_some(),
        };
        turn_lifecycle::write_nonstreaming_response(tx, &ctx, response_body).await?;
    }
    if let Some(prev_id) = plan.close_with_evidence {
        close_predecessor_turn_and_materialize(tx, prev_id, request_db_id).await?;
    }
    if let Some((turn_id, opened_by)) = plan.open {
        insert_reserved_turn(tx, facts, turn_id, opened_by).await?;
    }
    if let Some(turn_id) = plan.extend {
        extend_open_turn(tx, turn_id, request_db_id).await?;
    }
    if let Some(turn_id) = plan.bump_end {
        sqlx::query!(
            "UPDATE memory.operator_turns
                SET end_request_id = GREATEST(end_request_id, $2)
              WHERE id = $1",
            turn_id,
            request_db_id,
        )
        .execute(&mut **tx)
        .await?;
    }
    if let Some(turn_id) = plan.materialize {
        materialize_turn_aggregates(tx, turn_id).await?;
    }
    Ok(())
}

async fn insert_reserved_turn(
    tx: &mut Transaction<'_, Postgres>,
    facts: &TurnFacts<'_>,
    turn_id: i64,
    opened_by: &str,
) -> Result<(), PersistError> {
    sqlx::query!(
        "INSERT INTO memory.operator_turns (
            id, session_id, project_id,
            start_request_id, end_request_id,
            user_prompt, opened_by,
            subject_command, subject_agent
         )
         OVERRIDING SYSTEM VALUE
         VALUES ($1, $2, $3, $4, $4, $5::text, $6,
                 NULLIF(substring($5::text FROM '^\\s*(/[A-Za-z0-9][A-Za-z0-9_:-]*)'), ''),
                 COALESCE($7, 'main'))",
        turn_id,
        facts.session_db_id(),
        facts.project_id,
        facts.request_db_id(),
        facts.human_prompt,
        opened_by,
        facts.subagent_persona,
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}
