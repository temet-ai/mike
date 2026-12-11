use super::super::PersistError;
use crate::wire::genuine::disposition::{TurnDisposition, carries_prompt_marker};

pub struct PromptInLoopFacts<'a> {
    pub session_db_id: i64,
    pub request_db_id: i64,
    pub human_prompt: &'a str,
}

#[cfg(any(test, feature = "test-seams"))]
pub async fn resolve_disposition(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    disposition: TurnDisposition,
    facts: &PromptInLoopFacts<'_>,
) -> Result<TurnDisposition, PersistError> {
    if disposition != TurnDisposition::PromptInLoop {
        return Ok(disposition);
    }
    if carries_prompt_marker(facts.human_prompt) || starts_new_prompt(tx, facts).await? {
        return Ok(TurnDisposition::OperatorTurn);
    }
    Ok(TurnDisposition::Attach)
}

pub async fn resolve_disposition_before_row(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    disposition: TurnDisposition,
    facts: &PromptInLoopFacts<'_>,
    claude_code_prompt_id: Option<&str>,
) -> Result<TurnDisposition, PersistError> {
    if disposition != TurnDisposition::PromptInLoop {
        return Ok(disposition);
    }
    if carries_prompt_marker(facts.human_prompt)
        || prompt_id_is_new(tx, facts.session_db_id, claude_code_prompt_id).await?
    {
        return Ok(TurnDisposition::OperatorTurn);
    }
    Ok(TurnDisposition::Attach)
}

async fn prompt_id_is_new(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    session_db_id: i64,
    claude_code_prompt_id: Option<&str>,
) -> Result<bool, PersistError> {
    let Some(prompt_id) = claude_code_prompt_id else {
        return Ok(false);
    };
    let newest: Option<Option<String>> = sqlx::query_scalar!(
        r#"SELECT s.claude_code_prompt_id
             FROM memory.operator_turns t
             JOIN requests.requests s ON s.id = t.start_request_id
            WHERE t.session_id = $1
            ORDER BY t.start_request_id DESC
            LIMIT 1"#,
        session_db_id,
    )
    .fetch_optional(&mut **tx)
    .await?;
    Ok(newest.flatten().as_deref() != Some(prompt_id))
}

#[cfg(any(test, feature = "test-seams"))]
async fn starts_new_prompt(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    facts: &PromptInLoopFacts<'_>,
) -> Result<bool, PersistError> {
    let new_prompt = sqlx::query_scalar!(
        r#"SELECT cur.claude_code_prompt_id IS NOT NULL
                  AND cur.claude_code_prompt_id IS DISTINCT FROM (
                      SELECT s.claude_code_prompt_id
                        FROM memory.operator_turns t
                        JOIN requests.requests s ON s.id = t.start_request_id
                       WHERE t.session_id = $2
                       ORDER BY t.start_request_id DESC
                       LIMIT 1
                  ) AS "new_prompt!"
             FROM requests.requests cur
            WHERE cur.id = $1"#,
        facts.request_db_id,
        facts.session_db_id,
    )
    .fetch_optional(&mut **tx)
    .await?;
    Ok(new_prompt.unwrap_or(false))
}
