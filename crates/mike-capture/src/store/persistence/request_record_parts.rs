use std::collections::BTreeSet;

use super::assemble;
use super::capture_repo::CaptureDb;
use super::request_snapshot::{
    TerminalResponseInsert, insert_request_diagnostics, insert_terminal_response_row,
};
use super::request_snapshot_prep::{SnapshotPrep, extract_title_for_snapshot};
use super::request_write_message_bridge::{BridgePlan, write_message_bridge};
use super::{PersistError, capture_retry, request_write_aux, request_write_tool_io};
use crate::store::models::{InterceptedRequest, RequestStatus};

pub struct ResponseParts {
    pub title: Option<String>,
}

#[derive(Debug, Default)]
pub struct DependentsWritten {
    pub dispatch_wire_ids: Vec<String>,
    pub lost_blocks: usize,
}

pub fn claude_code_prompt_id(req: &InterceptedRequest) -> Option<&str> {
    req.request_headers
        .iter()
        .find(|(name, _)| name == "x-claude-code-prompt-id")
        .map(|(_, value)| value.as_str())
}

pub async fn write_dependents(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    handle: CaptureDb<'_>,
    req: &InterceptedRequest,
    ids: (i64, i64),
    bridge: Option<&BridgePlan>,
) -> Result<DependentsWritten, PersistError> {
    let mut savepoint = sqlx::Acquire::begin(&mut **tx).await?;
    let written = write_dependent_rows(&mut savepoint, handle, req, ids, bridge).await;
    let error = match written {
        Ok(written) => {
            savepoint.commit().await?;
            return Ok(written);
        }
        Err(error) => error,
    };
    let capture_retry::WriteFailure::Refused(reason) = capture_retry::classify(&error) else {
        return Err(error);
    };
    savepoint.rollback().await?;
    tracing::error!(
        request_id = ids.1,
        session_id = %req.session_id,
        reason,
        "rows derived from the request body were refused; the request row and its raw body are kept"
    );
    Ok(DependentsWritten {
        dispatch_wire_ids: Vec::new(),
        lost_blocks: req.stream_blocks.len(),
    })
}

async fn write_dependent_rows(
    tx: &mut sqlx::PgConnection,
    handle: CaptureDb<'_>,
    req: &InterceptedRequest,
    (session_db_id, request_db_id): (i64, i64),
    bridge: Option<&BridgePlan>,
) -> Result<DependentsWritten, PersistError> {
    request_write_aux::write_system_prompt_and_firing_rules(&mut *tx, req, request_db_id).await?;
    request_write_aux::write_declared_tools_bridge(&mut *tx, req, session_db_id, request_db_id)
        .await?;
    if let Some(plan) = bridge {
        write_message_bridge(&mut *tx, plan, (session_db_id, request_db_id), true).await?;
    }
    request_write_tool_io::write_tool_uses_and_dispatches(
        &mut *tx,
        req,
        request_db_id,
        session_db_id,
    )
    .await?;
    let lost_blocks = request_write_tool_io::write_held_stream_blocks(
        &mut *tx,
        req,
        request_db_id,
        session_db_id,
    )
    .await?;
    let inserted_results =
        request_write_tool_io::write_tool_results(&mut *tx, req, request_db_id, session_db_id)
            .await?;
    super::work_items::record_from_request_guarded(&mut *tx, req, session_db_id, request_db_id)
        .await?;
    super::request_write_worker_producer::write_worker_producer_ids(&mut *tx, req).await?;
    handle
        .capture_session_prompt_lane(&mut *tx, req, request_db_id, session_db_id)
        .await?;
    Ok(DependentsWritten {
        dispatch_wire_ids: super::request_write_worker_producer::dispatch_result_wire_ids(
            &req.tool_results_in_body,
            &inserted_results,
        ),
        lost_blocks,
    })
}

pub async fn write_response(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    req: &InterceptedRequest,
    snapshot: &SnapshotPrep,
    lost_blocks: usize,
) -> Result<ResponseParts, PersistError> {
    let assembled = assemble_streaming_body(tx, req, snapshot).await?;
    let response_body: &[u8] = match &assembled {
        Some(bytes) => bytes.as_slice(),
        None => req.response_body.as_deref().unwrap_or(b""),
    };
    if let Some(response_status) = snapshot.response_status {
        insert_terminal_response_row(
            tx,
            &TerminalResponseInsert {
                request_id: snapshot.request_id,
                response_status,
                response_headers: &snapshot.response_headers,
                response_body,
                upstream_request_id: req.upstream_request_id.as_deref(),
                upstream_message_id: req.upstream_message_id.as_deref(),
                token_usage: &snapshot.token_usage,
                stop_reason: req.stop_reason.as_deref(),
                stop_details: req.stop_details.as_ref(),
                message_extras: snapshot.message_extras.as_ref(),
                completed_at: req.completed_at,
                stream_blocks_gapped: stream_blocks_gapped(req, lost_blocks),
            },
        )
        .await?;
    }
    if !snapshot.diagnostics_dto.is_empty() {
        insert_request_diagnostics(tx, snapshot.request_id, &snapshot.diagnostics).await?;
    }
    if let Some(message) = &snapshot.status_error_message {
        sqlx::query!(
            "INSERT INTO requests.errors (request_id, message) VALUES ($1, $2)",
            snapshot.request_id,
            message,
        )
        .execute(&mut **tx)
        .await?;
    }
    Ok(ResponseParts {
        title: title_of(req),
    })
}

fn stream_blocks_gapped(req: &InterceptedRequest, lost_blocks: usize) -> bool {
    let expected = usize::try_from(req.expected_stream_block_count.max(0)).unwrap_or(0);
    let held: BTreeSet<i32> = req.stream_blocks.iter().map(|b| b.seq_ord).collect();
    let gapped = lost_blocks > 0 || held.len() < expected;
    if gapped {
        tracing::error!(
            request_id = req.id.as_u64(),
            expected,
            held = held.len(),
            "stream blocks incomplete at the request's write; response reconstruction has a hole"
        );
    }
    gapped
}

async fn assemble_streaming_body(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    req: &InterceptedRequest,
    snapshot: &SnapshotPrep,
) -> Result<Option<Vec<u8>>, PersistError> {
    let body_is_empty = req.response_body.as_deref().is_none_or(<[u8]>::is_empty);
    if !(req.is_streaming && body_is_empty) {
        return Ok(None);
    }
    let envelope = assemble::MessageEnvelope {
        upstream_message_id: req.upstream_message_id.clone(),
        model: req.model.clone(),
        stop_reason: req.stop_reason.clone(),
        token_usage: snapshot.token_usage.clone(),
        message_extras: snapshot.message_extras.clone(),
    };
    match assemble::assemble_message_with_envelope(tx, snapshot.request_id, envelope).await? {
        Some(value) => Ok(Some(serde_json::to_vec(&value)?)),
        None => Ok(None),
    }
}

pub fn held_text(req: &InterceptedRequest) -> String {
    let mut blocks: Vec<_> = req
        .stream_blocks
        .iter()
        .filter(|b| b.block_type == "text")
        .collect();
    blocks.sort_by_key(|b| b.seq_ord);
    blocks.iter().map(|b| b.content.as_str()).collect()
}

fn title_of(req: &InterceptedRequest) -> Option<String> {
    if let Some(title) = extract_title_for_snapshot(req) {
        return Some(title);
    }
    if req.turn_origin != "title_sidecar"
        || !req.is_streaming
        || !matches!(req.status, RequestStatus::Complete)
    {
        return None;
    }
    let text = held_text(req);
    let parsed = serde_json::from_str::<serde_json::Value>(&text).ok()?;
    let title = parsed.get("title")?.as_str()?.trim();
    (!title.is_empty()).then(|| title.to_string())
}
