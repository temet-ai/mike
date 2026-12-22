#[cfg(test)]
pub mod aggregate_tests;
pub mod inheritance;
#[cfg(test)]
pub mod launcher_turns_tests;
pub mod prompt_in_loop;
#[cfg(test)]
pub mod prompt_in_loop_tests;
#[cfg(test)]
pub mod text_tests;

#[cfg(any(test, feature = "test-seams"))]
pub use inheritance::inherited_request_turn;
pub use inheritance::{attribute_inherited_requests, reconcile_dispatch_results};

use super::PersistError;
use super::capture_classification::classify_author_kind;
use crate::store::models::InterceptedRequest;
use crate::wire::genuine::disposition::{LaneFacts, TurnDisposition, turn_disposition};
use crate::wire::genuine::{PromptInput, SessionPromptFacts, classify_prompt};

pub struct TurnLifecycleCtx {
    pub session_db_id: i64,
    pub project_id: i64,
    pub request_db_id: i64,
    pub disposition: TurnDisposition,
    pub human_prompt: String,
    pub is_streaming: bool,
    pub inherits_turn: bool,
    pub has_agent_id: bool,
}

pub fn opened_by_code(disposition: TurnDisposition) -> Option<&'static str> {
    match disposition {
        TurnDisposition::OperatorTurn => Some("operator"),
        TurnDisposition::LauncherTurn => Some("launcher"),
        TurnDisposition::MachineSegment => Some("machine"),
        TurnDisposition::PromptInLoop
        | TurnDisposition::LauncherPromptInLoop
        | TurnDisposition::Attach
        | TurnDisposition::Ignore => None,
    }
}

pub fn disposition_for_request(
    req: &InterceptedRequest,
    session: SessionPromptFacts,
) -> TurnDisposition {
    let has_agent_id = req.claude_code_agent_id.is_some();
    let author = classify_author_kind(
        &req.turn_origin,
        &req.human_prompt,
        &req.last_user_message,
        req.is_tool_loop,
        has_agent_id,
    );
    let class = classify_prompt(&PromptInput {
        text: &req.human_prompt,
        last_user_message: Some(&req.last_user_message),
        author,
        has_agent_id,
        session,
    });
    turn_disposition(
        &LaneFacts {
            turn_origin: &req.turn_origin,
            is_user_prompt_type: req.turn_type.eq_ignore_ascii_case("user_prompt"),
            has_agent_id,
        },
        &class,
    )
}

pub async fn materialize_turn_aggregates(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    turn_id: i64,
) -> Result<(), PersistError> {
    sqlx::query_file!(
        "src/store/persistence/turn_lifecycle/materialize.sql",
        turn_id
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub(crate) async fn close_predecessor_turn_and_materialize(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    prev_id: i64,
    request_db_id: i64,
) -> Result<(), PersistError> {
    sqlx::query!(
        "UPDATE memory.operator_turns t
                SET closed_at                   = NOW(),
                    outcome_evidence_request_id = $2,
                    classified_at               = NOW()
              WHERE t.id = $1",
        prev_id,
        request_db_id,
    )
    .execute(&mut **tx)
    .await?;
    materialize_turn_aggregates(tx, prev_id).await
}

async fn write_nonstreaming_text_block(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    ctx: &TurnLifecycleCtx,
    response_body: &[u8],
) -> Result<(), PersistError> {
    let text = crate::extract::response::extract_accumulated_text_from_body(response_body);
    if text.is_empty() {
        return Ok(());
    }
    use sha2::Digest as _;
    let mut hasher = sha2::Sha256::new();
    hasher.update(text.as_bytes());
    let content_sha256 = hex::encode(hasher.finalize());
    let byte_size = text.len() as i32;
    sqlx::query!(
        "INSERT INTO responses.stream_blocks
             (request_id, session_id, block_type_id, seq_ord,
              content, signature, wire_tool_use_id,
              content_sha256, byte_size)
             SELECT $1, $2, sbt.id, $3, $4, NULL, NULL, $5, $6
             FROM responses.stream_block_types sbt
             WHERE sbt.code = $7
             ON CONFLICT (request_id, seq_ord) DO NOTHING",
        ctx.request_db_id,
        ctx.session_db_id,
        0_i32,
        &text,
        &content_sha256,
        byte_size,
        "text",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub(crate) async fn write_nonstreaming_response(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    ctx: &TurnLifecycleCtx,
    response_body: Option<&[u8]>,
) -> Result<(), PersistError> {
    if !ctx.is_streaming
        && let Some(body) = response_body
    {
        write_nonstreaming_text_block(tx, ctx, body).await?;
    }
    Ok(())
}

pub(crate) async fn extend_open_turn(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    prev_id: i64,
    request_db_id: i64,
) -> Result<(), PersistError> {
    sqlx::query!(
        "UPDATE memory.operator_turns
            SET end_request_id         = $2
          WHERE id = $1",
        prev_id,
        request_db_id,
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}
