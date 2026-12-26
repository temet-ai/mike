use super::assemble;
use super::opening_launch::{
    PromptSighting, driven_by_a_program, session_prompt_facts, user_agent,
};
use super::request_snapshot::{
    TerminalResponseInsert, insert_request_diagnostics, insert_terminal_response_row,
};
use super::request_snapshot_prep::{SnapshotPrep, extract_title_for_snapshot};
use super::session_tree::{SightedVia, admit};
use super::turn_lifecycle::inheritance::inherited_request_turn;
use super::turn_lifecycle::{
    self, TurnLifecycleCtx, attribute_inherited_requests, close_predecessor_turn_and_materialize,
    extend_open_turn, materialize_turn_aggregates, opened_by_code, prompt_in_loop,
    write_nonstreaming_response,
};
use super::{PersistError, PersistHandle};
use crate::store::models::{self, InterceptedRequest};
use crate::wire::genuine::disposition::TurnDisposition;

async fn update_request_status_and_error(
    tx: &mut sqlx::PgConnection,
    prep: &SnapshotPrep,
    completed_at: Option<chrono::DateTime<chrono::Utc>>,
    joined_turn_id: Option<i64>,
) -> Result<(), PersistError> {
    sqlx::query!(
        "UPDATE requests.requests r
         SET status_id        = st.id,
             completed_at     = $3,
             operator_turn_id = COALESCE($4, r.operator_turn_id)
        FROM requests.statuses st
       WHERE st.code = $2
         AND r.id    = $1",
        prep.request_id,
        prep.status_code,
        completed_at,
        joined_turn_id,
    )
    .execute(&mut *tx)
    .await?;
    if let Some(error_message) = &prep.status_error_message {
        sqlx::query!(
            "INSERT INTO requests.errors (request_id, message)
             SELECT $1, $2
             WHERE NOT EXISTS (
                 SELECT 1 FROM requests.errors WHERE request_id = $1
             )",
            prep.request_id,
            error_message,
        )
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

async fn check_stream_blocks_gapped(
    tx: &mut sqlx::PgConnection,
    request_id: i64,
    expected_stream_block_count: u32,
) -> Result<bool, PersistError> {
    if expected_stream_block_count == 0 {
        return Ok(false);
    }
    let committed_blocks: i64 = sqlx::query_scalar!(
        "SELECT COUNT(*) FROM responses.stream_blocks WHERE request_id = $1",
        request_id,
    )
    .fetch_one(&mut *tx)
    .await?
    .unwrap_or(0);
    let gapped = committed_blocks < i64::from(expected_stream_block_count);
    if gapped {
        tracing::error!(
            request_id,
            expected = expected_stream_block_count,
            "stream blocks incomplete after terminal ENSURE retry — response reconstruction has a hole"
        );
    }
    Ok(gapped)
}

async fn lookup_request_db_id(
    tx: &mut sqlx::PgConnection,
    request_id: i64,
    created_at: chrono::DateTime<chrono::Utc>,
) -> Result<Option<i64>, PersistError> {
    let request_db_id: Option<i64> = sqlx::query_scalar!(
        "SELECT id FROM requests.requests WHERE id = $1 AND created_at = $2",
        request_id,
        created_at,
    )
    .fetch_optional(&mut *tx)
    .await?;
    Ok(request_db_id)
}

async fn complete_request_in_turn(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    req: &InterceptedRequest,
    prep: &SnapshotPrep,
    (session_db_id, project_id): (i64, i64),
    request_db_id: Option<i64>,
) -> Result<Option<i64>, PersistError> {
    let lifecycle = match request_db_id {
        Some(request_db_id) => {
            let session = session_prompt_facts(
                &mut **tx,
                &PromptSighting {
                    user_agent: user_agent(req),
                    driven: driven_by_a_program(req),
                    first_of_session: req.turn_origin == "primary_first",
                    session_db_id,
                    request_db_id,
                },
            )
            .await?;
            let ctx = TurnLifecycleCtx {
                session_db_id,
                project_id,
                request_db_id,
                disposition: turn_lifecycle::disposition_for_request(req, session),
                human_prompt: req.human_prompt.clone(),
                is_streaming: req.is_streaming,
                inherits_turn: super::agent_instance_capture::inherits_dispatch_turn(req),
                has_agent_id: req.claude_code_agent_id.is_some(),
            };
            apply_operator_turn_lifecycle(tx, &ctx, req.response_body.as_deref()).await?
        }
        None => TurnLifecycleOutcome::default(),
    };
    update_request_status_and_error(tx, prep, req.completed_at, lifecycle.joined_turn_id).await?;
    Ok(lifecycle.closed_turn_id)
}

impl TurnLifecycleCtx {
    fn waits_for_dispatch(&self) -> bool {
        self.inherits_turn && self.has_agent_id
    }
}

async fn open_new_turn(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    ctx: &TurnLifecycleCtx,
    opened_by: &str,
) -> Result<Option<i64>, PersistError> {
    let new_turn_id = sqlx::query_scalar!(
        "INSERT INTO memory.operator_turns (
            session_id, project_id,
            start_request_id,
            end_request_id,
            user_prompt,
            opened_by,
            subject_command,
            subject_agent
         )
         SELECT $1, $2, $3, $3, $4::text, $5,
                NULLIF(substring($4::text FROM '^\\s*(/[A-Za-z0-9][A-Za-z0-9_:-]*)'), ''),
                COALESCE((SELECT r.subagent_persona FROM requests.requests r WHERE r.id = $3), 'main')
         WHERE NOT EXISTS (
             SELECT 1 FROM memory.operator_turns
             WHERE session_id = $1 AND closed_at IS NULL
         )
         RETURNING id",
        ctx.session_db_id,
        ctx.project_id,
        ctx.request_db_id,
        &ctx.human_prompt,
        opened_by,
    )
    .fetch_optional(&mut **tx)
    .await?;
    Ok(new_turn_id)
}

async fn materialize_inherited_turn(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    request_db_id: i64,
) -> Result<bool, PersistError> {
    let Some(turn_id) = inherited_request_turn(tx, request_db_id).await? else {
        return Ok(false);
    };
    materialize_turn_aggregates(tx, turn_id).await?;
    Ok(true)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TurnLifecycleOutcome {
    pub closed_turn_id: Option<i64>,
    pub joined_turn_id: Option<i64>,
}

pub async fn apply_operator_turn_lifecycle(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    ctx: &TurnLifecycleCtx,
    response_body: Option<&[u8]>,
) -> Result<TurnLifecycleOutcome, PersistError> {
    if ctx.inherits_turn {
        attribute_inherited_requests(tx, ctx.request_db_id).await?;
    }
    write_nonstreaming_response(tx, ctx, response_body).await?;
    if ctx.inherits_turn && materialize_inherited_turn(tx, ctx.request_db_id).await? {
        return Ok(TurnLifecycleOutcome::default());
    }
    if ctx.waits_for_dispatch() {
        return Ok(TurnLifecycleOutcome::default());
    }
    let open_turn_id = sqlx::query_scalar!(
        "SELECT id FROM memory.operator_turns
          WHERE session_id = $1 AND closed_at IS NULL
          FOR UPDATE",
        ctx.session_db_id,
    )
    .fetch_optional(&mut **tx)
    .await?;

    let disposition = prompt_in_loop::resolve_disposition(
        tx,
        ctx.disposition,
        &prompt_in_loop::PromptInLoopFacts {
            session_db_id: ctx.session_db_id,
            request_db_id: ctx.request_db_id,
            human_prompt: &ctx.human_prompt,
        },
    )
    .await?;

    let mut outcome = TurnLifecycleOutcome::default();
    match disposition {
        TurnDisposition::OperatorTurn
        | TurnDisposition::LauncherTurn
        | TurnDisposition::MachineSegment => {
            if let Some(prev_id) = open_turn_id {
                close_predecessor_turn_and_materialize(tx, prev_id, ctx.request_db_id).await?;
                outcome.closed_turn_id = Some(prev_id);
            }
            if let Some(opened_by) = opened_by_code(disposition) {
                outcome.joined_turn_id = open_new_turn(tx, ctx, opened_by).await?;
            }
        }
        TurnDisposition::PromptInLoop
        | TurnDisposition::LauncherPromptInLoop
        | TurnDisposition::Attach => {
            if let Some(prev_id) = open_turn_id {
                extend_open_turn(tx, prev_id, ctx.request_db_id).await?;
                outcome.joined_turn_id = Some(prev_id);
            }
        }
        TurnDisposition::Ignore => {}
    }

    Ok(outcome)
}

impl PersistHandle {
    pub async fn resolve_title_for_snapshot(
        &self,
        req: &InterceptedRequest,
    ) -> Result<Option<String>, PersistError> {
        if let Some(title) = extract_title_for_snapshot(req) {
            return Ok(Some(title));
        }
        if req.turn_origin != "title_sidecar"
            || !req.is_streaming
            || !matches!(req.status, crate::store::models::RequestStatus::Complete)
        {
            return Ok(None);
        }
        let Some(text) = self
            .fetch_accumulated_text_for_request(req.id.as_u64() as i64)
            .await?
        else {
            return Ok(None);
        };
        let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&text) else {
            return Ok(None);
        };
        let Some(title) = parsed.get("title").and_then(|v| v.as_str()) else {
            return Ok(None);
        };
        let title = title.trim();
        if title.is_empty() {
            Ok(None)
        } else {
            Ok(Some(title.to_string()))
        }
    }

    async fn assemble_streaming_body_if_needed(
        &self,
        req: &InterceptedRequest,
        request_id: i64,
        prep: &SnapshotPrep,
    ) -> Result<Option<Vec<u8>>, PersistError> {
        let body_is_empty = req.response_body.as_deref().is_none_or(<[u8]>::is_empty);
        if !(req.is_streaming && body_is_empty) {
            return Ok(None);
        }
        let envelope = assemble::MessageEnvelope {
            upstream_message_id: req.upstream_message_id.clone(),
            model: req.model.clone(),
            stop_reason: req.stop_reason.clone(),
            token_usage: prep.token_usage.clone(),
            message_extras: prep.message_extras.clone(),
        };
        let mut conn = self.pool.acquire().await?;
        match assemble::assemble_message_with_envelope(&mut conn, request_id, envelope).await? {
            Some(value) => Ok(Some(serde_json::to_vec(&value)?)),
            None => Ok(None),
        }
    }

    pub async fn snapshot_request(
        &self,
        req: &InterceptedRequest,
    ) -> Result<(Option<String>, Option<i64>), PersistError> {
        crate::metrics::time_db("snapshot_request", async move {
            if models::is_fallback(req.id.as_u64()) {
                tracing::warn!(
                    request_id = req.id.as_u64(),
                    "skipping terminal snapshot for fallback request id: its first write failed, capture_retry owns it"
                );
                return Ok((None, None));
            }
            let req = super::text_sanitize::request_with_clean_text(req);
            let req = req.as_ref();

            let prep = SnapshotPrep::compute(req)?;
            let assembled_streaming_body = self
                .assemble_streaming_body_if_needed(req, prep.request_id, &prep)
                .await?;
            let response_body_bytes: &[u8] = match &assembled_streaming_body {
                Some(bytes) => bytes.as_slice(),
                None => req.response_body.as_deref().unwrap_or(b""),
            };
            let title: Option<String> = self.resolve_title_for_snapshot(req).await?;

            let sighting = self
                .sighting_of(&req.session_id, SightedVia::Snapshot)?
                .with_message_count(Some(req.message_count as i32));
            let session_epoch = self.session_epoch();
            let mut tx = self.pool.begin().await?;

            let (session_db_id, project_id) = admit(&mut tx, &sighting).await?.ids();

            let stream_blocks_gapped = check_stream_blocks_gapped(
                &mut tx,
                prep.request_id,
                req.expected_stream_block_count.max(0) as u32,
            )
            .await?;

            if let Some(rs) = prep.response_status {
                insert_terminal_response_row(
                    &mut tx,
                    &TerminalResponseInsert {
                        request_id: prep.request_id,
                        response_status: rs,
                        response_headers: &prep.response_headers,
                        response_body: response_body_bytes,
                        upstream_request_id: req.upstream_request_id.as_deref(),
                        upstream_message_id: req.upstream_message_id.as_deref(),
                        token_usage: &prep.token_usage,
                        stop_reason: req.stop_reason.as_deref(),
                        stop_details: req.stop_details.as_ref(),
                        message_extras: prep.message_extras.as_ref(),
                        completed_at: req.completed_at,
                        stream_blocks_gapped,
                    },
                )
                .await?;
            }

            let request_db_id = lookup_request_db_id(&mut tx, prep.request_id, req.created_at).await?;

            if !prep.diagnostics_dto.is_empty()
                && let Some(request_db_id) = request_db_id
            {
                insert_request_diagnostics(&mut tx, request_db_id, &prep.diagnostics).await?;
            }

            let closed_turn_id = complete_request_in_turn(
                &mut tx,
                req,
                &prep,
                (session_db_id, project_id),
                request_db_id,
            )
            .await?;

            tx.commit().await?;
            self.remember_committed_session(session_epoch, &req.session_id, session_db_id);

            self.roll_session_summary_forward(session_db_id, req, &prep.status_str, title.as_deref())
                .await;

            tracing::debug!(
                request_id = %req.id,
                session_id = %req.session_id,
                project_id,
                title = title.as_deref().unwrap_or("(none)"),
                "persisted terminal request snapshot"
            );
            Ok((title, closed_turn_id))
        })
        .await
    }
}
