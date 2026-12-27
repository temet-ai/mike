use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use mike_codex::exchange::NewInput;
use mike_codex::injection::{Insert, RequestInfo};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::record::ExchangeRecord;
use crate::llm::decisions::asked_for;
use crate::session_state::contexts::{ClientCause, ClientEvent, Reporter};
use crate::session_state::{FirstSight, client_model};
use crate::state::AppState;
use crate::state::lesson_hooks::{LessonAttribution, PromptAsk, PromptContext, SupplyCapture};
use crate::state_store::{MemoKind, MemoView, REQUEST_PRIME_BUDGET, Read, prime_session};
use crate::store::models::{InterceptedRequest, RequestId};

const PROMPT_WAIT: Duration = Duration::from_secs(3);
const LANE: &str = "primary";
const LEAD_IN: &str = "Context from mike, the proxy this session runs through; the person did not type it. It holds lessons recorded in earlier sessions and notes on this project. Apply what fits the task.";

static HELD: MemoView<Held> = MemoView::new(MemoKind::CodexContext);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Held {
    text: String,
    lessons: Vec<i64>,
}

#[derive(Debug)]
pub struct Given {
    pub request_id: RequestId,
    context: Option<PromptContext>,
}

type HeldItems = Vec<(String, Arc<Held>)>;

pub(super) async fn inserts(
    host: &AppState,
    record: &mut ExchangeRecord,
    body: &Path,
    info: &RequestInfo,
) -> Vec<Insert> {
    let Some(session) = super::turns::conversation(record) else {
        return Vec::new();
    };
    let key = session.to_string();
    if !prime_session(&key, REQUEST_PRIME_BUDGET).await.known() {
        return Vec::new();
    }
    let Some(held) = still_in_history(host, record, session, info).await else {
        return Vec::new();
    };
    if !info.last_input_is_tool_result {
        give(host, record, (session, body), &held).await;
    }
    items(&key)
        .unwrap_or_default()
        .into_iter()
        .map(|(after_item, held)| Insert {
            after_item,
            text: held.text.clone(),
        })
        .collect()
}

fn items(session: &str) -> Option<HeldItems> {
    match HELD.entries(session) {
        Read::Known(entries) => Some(entries.unwrap_or_default()),
        Read::Unknown => None,
    }
}

async fn still_in_history(
    host: &AppState,
    record: &ExchangeRecord,
    session: Uuid,
    info: &RequestInfo,
) -> Option<HeldItems> {
    let key = session.to_string();
    let present: HashSet<&str> = info.item_ids.iter().map(String::as_str).collect();
    let (kept, gone): (HeldItems, HeldItems) = items(&key)?
        .into_iter()
        .partition(|(item, _)| present.contains(item.as_str()));
    if gone.is_empty() {
        return Some(kept);
    }
    if let Err(error) = begin_context(host, record, session).await {
        tracing::warn!(error, session_id = %session, "a Codex session's shortened history was not recorded; its lost lessons are not given again yet");
        return Some(kept);
    }
    for (item, _) in gone {
        HELD.delete(&key, &item);
    }
    Some(kept)
}

async fn begin_context(
    host: &AppState,
    record: &ExchangeRecord,
    session: Uuid,
) -> Result<(), String> {
    let persist = host.persist().ok_or("persistence is off")?;
    let session_id = persist
        .ensure_runtime_session(session)
        .await
        .map_err(|error| error.to_string())?;
    let event = ClientEvent {
        event_id: record.spool.id,
        at: record.created_at,
    };
    persist
        .record_context_start(session_id, ClientCause::Compacted, Reporter::Proxy, event)
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

async fn give(
    host: &AppState,
    record: &mut ExchangeRecord,
    (session, body): (Uuid, &Path),
    held: &HeldItems,
) {
    let Some(input) = new_input(record, body).await else {
        return;
    };
    let (Some(prompt), Some(item)) = (&input.prompt, &input.prompt_item) else {
        return;
    };
    if held.iter().any(|(known, _)| known == item) {
        return;
    }
    sight_client(host, record, session).await;
    let Some(request_id) = row_id(host).await else {
        return;
    };
    let ask = PromptAsk {
        session,
        cwd: record.correlation.cwd.as_deref().unwrap_or_default(),
        prompt,
        last_answer: input.last_answer.as_deref(),
        held: held
            .iter()
            .flat_map(|(_, held)| held.lessons.iter().copied())
            .collect(),
        request_id,
    };
    let key = session.to_string();
    let answer = answer(host, ask);
    let context = client_model::within(&key, input.model.as_deref(), answer).await;
    if let Some(ref context) = context {
        let held = Held {
            text: format!("{LEAD_IN}\n\n{}", context.text),
            lessons: context.lessons.clone(),
        };
        HELD.put(&key, item, held, None);
    }
    record.given = Some(Given {
        request_id,
        context,
    });
}

async fn row_id(host: &AppState) -> Option<RequestId> {
    let id = host.persist()?.reserve_request_id().await.ok()?;
    Some(RequestId::from_raw(id.unsigned_abs()))
}

async fn sight_client(host: &AppState, record: &ExchangeRecord, session: Uuid) {
    let Some(persist) = host.persist() else {
        return;
    };
    let client = FirstSight::of_user_agent(super::turns::user_agent(record).as_deref());
    if let Err(error) = persist.admit_reported_session(session, client).await {
        tracing::warn!(%error, session_id = %session, "a Codex session's client was not recorded before its lessons were chosen");
    }
}

async fn answer(host: &AppState, ask: PromptAsk<'_>) -> Option<PromptContext> {
    let session = ask.session;
    let asked = host.lesson_hooks().prompt_context(host, ask);
    match tokio::time::timeout(PROMPT_WAIT, asked).await {
        Ok(answer) => answer,
        Err(_) => {
            tracing::warn!(session_id = %session, "a Codex prompt went on without lessons: they took too long");
            None
        }
    }
}

async fn new_input(record: &ExchangeRecord, body: &Path) -> Option<NewInput> {
    let body = body.to_path_buf();
    let turn = record.correlation.provider_turn_id.clone();
    tokio::task::spawn_blocking(move || {
        let bytes = std::fs::read(body).ok()?;
        mike_codex::exchange::read_new_input(&bytes, turn.as_deref()).ok()
    })
    .await
    .ok()
    .flatten()
}

pub(super) fn record_supply(host: &AppState, given: Given, request: &InterceptedRequest) {
    let Given {
        request_id,
        context,
    } = given;
    if let Some(persist) = host.persist() {
        asked_for::request_captured(persist, request_id, request_id);
    }
    let Some(context) = context else {
        return;
    };
    let original = request.request_body.clone().unwrap_or_default();
    let opens = request.turn_origin == "primary_first";
    host.lesson_hooks().spawn_supply_records(
        host,
        SupplyCapture {
            request_id,
            session_id: &request.session_id,
            original: &original,
            proxy_lessons: &context.lessons,
            proxy_topics: &context.topics,
            proxy_cards: &context.cards,
            project_id: host
                .session_places
                .place(&request.session_id)
                .map(|place| place.project_id),
            own_lane: true,
            starts_context: opens,
            continues: !opens,
        },
    );
    host.lesson_hooks().attribute(
        host,
        LessonAttribution {
            session_id: &request.session_id,
            lane: LANE,
            persona: None,
            injected: context.lessons,
            mod_lessons: Vec::new(),
            request_id,
        },
    );
}

#[cfg(test)]
#[path = "lessons_tests.rs"]
mod tests;
