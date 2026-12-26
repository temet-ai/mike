use mike_codex::exchange::{Answer, AnswerBlock, NewInput};
use mike_codex::responses::ResponsesSummary;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use uuid::Uuid;

use super::ResponsesState;
use super::record::{ExchangeRecord, ExchangeStatus, Finished};
use crate::capture::{InterceptedRequestInputs, build_intercepted_request};
use crate::extract::request::{TurnOrigin, TurnType};
use crate::store::RequestStore;
use crate::store::models::{HeldStreamBlock, InterceptedRequest, RequestId, RequestStatus};
use crate::store::operator_turns::{
    PromptKindClassificationInput, record_prompt_kind_classification,
};
use crate::store::persistence::capture_classification::classify_author_kind;
use crate::store::persistence::proxy_repo::ProxyPersist as _;
use crate::store::persistence::{HeldPolicy, PersistHandle, capture_retry};
use crate::store::updater::tool_results::extract_tool_results_from_body;
use crate::types::{RequestParams, ToolCall};

pub const ROW_PATH: &str = "/codex/responses";

struct Exchange {
    input: NewInput,
    answer: Answer,
}

struct Turn {
    kind: TurnType,
    origin: TurnOrigin,
    prompt: String,
}

pub(super) fn conversation(record: &ExchangeRecord) -> Option<Uuid> {
    let of_the_user = matches!(
        record.correlation.thread_source.as_deref(),
        None | Some("user")
    );
    of_the_user
        .then(|| super::injection::eligible_session(record))
        .flatten()
}

pub(super) async fn record(
    state: &ResponsesState,
    record: &mut ExchangeRecord,
    finished: &Finished,
) {
    let given = record.given.take();
    if finished.status == ExchangeStatus::Refused {
        return;
    }
    let (Some(persist), Some(session)) = (&state.persist, conversation(record)) else {
        return;
    };
    let Some(exchange) = read(record).await else {
        return;
    };
    let turn = turn_of(persist, session, record, &exchange.input).await;
    let id = match &given {
        Some(given) => given.request_id,
        None => row_id(persist).await,
    };
    let mut request = request_row(id, session, record, finished, &exchange, &turn);
    if let Some(host) = &state.host {
        super::answers::diagnose(host, &mut request).await;
    }
    write(state, persist, &request).await;
    classify(persist, session, &request, &turn).await;
    if let Some(host) = &state.host {
        if let Some(given) = given {
            super::lessons::record_supply(host, given, &request);
        }
        super::answers::harvest(host, &request, record.correlation.cwd.as_deref()).await;
    }
}

async fn row_id(persist: &PersistHandle) -> RequestId {
    match persist.reserve_request_id().await {
        Ok(id) => RequestId::from_raw(id.unsigned_abs()),
        Err(_) => RequestId::fallback(),
    }
}

async fn write(state: &ResponsesState, persist: &PersistHandle, request: &InterceptedRequest) {
    if let Some(host) = &state.host {
        RequestStore::record_finished(&host.store, request.clone()).await;
    } else {
        capture_retry::record(persist.clone(), request.clone(), HeldPolicy::WriteNow).await;
    }
}

async fn read(record: &ExchangeRecord) -> Option<Exchange> {
    match read_files(record).await {
        Ok(exchange) => Some(exchange),
        Err(error) => {
            tracing::warn!(error, capture = %record.spool.id, "Codex exchange adds no turn: its body was not readable");
            None
        }
    }
}

async fn read_files(record: &ExchangeRecord) -> Result<Exchange, String> {
    let request = super::injection::decoded_request(record).await?;
    let response = record.response_body.path.clone();
    let turn = record.correlation.provider_turn_id.clone();
    tokio::task::spawn_blocking(move || {
        let body = std::fs::read(request).map_err(|error| error.to_string())?;
        let input = mike_codex::exchange::read_new_input(&body, turn.as_deref())
            .map_err(|error| error.to_string())?;
        let answer = std::fs::read(response)
            .map(|stream| mike_codex::exchange::read_answer(&stream))
            .unwrap_or_default();
        Ok(Exchange { input, answer })
    })
    .await
    .map_err(|error| error.to_string())?
}

async fn turn_of(
    persist: &PersistHandle,
    session: Uuid,
    record: &ExchangeRecord,
    input: &NewInput,
) -> Turn {
    let origin = if input.opens_thread {
        TurnOrigin::PrimaryFirst
    } else {
        TurnOrigin::Primary
    };
    let continues = |kind| Turn {
        kind,
        origin: TurnOrigin::Primary,
        prompt: String::new(),
    };
    let Some(prompt) = &input.prompt else {
        return continues(TurnType::ToolLoop);
    };
    let turn_id = record.correlation.provider_turn_id.as_deref();
    if sent_again(persist, session, turn_id, prompt).await {
        return continues(TurnType::Continuation);
    }
    Turn {
        kind: TurnType::UserPrompt,
        origin,
        prompt: prompt.clone(),
    }
}

async fn sent_again(
    persist: &PersistHandle,
    session: Uuid,
    turn_id: Option<&str>,
    prompt: &str,
) -> bool {
    let Some(turn_id) = turn_id else {
        return false;
    };
    match persist.proxy().codex_prompt_of_newest_turn(session).await {
        Ok(newest) => newest.is_some_and(|(id, text)| id == turn_id && text == prompt),
        Err(error) => {
            tracing::warn!(%error, session_id = %session, "the newest Codex turn was not read; the prompt is stored as new");
            false
        }
    }
}

fn request_row(
    id: RequestId,
    session: Uuid,
    record: &ExchangeRecord,
    finished: &Finished,
    exchange: &Exchange,
    turn: &Turn,
) -> InterceptedRequest {
    let body = messages_body(&exchange.input);
    let tool_results = extract_tool_results_from_body(&body);
    let mut request = build_intercepted_request(InterceptedRequestInputs {
        id,
        session_id: session.to_string(),
        method: record.method.clone(),
        path: ROW_PATH.into(),
        request_headers: header_pairs(&record.request_headers),
        request_body: serde_json::to_vec(&body).ok().map(Into::into),
        model: exchange
            .input
            .model
            .clone()
            .or_else(|| record.model.clone()),
        is_streaming: true,
        message_count: 1,
        is_tool_loop: turn.kind == TurnType::ToolLoop,
        last_user_message: turn.prompt.clone(),
        tool_names: Vec::new(),
        params: params(exchange.input.effort.clone()),
        project: None,
        git_repo: None,
        human_prompt: turn.prompt.clone(),
        turn_type: turn.kind.to_string(),
        turn_origin: turn.origin.to_string(),
        subagent_persona: None,
        tool_results_in_body: tool_results.clone(),
        filter_applied: false,
        sent_body: None,
        transformation_manifest: None,
        system_prompt: Default::default(),
        claude_code_agent_id: None,
    });
    request.tool_results = tool_results;
    request.created_at = record.created_at;
    request.completed_at = Some(finished.ended_at);
    request.response_status = record.response_status;
    request.response_headers = record.response_headers.as_ref().map(header_pairs);
    request.upstream_request_id = record.upstream_request_id.clone();
    request.upstream_message_id = finished.summary.response_id.clone();
    request.status = status(record, finished);
    request.stop_reason = stop_reason(&finished.summary, &exchange.answer).map(str::to_owned);
    request.stream_blocks = stream_blocks(&exchange.answer, finished);
    request.expected_stream_block_count = i32::try_from(request.stream_blocks.len()).unwrap_or(0);
    request.tool_calls = tool_calls(&exchange.answer);
    request
}

fn params(effort: Option<String>) -> RequestParams {
    RequestParams {
        max_tokens: None,
        temperature: None,
        thinking_enabled: false,
        thinking_budget: None,
        thinking_mode: None,
        effort,
    }
}

fn messages_body(input: &NewInput) -> Value {
    let results = input.tool_outputs.iter().map(|output| {
        json!({"type": "tool_result", "tool_use_id": output.call_id, "content": output.content})
    });
    let prompt = input
        .prompt
        .iter()
        .map(|text| json!({"type": "text", "text": text}));
    let content: Vec<Value> = results.chain(prompt).collect();
    json!({"model": input.model, "messages": [{"role": "user", "content": content}]})
}

pub(super) fn header_pairs(headers: &Value) -> Vec<(String, String)> {
    serde_json::from_value(headers.clone()).unwrap_or_default()
}

pub(super) fn user_agent(record: &ExchangeRecord) -> Option<String> {
    header_pairs(&record.request_headers)
        .into_iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
        .map(|(_, value)| value)
}

fn status(record: &ExchangeRecord, finished: &Finished) -> RequestStatus {
    let refused = record.response_status.filter(|status| *status >= 400);
    let error = finished
        .error
        .clone()
        .or_else(|| finished.summary.error.clone())
        .or_else(|| refused.map(|status| format!("upstream answered {status}")));
    match error {
        Some(error) => RequestStatus::Error(error),
        None if finished.status == ExchangeStatus::Complete => RequestStatus::Complete,
        None => RequestStatus::Error(finished.status.as_db_str().into()),
    }
}

fn stop_reason(summary: &ResponsesSummary, answer: &Answer) -> Option<&'static str> {
    match summary.state.as_deref() {
        Some("completed") if answer.waits_for_tools() => Some("tool_use"),
        Some("completed") if answer.ends_on_commentary => Some("pause_turn"),
        Some("completed") => Some("end_turn"),
        Some("incomplete") => Some("max_tokens"),
        _ => None,
    }
}

fn stream_blocks(answer: &Answer, finished: &Finished) -> Vec<HeldStreamBlock> {
    answer
        .blocks
        .iter()
        .zip(0_i32..)
        .map(|(block, seq_ord)| {
            let (block_type, content, phase, call) = match block {
                AnswerBlock::Text { text, phase } => ("text", text.as_str(), phase.clone(), None),
                AnswerBlock::Call { id, .. } => ("tool_use", "", None, Some(id.clone())),
            };
            HeldStreamBlock {
                seq_ord,
                block_type: block_type.into(),
                content: content.into(),
                phase,
                signature: None,
                wire_tool_use_id: call,
                content_sha256: hex::encode(Sha256::digest(content.as_bytes())),
                arrived_at: finished.ended_at,
            }
        })
        .collect()
}

fn tool_calls(answer: &Answer) -> Vec<ToolCall> {
    answer
        .blocks
        .iter()
        .filter_map(|block| match block {
            AnswerBlock::Text { .. } => None,
            AnswerBlock::Call {
                id, name, input, ..
            } => Some(ToolCall {
                tool_id: id.clone(),
                name: name.clone(),
                input_json: input.to_string(),
                complete: true,
            }),
        })
        .collect()
}

async fn classify(
    persist: &PersistHandle,
    session: Uuid,
    request: &InterceptedRequest,
    turn: &Turn,
) {
    if turn.kind != TurnType::UserPrompt {
        return;
    }
    let session_db_id = match persist.ensure_runtime_session(session).await {
        Ok(id) => Some(id),
        Err(error) => {
            tracing::warn!(%error, session_id = %session, "Codex session not read for its prompt's kind");
            None
        }
    };
    let author = classify_author_kind(
        &request.turn_origin,
        &request.human_prompt,
        &request.last_user_message,
        false,
        false,
    );
    record_prompt_kind_classification(
        Some(persist),
        PromptKindClassificationInput {
            turn_origin: &turn.origin,
            turn_type: &turn.kind,
            request_id: request.id,
            session_id: &request.session_id,
            session_db_id,
            human_prompt: &request.human_prompt,
            last_user_message: &request.last_user_message,
            author,
            has_agent_id: false,
            user_agent: crate::store::persistence::opening_launch::user_agent(request),
            driven: crate::store::persistence::opening_launch::driven_by_a_program(request),
        },
    )
    .await;
}

#[cfg(test)]
#[path = "turns_tests.rs"]
mod tests;
