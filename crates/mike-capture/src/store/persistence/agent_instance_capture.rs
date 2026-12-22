use super::PersistError;
use super::capture_classification::is_subagent_origin;
use super::session_locks;
use crate::store::models::InterceptedRequest;

pub fn inherits_dispatch_turn(req: &InterceptedRequest) -> bool {
    is_subagent_origin(&req.turn_origin) || req.claude_code_agent_id.is_some()
}

#[cfg(any(test, feature = "test-seams"))]
pub async fn attribute_inline_agent_instance(
    tx: &mut sqlx::PgConnection,
    req: &InterceptedRequest,
    session_db_id: i64,
    request_db_id: i64,
) -> Result<Option<i64>, PersistError> {
    let plan = plan_inline_agent_instance(tx, req, session_db_id).await?;
    write_inline_agent_instance(tx, plan.as_ref(), session_db_id, request_db_id).await?;
    Ok(plan.map_or(req.agent_instance_id, |p| Some(p.id())))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstancePlan {
    Known(i64),
    Claim(i64),
    Create { id: i64, persona: Option<String> },
}

impl InstancePlan {
    pub fn id(&self) -> i64 {
        match self {
            Self::Known(id) | Self::Claim(id) | Self::Create { id, .. } => *id,
        }
    }
}

pub async fn plan_inline_agent_instance(
    tx: &mut sqlx::PgConnection,
    req: &InterceptedRequest,
    session_db_id: i64,
) -> Result<Option<InstancePlan>, PersistError> {
    if !is_subagent_origin(&req.turn_origin) {
        return Ok(None);
    }
    if let Some(id) = req.agent_instance_id {
        return Ok(Some(InstancePlan::Known(id)));
    }
    if let Some(instance_id) = linked_instance(tx, req).await? {
        return Ok(Some(InstancePlan::Known(instance_id)));
    }
    find_or_plan_instance(tx, req, session_db_id).await
}

pub async fn write_inline_agent_instance(
    tx: &mut sqlx::PgConnection,
    plan: Option<&InstancePlan>,
    session_db_id: i64,
    request_db_id: i64,
) -> Result<(), PersistError> {
    match plan {
        Some(InstancePlan::Claim(id)) => claim_instance_first_request(tx, request_db_id, *id).await,
        Some(InstancePlan::Create { id, persona }) => {
            create_instance(tx, *id, session_db_id, persona.as_deref(), request_db_id).await
        }
        Some(InstancePlan::Known(_)) | None => Ok(()),
    }
}

#[cfg(any(test, feature = "test-seams"))]
pub async fn bind_unstamped_request_to_instance(
    tx: &mut sqlx::PgConnection,
    request_db_id: i64,
    agent_instance_id: Option<i64>,
) -> Result<(), PersistError> {
    let Some(agent_instance_id) = agent_instance_id else {
        return Ok(());
    };
    sqlx::query!(
        "UPDATE requests.requests
            SET agent_instance_id = $2
          WHERE id = $1
            AND agent_instance_id IS NULL",
        request_db_id,
        agent_instance_id,
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

async fn linked_instance(
    tx: &mut sqlx::PgConnection,
    req: &InterceptedRequest,
) -> Result<Option<i64>, PersistError> {
    let Some(link) = req.thread.as_ref().filter(|link| link.continues()) else {
        return Ok(None);
    };
    if link.predecessor_instance.is_some() {
        return Ok(link.predecessor_instance);
    }
    let Some(predecessor) = link
        .predecessor
        .filter(|id| !crate::store::models::is_fallback(id.as_u64()))
        .and_then(|id| i64::try_from(id.as_u64()).ok())
    else {
        return Ok(None);
    };
    Ok(sqlx::query_scalar!(
        "SELECT agent_instance_id FROM requests.requests WHERE id = $1",
        predecessor,
    )
    .fetch_optional(&mut *tx)
    .await?
    .flatten())
}

async fn find_or_plan_instance(
    tx: &mut sqlx::PgConnection,
    req: &InterceptedRequest,
    session_db_id: i64,
) -> Result<Option<InstancePlan>, PersistError> {
    let persona = req
        .subagent_persona
        .as_deref()
        .filter(|p| !p.trim().is_empty());
    let agent_id = req
        .claude_code_agent_id
        .as_deref()
        .filter(|a| !a.trim().is_empty());
    let Some(agent_id) = agent_id else {
        return match (persona, req.turn_origin.as_str()) {
            (Some(persona), "subagent") => {
                Ok(latest_instance_for_persona(tx, session_db_id, persona)
                    .await?
                    .map(InstancePlan::Claim))
            }
            _ => Ok(None),
        };
    };
    session_locks::lock_agent_instance_binding(&mut *tx, session_db_id).await?;
    if let Some(instance_id) =
        instance_for_agent_run(tx, session_db_id, agent_id, &req.turn_origin).await?
    {
        return Ok(Some(InstancePlan::Known(instance_id)));
    }
    if let Some(persona) = persona
        && let Some(instance_id) =
            unclaimed_instance_for_persona(tx, session_db_id, persona).await?
    {
        return Ok(Some(InstancePlan::Claim(instance_id)));
    }
    Ok(Some(InstancePlan::Create {
        id: super::request_ids::reserve_instance_id(tx).await?,
        persona: persona.map(str::to_string),
    }))
}

async fn instance_for_agent_run(
    tx: &mut sqlx::PgConnection,
    session_db_id: i64,
    agent_id: &str,
    turn_origin: &str,
) -> Result<Option<i64>, PersistError> {
    Ok(sqlx::query_scalar!(
        "SELECT ai.id
           FROM agents.instances ai
           JOIN requests.requests first_req ON first_req.id = ai.first_request_id
           JOIN requests.turn_origins tor ON tor.id = first_req.turn_origin_id
          WHERE ai.session_id = $1
            AND first_req.claude_code_agent_id = $2
            AND tor.code = $3
          ORDER BY ai.id
          LIMIT 1",
        session_db_id,
        agent_id,
        turn_origin,
    )
    .fetch_optional(&mut *tx)
    .await?)
}

async fn create_instance(
    tx: &mut sqlx::PgConnection,
    instance_id: i64,
    session_db_id: i64,
    persona: Option<&str>,
    request_db_id: i64,
) -> Result<(), PersistError> {
    sqlx::query!(
        "INSERT INTO agents.instances
             (id, session_id, subagent_persona, first_request_id, started_at, dispatch_id, agent_id)
         OVERRIDING SYSTEM VALUE
         SELECT $4, $1, $2, r.id, r.created_at, own.id, own.agent_id
           FROM requests.requests r
           JOIN requests.turn_origins o ON o.id = r.turn_origin_id
           LEFT JOIN LATERAL (
               SELECT d.id, d.agent_id
                 FROM agents.dispatches d
                 JOIN tools.uses u ON u.id = d.tool_use_id
                WHERE o.code = 'subagent'
                  AND d.worker_producer_id = r.claude_code_agent_id
                  AND u.session_id = $1
                  AND NOT EXISTS (
                      SELECT 1 FROM agents.instances held WHERE held.dispatch_id = d.id
                  )
                ORDER BY d.id
                LIMIT 1
           ) own ON true
          WHERE r.id = $3",
        session_db_id,
        persona,
        request_db_id,
        instance_id,
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

async fn unclaimed_instance_for_persona(
    tx: &mut sqlx::PgConnection,
    session_db_id: i64,
    persona: &str,
) -> Result<Option<i64>, PersistError> {
    Ok(sqlx::query_scalar!(
        "SELECT ai.id
           FROM agents.instances ai
          WHERE ai.session_id       = $1
            AND ai.subagent_persona = $2
            AND ai.first_request_id IS NULL
          ORDER BY ai.id
          LIMIT 1",
        session_db_id,
        persona,
    )
    .fetch_optional(&mut *tx)
    .await?)
}

async fn latest_instance_for_persona(
    tx: &mut sqlx::PgConnection,
    session_db_id: i64,
    persona: &str,
) -> Result<Option<i64>, PersistError> {
    Ok(sqlx::query_scalar!(
        "SELECT ai.id
           FROM agents.instances ai
          WHERE ai.session_id      = $1
            AND ai.subagent_persona = $2
          ORDER BY (ai.first_request_id IS NULL),
                   ai.first_request_id DESC,
                   ai.id DESC
          LIMIT 1",
        session_db_id,
        persona,
    )
    .fetch_optional(&mut *tx)
    .await?)
}

async fn claim_instance_first_request(
    tx: &mut sqlx::PgConnection,
    request_db_id: i64,
    instance_id: i64,
) -> Result<(), PersistError> {
    sqlx::query!(
        "UPDATE agents.instances
            SET first_request_id = $2,
                started_at = (
                    SELECT created_at FROM requests.requests
                     WHERE id = $2
                )
          WHERE id = $1
            AND first_request_id IS NULL",
        instance_id,
        request_db_id,
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}
