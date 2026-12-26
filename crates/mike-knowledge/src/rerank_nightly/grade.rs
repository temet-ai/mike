use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use std::collections::HashMap;

use serde_json::Value;

use super::first_ten::{Scored, first_ten_references, grade_first_ten, turn_query_with};
use super::search_decide::{NoAnswer, SearchJev};
use crate::api::project_knowledge::rerank_page::{QueryVector, documents_for};
use crate::api::project_knowledge::retrieval::query_vector;
use crate::api::rerank_search::score;
use crate::embed_worker::knowledge::model_key;
use crate::llm::decisions::record::DecisionSubject;
use crate::search_ranking::Candidate;
use crate::search_ranking::tuning::{GradeCandidate, reranked_order};
use crate::semantic::KnowledgeState;
use crate::store::persistence::project_knowledge::KnowledgeQuery;
use crate::store::persistence::search_grades::{NewGrade, UngradedEvent};
use crate::store::persistence::{PersistError, PersistHandle};

pub const GRADER: i16 = 2;
const CANDIDATE_ROWS: i64 = 200;
const CHUNK_DOCUMENTS: usize = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Graded {
    Recorded,
    LeftOpen(NoAnswer),
    RerankerFailed,
}

pub async fn grade_event(
    state: &KnowledgeState,
    persist: &PersistHandle,
    event: &UngradedEvent,
    jev: Option<&SearchJev>,
    template: &str,
) -> Result<Graded, PersistError> {
    let vector = embed_query(state, &event.query).await;
    let input = KnowledgeQuery {
        project: event.project_uuid.to_string(),
        query: event.query.clone(),
        kind: event.kind_filter.clone(),
        semantic_cut: state.rerank_service().ranking().semantic_cut(),
        ..KnowledgeQuery::default()
    };
    let mut rows = persist
        .knowledge()
        .knowledge_candidate_rows(event.project_id, &input, CANDIDATE_ROWS, vector.as_ref())
        .await?;
    rows.truncate(usize::try_from(CANDIDATE_ROWS).unwrap_or(usize::MAX));
    let documents = documents_for(persist, event.project_id, &rows, vector.as_ref()).await;
    let Some(scores) = rerank_all(state, &event.query, &documents).await else {
        return Ok(Graded::RerankerFailed);
    };
    let candidates = grade_candidates(&rows, &scores);
    let window = state.rerank_service().current_config().candidates;
    let stored = serde_json::to_value(&candidates).unwrap_or(Value::Null);
    let plain = plain_references(&candidates);
    let reranked = reranked_references(&candidates, window);
    let turn = turn_query_with(template, &event.query, event.turn_prompt.as_deref());
    let references = first_ten_references(&event.returned);
    let (candidates, documents) = first_ten_candidates(candidates, documents, &event.returned);
    let texts = first_ten_texts(
        persist,
        event.project_id,
        &references,
        (&candidates, &documents),
        &event.returned,
        vector.as_ref(),
    )
    .await;
    let graded = grade_first_ten(
        state,
        &references,
        turn.as_deref(),
        &Scored {
            candidates: &candidates,
            texts: &texts,
            jev,
            query: &event.query,
            turn_prompt: event.turn_prompt.as_deref(),
            used: &event.used_references,
            event_id: event.event_id,
            subject: DecisionSubject {
                session_id: event.session_id,
                request_id: event.request_id,
                project_id: Some(event.project_id),
                ..DecisionSubject::default()
            },
        },
    )
    .await;
    let first = match graded {
        Ok(first) => first,
        Err(no_answer) => return Ok(Graded::LeftOpen(no_answer)),
    };
    let first_ten = serde_json::to_value(&first.results).unwrap_or(Value::Array(Vec::new()));
    persist
        .knowledge()
        .insert_search_grade(&NewGrade {
            event_id: event.event_id,
            candidates: &stored,
            used_references: &event.used_references,
            plain_positions: &positions(&event.used_references, &plain),
            reranked_positions: &positions(&event.used_references, &reranked),
            first_ten: &first_ten,
            turn_prompt: event.turn_prompt.as_deref(),
            relevant_references: &first.relevant,
            grader: GRADER,
        })
        .await?;
    Ok(Graded::Recorded)
}

pub(super) fn first_ten_candidates(
    candidates: Vec<GradeCandidate>,
    documents: Vec<String>,
    returned: &Value,
) -> (Vec<GradeCandidate>, Vec<String>) {
    let shown = shown_texts(returned);
    candidates
        .into_iter()
        .zip(documents)
        .filter(|(candidate, _)| !is_read_as_shown(&candidate.reference, &shown))
        .unzip()
}

pub async fn first_ten_texts(
    persist: &PersistHandle,
    project: i64,
    references: &[String],
    (candidates, documents): (&[GradeCandidate], &[String]),
    returned: &Value,
    vector: Option<&QueryVector>,
) -> Vec<Option<String>> {
    let rerun: Vec<Option<String>> = references
        .iter()
        .map(|reference| {
            candidates
                .iter()
                .position(|c| &c.reference == reference)
                .and_then(|at| documents.get(at))
                .cloned()
        })
        .collect();
    let shown = shown_texts(returned);
    let missing: Vec<(String, i64)> = references
        .iter()
        .zip(&rerun)
        .filter(|(reference, text)| text.is_none() && !is_read_as_shown(reference, &shown))
        .map(|(reference, _)| (reference.clone(), project))
        .collect();
    let passages = passages_by_reference(persist, &missing, vector).await;
    references
        .iter()
        .zip(rerun)
        .map(|(reference, text)| {
            text.or_else(|| passages.get(reference).cloned())
                .or_else(|| shown.get(reference.as_str()).map(|s| (*s).to_owned()))
        })
        .collect()
}

async fn passages_by_reference(
    persist: &PersistHandle,
    found: &[(String, i64)],
    vector: Option<&QueryVector>,
) -> HashMap<String, String> {
    if found.is_empty() {
        return HashMap::new();
    }
    persist
        .knowledge()
        .knowledge_rerank_passages(found, vector)
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "rerank_nightly: passages of the first ten were not read");
            HashMap::new()
        })
}

fn is_read_as_shown(reference: &str, shown: &HashMap<&str, &str>) -> bool {
    reference.starts_with("work_thread:") && shown.contains_key(reference)
}

fn shown_texts(returned: &Value) -> HashMap<&str, &str> {
    returned
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let reference = item["reference"].as_str()?;
            let shown = item["shown"].as_str().filter(|s| !s.trim().is_empty())?;
            Some((reference, shown))
        })
        .collect()
}

pub async fn embed_query(
    state: &KnowledgeState,
    query: &str,
) -> Option<crate::api::project_knowledge::rerank_page::QueryVector> {
    let service = state.embedding_service();
    if query.trim().is_empty() || !service.is_available() {
        return None;
    }
    query_vector(&service, &model_key(&service), query).await
}

pub async fn rerank_all(
    state: &KnowledgeState,
    query: &str,
    documents: &[String],
) -> Option<Vec<Option<f64>>> {
    let mut scores: Vec<Option<f64>> = vec![None; documents.len()];
    let mut answered = documents.is_empty();
    for (chunk_index, chunk) in documents.chunks(CHUNK_DOCUMENTS).enumerate() {
        let base = chunk_index * CHUNK_DOCUMENTS;
        match score(state, query, chunk).await {
            Ok(chunk_scores) => {
                answered = true;
                for chunk_score in chunk_scores.scores {
                    if let Some(slot) = scores.get_mut(base + chunk_score.index) {
                        *slot = Some(f64::from(chunk_score.score));
                    }
                }
            }
            Err(report) => {
                tracing::debug!(detail = ?report.detail, "rerank_nightly: a chunk was not scored");
            }
        }
    }
    answered.then_some(scores)
}

fn grade_candidates(rows: &[Value], scores: &[Option<f64>]) -> Vec<GradeCandidate> {
    rows.iter()
        .zip(scores)
        .map(|(row, rerank_score)| {
            let candidate = Candidate::from_row(row);
            GradeCandidate {
                reference: candidate.reference,
                kind: candidate.kind,
                lexical: candidate.lexical,
                semantic: candidate.semantic,
                rerank_score: *rerank_score,
            }
        })
        .collect()
}

fn plain_references(candidates: &[GradeCandidate]) -> Vec<String> {
    candidates.iter().map(|c| c.reference.clone()).collect()
}

fn reranked_references(candidates: &[GradeCandidate], window: usize) -> Vec<String> {
    let scores: Vec<Option<f64>> = candidates.iter().map(|c| c.rerank_score).collect();
    let identity: Vec<usize> = (0..candidates.len()).collect();
    reranked_order(identity, &scores, window)
        .into_iter()
        .map(|index| candidates[index].reference.clone())
        .collect()
}

pub fn positions(used: &[String], ordered: &[String]) -> Vec<i32> {
    used.iter()
        .map(|reference| {
            ordered
                .iter()
                .position(|candidate| candidate == reference)
                .and_then(|index| i32::try_from(index + 1).ok())
                .unwrap_or(0)
        })
        .collect()
}
