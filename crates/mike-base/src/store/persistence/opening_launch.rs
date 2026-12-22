use sqlx::PgExecutor;

use super::PersistError;
use crate::store::models::InterceptedRequest;
use crate::wire::genuine::{OpeningLaunch, SessionPromptFacts};

pub struct PromptSighting<'a> {
    pub user_agent: Option<&'a str>,
    pub first_of_session: bool,
    pub session_db_id: i64,
    pub request_db_id: i64,
}

pub fn user_agent(req: &InterceptedRequest) -> Option<&str> {
    req.request_headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
        .map(|(_, value)| value.as_str())
}

pub async fn session_prompt_facts(
    db: impl PgExecutor<'_>,
    prompt: &PromptSighting<'_>,
) -> Result<SessionPromptFacts, PersistError> {
    let by_agent = SessionPromptFacts::of(prompt.user_agent, None);
    if by_agent.run_by_a_program || !prompt.first_of_session {
        return Ok(by_agent);
    }
    let opening = read_opening_launch(db, prompt.session_db_id, prompt.request_db_id).await?;
    Ok(SessionPromptFacts::of(prompt.user_agent, opening.as_ref()))
}

async fn read_opening_launch(
    db: impl PgExecutor<'_>,
    session_db_id: i64,
    request_db_id: i64,
) -> Result<Option<OpeningLaunch>, PersistError> {
    Ok(sqlx::query_as!(
        OpeningLaunch,
        r#"SELECT s.launcher AS "launcher?",
                  COALESCE(la.prompt_present, FALSE) AS "has_brief!"
             FROM sessions.sessions s
             LEFT JOIN LATERAL (
                  SELECT l.prompt_present
                    FROM launch.launches l
                   WHERE l.session_uuid = s.session_uuid
                   ORDER BY l.created_at, l.id
                   LIMIT 1
             ) la ON TRUE
            WHERE s.id = $1
              AND NOT EXISTS (
                  SELECT 1
                    FROM memory.operator_turns t
                   WHERE t.session_id = s.id
                     AND t.start_request_id < $2
              )"#,
        session_db_id,
        request_db_id,
    )
    .fetch_optional(db)
    .await?)
}
