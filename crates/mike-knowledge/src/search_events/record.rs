use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use super::shown;
use crate::api::handlers::turn_dto::SimilarTurnDto;
use crate::api::rerank_search::RerankReport;
use crate::semantic::KnowledgeState;
use crate::store::persistence::project_knowledge::KnowledgeQuery;
use crate::store::persistence::search_events::NewSearchEvent;

const KNOWLEDGE_TOOL: &str = "search_project_knowledge";
const TURNS_TOOL: &str = "recall_similar_turns";

#[derive(Debug, Clone, Copy)]
pub struct Asked {
    pub caller: Option<Uuid>,
    pub at: DateTime<Utc>,
}

impl Asked {
    pub fn now(caller: Option<&str>) -> Self {
        Self {
            caller: caller.and_then(|raw| Uuid::parse_str(raw.trim()).ok()),
            at: Utc::now(),
        }
    }
}

pub struct Draft {
    pub tool: &'static str,
    pub query: String,
    pub kind_filter: Option<String>,
    pub returned: Value,
    pub rerank_state: &'static str,
    pub decided_as: Option<Uuid>,
}

pub struct SearchLog(Draft);

impl SearchLog {
    pub fn knowledge(input: &KnowledgeQuery, answer: &Value) -> Self {
        Self(knowledge_draft(input, answer))
    }

    pub fn decided_as(mut self, search: Option<Uuid>) -> Self {
        self.0.decided_as = search;
        self
    }

    pub fn delivered_as(mut self, delivered: &Value) -> Self {
        shown::set_from_items(&mut self.0.returned, &delivered["items"]);
        self
    }

    pub fn record(self, state: &KnowledgeState, asked: Asked) {
        spawn_record(state, asked, self.0);
    }
}

pub fn record_turn_recall(
    state: &KnowledgeState,
    asked: Asked,
    query: &str,
    turns: &[SimilarTurnDto],
    report: &RerankReport,
) {
    spawn_record(state, asked, turns_draft(query, turns, report));
}

pub fn knowledge_draft(input: &KnowledgeQuery, answer: &Value) -> Draft {
    let items = answer["items"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let mut returned = Value::Array(items.iter().map(knowledge_entry).collect());
    shown::set_from_items(&mut returned, &answer["items"]);
    Draft {
        tool: KNOWLEDGE_TOOL,
        query: input.query.clone(),
        kind_filter: input.kind.clone(),
        returned,
        rerank_state: state_label(answer["rerank"]["state"].as_str()),
        decided_as: None,
    }
}

fn knowledge_entry(item: &Value) -> Value {
    scored_entry(
        item["reference"].clone(),
        item["rank"].clone(),
        item.get("rerank_score"),
    )
}

pub fn turns_draft(query: &str, turns: &[SimilarTurnDto], report: &RerankReport) -> Draft {
    let entries = turns
        .iter()
        .map(|turn| {
            let rerank_score = turn.rerank_score.map(Value::from);
            scored_entry(
                json!(format!("turn:{}", turn.turn.turn_id)),
                json!(turn.rank),
                rerank_score.as_ref(),
            )
        })
        .collect();
    let mut returned = Value::Array(entries);
    shown::set_first_turn(&mut returned, turns);
    Draft {
        tool: TURNS_TOOL,
        query: query.to_owned(),
        kind_filter: None,
        returned,
        rerank_state: report.state.as_str(),
        decided_as: None,
    }
}

fn scored_entry(reference: Value, score: Value, rerank_score: Option<&Value>) -> Value {
    let mut entry = json!({"reference": reference, "score": score});
    if let Some(rerank_score) = rerank_score {
        entry["rerank_score"] = rerank_score.clone();
    }
    entry
}

fn state_label(state: Option<&str>) -> &'static str {
    match state {
        Some("reranked") => "reranked",
        Some("loading") => "loading",
        Some("unavailable") => "unavailable",
        _ => "off",
    }
}

pub fn spawn_record(state: &KnowledgeState, asked: Asked, draft: Draft) {
    let Some(persist) = state.persist().cloned() else {
        return;
    };
    state.tracker.spawn(async move {
        let event = NewSearchEvent {
            caller: asked.caller,
            asked_at: asked.at,
            tool: draft.tool,
            query: &draft.query,
            kind_filter: draft.kind_filter.as_deref(),
            returned: &draft.returned,
            rerank_state: draft.rerank_state,
        };
        let stored = match persist.knowledge().record_search_event(&event).await {
            Ok(id) => match draft.decided_as {
                Some(search) => persist.knowledge().note_search_decision(id, search).await,
                None => Ok(()),
            },
            Err(error) => Err(error),
        };
        if let Err(error) = stored {
            tracing::warn!(tool = draft.tool, error = %error, "search_events: could not record a search");
        }
    });
}
