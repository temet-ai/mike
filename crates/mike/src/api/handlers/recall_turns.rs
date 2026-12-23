use super::*;
use crate::search_events::Asked;
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::project_knowledge::ProjectIdentity;
use crate::web_base::detail::Detail;
use crate::web_base::result_order::ResultOrder;

#[derive(Debug, Deserialize)]
pub(crate) struct RecallSimilarTurnsBody {
    pub(crate) project: String,
    pub(crate) query: String,
    #[serde(default)]
    pub(crate) limit: Option<usize>,
    #[serde(default)]
    pub(crate) session_id: Option<String>,
    #[serde(default)]
    pub(crate) include_own_turn: bool,
    #[serde(default)]
    pub(crate) order: Option<String>,
    #[serde(default)]
    pub(crate) detail: Option<String>,
}

#[derive(Debug, Clone, Copy)]
struct RecallWindow {
    limit: i64,
    exclude_turn: Option<i64>,
}

pub(crate) async fn own_turn_to_skip(
    handle: &crate::store::persistence::PersistHandle,
    session: Option<&str>,
    include_own_turn: bool,
) -> Result<Option<i64>, Response> {
    let Some(session) = session.filter(|_| !include_own_turn) else {
        return Ok(None);
    };
    handle
        .knowledge()
        .newest_turn_of_session(session)
        .await
        .map_err(persist_error_response)
}

pub(crate) const RECALL_SIMILAR_TURNS_DEFAULT_LIMIT: i64 = 5;
pub(crate) const RECALL_SIMILAR_TURNS_MAX_LIMIT: i64 = 50;

#[derive(Debug, Serialize)]
pub(crate) struct RecallSimilarTurnsResponse {
    pub(crate) turns: Vec<recall_turns_detail::TurnEntry>,
    pub(crate) retrieval_path: &'static str,
    pub(crate) degraded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) pending_turns: Option<i64>,
    pub(crate) rerank: crate::api::rerank_search::RerankReport,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) more: Option<serde_json::Value>,
}

pub(crate) async fn recall_similar_turns(
    State(state): State<AppState>,
    Json(body): Json<RecallSimilarTurnsBody>,
) -> Result<Json<RecallSimilarTurnsResponse>, Response> {
    crate::metrics::time_phase("recall_similar_turns_handler", answer_recall(state, body)).await
}

async fn answer_recall(
    state: AppState,
    body: RecallSimilarTurnsBody,
) -> Result<Json<RecallSimilarTurnsResponse>, Response> {
    let asked = Asked::now(body.session_id.as_deref());
    let Some(handle) = state.persist() else {
        return Err(persist_unavailable_response());
    };
    validate_recall_query(&body).map_err(|e| *e)?;
    let order = ResultOrder::parse(body.order.as_deref()).map_err(|refusal| *refusal)?;
    let detail = Detail::parse(body.detail.as_deref()).map_err(|refusal| *refusal)?;
    let limit = body
        .limit
        .map(|l| l as i64)
        .unwrap_or(RECALL_SIMILAR_TURNS_DEFAULT_LIMIT)
        .clamp(1, RECALL_SIMILAR_TURNS_MAX_LIMIT);

    let project = handle
        .knowledge()
        .select_knowledge_project(&body.project)
        .await
        .map_err(crate::api::project_knowledge::knowledge_error)?;
    let (fetch, candidates) = recall_turns_rerank::rows_to_fetch(
        &state.knowledge_state(),
        limit,
        &body.query,
        order.is_recent(),
    );
    let exclude_turn =
        own_turn_to_skip(handle, body.session_id.as_deref(), body.include_own_turn).await?;
    let window = RecallWindow {
        limit: fetch,
        exclude_turn,
    };
    let (rows, used_embedding) =
        recall_rows_hybrid(handle, &state, (&project, &body.query), window).await?;
    let (ranked, rerank) = recall_turns_rerank::order_turns(
        &state.knowledge_state(),
        &body.query,
        rows,
        (candidates, order),
    )
    .await;

    let degraded = !used_embedding;
    let retrieval_path = if used_embedding { "embedding" } else { "fts" };
    let pending_turns = if degraded {
        turns_waiting_for_embedding(handle).await
    } else {
        None
    };

    let mut turns: Vec<SimilarTurnDto> = ranked
        .into_iter()
        .take(limit as usize)
        .map(|(row, score)| {
            let mut turn = ranked_row_to_similar_turn(row);
            turn.rerank_score = score.map(|s| (f64::from(s) * 10_000.0).round() / 10_000.0);
            turn
        })
        .collect();
    add_answers(handle, &mut turns).await;
    crate::search_events::record_turn_recall(
        &state.knowledge_state(),
        asked,
        &body.query,
        &turns,
        &rerank,
    );
    Ok(Json(RecallSimilarTurnsResponse {
        more: recall_turns_detail::more(&turns, detail),
        turns: recall_turns_detail::entries(&turns, detail),
        retrieval_path,
        degraded,
        pending_turns,
        rerank,
    }))
}

async fn turns_waiting_for_embedding(
    handle: &crate::store::persistence::PersistHandle,
) -> Option<i64> {
    match handle.count_pending_embedding_turns().await {
        Ok(n) => Some(n),
        Err(e) => {
            tracing::warn!(error = %e, "recall_similar_turns: pending count failed");
            None
        }
    }
}

async fn add_answers(
    handle: &crate::store::persistence::PersistHandle,
    turns: &mut [SimilarTurnDto],
) {
    let ids: Vec<i64> = turns.iter().map(|turn| turn.turn.turn_id).collect();
    match handle.turn_answers(&ids).await {
        Ok(mut answers) => {
            for turn in turns {
                turn.turn.stop_response = answers.remove(&turn.turn.turn_id);
            }
        }
        Err(e) => {
            tracing::warn!(error = %e, "recall_similar_turns: closing answers not read");
        }
    }
}

const RECALL_QUERY_MAX_CHARS: usize = 4096;

fn validate_recall_query(body: &RecallSimilarTurnsBody) -> Result<(), Box<Response>> {
    if body.project.is_empty() {
        return Err(Box::new(
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "error": "`project` must be non-empty",
                })),
            )
                .into_response(),
        ));
    }
    if body.query.is_empty() {
        return Err(Box::new(
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "error": "`query` must be non-empty",
                })),
            )
                .into_response(),
        ));
    }
    if body.query.chars().count() > RECALL_QUERY_MAX_CHARS {
        return Err(Box::new(
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "error": "query too long",
                    "max_chars": RECALL_QUERY_MAX_CHARS,
                })),
            )
                .into_response(),
        ));
    }
    Ok(())
}

async fn recall_rows_hybrid(
    handle: &crate::store::persistence::PersistHandle,
    state: &AppState,
    (project, query): (&ProjectIdentity, &str),
    window: RecallWindow,
) -> Result<
    (
        Vec<crate::store::persistence::recall_reads::RankedTurnRow>,
        bool,
    ),
    Response,
> {
    let embedding_service = state.embedding_service();
    let rows = if embedding_service.is_available() {
        try_embedding_recall(handle, &embedding_service, (project, query), window).await
    } else {
        None
    };
    let used_embedding = rows.is_some();
    let rows = match rows {
        Some(r) => r,
        None => handle
            .knowledge()
            .recall_turns_by_fts(project, query, window.limit, window.exclude_turn)
            .await
            .map_err(|e| {
                tracing::warn!(
                    project = %project.project_path,
                    query = %query,
                    error = %e,
                    "recall_similar_turns: FTS query failed"
                );
                persist_error_response(e)
            })?,
    };
    Ok((rows, used_embedding))
}

async fn try_embedding_recall(
    handle: &crate::store::persistence::PersistHandle,
    embedding_service: &EmbeddingService,
    (project, query): (&ProjectIdentity, &str),
    window: RecallWindow,
) -> Option<Vec<crate::store::persistence::recall_reads::RankedTurnRow>> {
    let query_vec = embed_recall_query(embedding_service, &project.project_path, query).await?;
    let literal = crate::store::operator_turns::vector_to_text_literal(&query_vec);
    let model = embedding_service.model_name();
    recall_by_embedding(handle, (project, query), (&model, &literal), window).await
}

async fn embed_recall_query(
    embedding_service: &EmbeddingService,
    project: &str,
    query: &str,
) -> Option<Vec<f32>> {
    use crate::api::project_knowledge::query_vector_cache::QUERY_VECTORS;
    let key = crate::embed_worker::knowledge::model_key(embedding_service);
    if let Some(cached) = QUERY_VECTORS.get(&key, query) {
        return Some(cached);
    }
    match embedding_service.embed_query(query).await {
        Ok(v) => {
            QUERY_VECTORS.put(&key, query, v.clone());
            Some(v)
        }
        Err(e) => {
            tracing::warn!(
                project,
                error = %e,
                "recall_similar_turns: embedding the query failed; falling back to FTS"
            );
            None
        }
    }
}

async fn recall_by_embedding(
    handle: &crate::store::persistence::PersistHandle,
    (project, query): (&ProjectIdentity, &str),
    (model, literal): (&str, &str),
    window: RecallWindow,
) -> Option<Vec<crate::store::persistence::recall_reads::RankedTurnRow>> {
    let path = project.project_path.as_str();
    match handle
        .knowledge()
        .recall_turns_by_embedding(project, model, literal, window.limit, window.exclude_turn)
        .await
    {
        Ok(Some(found)) => {
            log_embedding_recall_hit(path, found.len());
            Some(found)
        }
        Ok(None) => {
            log_embedding_recall_empty(path);
            None
        }
        Err(e) => {
            log_embedding_recall_query_failed(path, query, &e);
            None
        }
    }
}

fn log_embedding_recall_hit(project: &str, rows: usize) {
    tracing::debug!(project, rows, "recall_similar_turns: embedding path");
}

fn log_embedding_recall_empty(project: &str) {
    tracing::debug!(
        project,
        "recall_similar_turns: no embedded rows in project; falling back to FTS"
    );
}

fn log_embedding_recall_query_failed(
    project: &str,
    query: &str,
    e: &crate::store::persistence::PersistError,
) {
    tracing::warn!(
        project,
        query,
        error = %e,
        "recall_similar_turns: embedding query failed; falling back to FTS"
    );
}

fn ranked_row_to_similar_turn(
    r: crate::store::persistence::recall_reads::RankedTurnRow,
) -> SimilarTurnDto {
    SimilarTurnDto {
        rank: r.rank,
        rerank_score: None,
        turn: OperatorTurnDto::from(crate::store::operator_turns::OperatorTurnRow {
            turn_id: r.turn_id,
            session_id: r.session_id,
            project_id: r.project_id,
            start_request_id: r.start_request_id,
            end_request_id: r.end_request_id,
            start_request_number: 0,
            end_request_number: 0,
            user_prompt: r.user_prompt,
            final_assistant_text: r.final_assistant_text,
            tool_call_count: r.tool_call_count,
            tool_error_count: r.tool_error_count,
            files_touched: r.files_touched,
            tools_used: r.tools_used,
            agents_dispatched: r.agents_dispatched,
            skills_used: Vec::new(),
            weasel_findings_count: r.weasel_findings_count,
            total_input_tokens: r.total_input_tokens,
            total_output_tokens: r.total_output_tokens,
            duration_ms: r.duration_ms,
            stop_response: None,
            stop_reason: None,
            stop_request_id: None,
            interrupted: r.interrupted,
            counts_as_correction: r.outcome == "corrected",
            outcome: r.outcome,
            outcome_evidence: r.outcome_evidence,
            classified_at: r.classified_at,
            created_at: r.created_at,
            updated_at: r.updated_at,
            prompt_kind: None,
            subject_command: None,
            subject_agent: None,
            model: None,
            outcome_bundle_id: None,
            reaction: None,
            delivery: None,
            outcome_source: None,
            live_verdict_id: None,
            outcome_projection_version: None,
        }),
    }
}
