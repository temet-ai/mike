use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use std::collections::{HashMap, HashSet};

use uuid::Uuid;

use crate::analysis::EmbeddingService;
use crate::analysis::embeddings::EmbedError;
use crate::decision_labels::LabelSettings;
use crate::lesson_cache::relevance::{VectorsKey, eligible_ids};
use crate::lesson_cache::situation::WantedState;
use crate::lesson_cache::{ActiveSelection, LessonRelevance, LessonSnapshot};
use crate::llm::decisions::ambient;
use crate::parts::PartSettings as _;
use crate::reminders::supply_floor;
use crate::semantic::facets::prompt_head;
use crate::store::persistence::{PersistError, PersistHandle};

pub use crate::lesson_cache::outcome;

const EMBED_NOW_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(1500);
const EARLIER_TURNS: i64 = 3;

static ONE_READS_THE_FIT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub struct PromptNow<'a> {
    pub session: &'a str,
    pub query: &'a str,
    pub prompt: &'a str,
    pub earlier: Option<&'a [Vec<f32>]>,
}

fn model_at(service: &EmbeddingService) -> String {
    format!("{}:{}", service.url(), service.model_name())
}

pub async fn record_embedder_key(
    persist: &PersistHandle,
    service: &EmbeddingService,
) -> Option<String> {
    if !service.is_available() {
        return None;
    }
    match persist.knowledge().current_semantic_embedder().await {
        Ok(record) => record
            .filter(|record| record.model == service.model_name())
            .map(|record| record.embedder_key),
        Err(error) => {
            tracing::warn!(%error, "embedder of record unavailable; lessons keep the text rule");
            None
        }
    }
}

pub async fn earlier_turns(
    persist: Option<&PersistHandle>,
    service: &EmbeddingService,
    session: Uuid,
) -> Option<Vec<Vec<f32>>> {
    let persist = persist?;
    let embedder = record_embedder_key(persist, service).await?;
    persist
        .lessons()
        .recent_turn_vectors(session, &embedder, EARLIER_TURNS)
        .await
        .inspect_err(|error| {
            tracing::warn!(%error, "earlier turn vectors unavailable; lessons keep the text rule");
        })
        .ok()
}

async fn refresh_situations(
    relevance: &LessonRelevance,
    persist: &PersistHandle,
    (model, model_name): (&str, &str),
) {
    if !relevance.situations_due().await {
        return;
    }
    let read = persist.lessons().lesson_situations(model_name);
    match while_history_stands(persist, read).await {
        Some(rows) => relevance.replace_situations(model, rows).await,
        None => relevance.lose_situations().await,
    }
}

async fn while_history_stands<T>(
    persist: &PersistHandle,
    read: impl Future<Output = Result<Vec<T>, PersistError>>,
) -> Option<Vec<T>> {
    let stands = persist.lessons().lesson_history_stands().await;
    if stands.inspect_err(warn_history_unread).ok()? {
        read.await.inspect_err(warn_history_unread).ok()
    } else {
        tracing::debug!("lesson counts and situations wait for the next pass over the receipts");
        None
    }
}

fn warn_history_unread(error: &PersistError) {
    tracing::warn!(%error, "lesson counts and situations not read; lessons are ordered by match alone until they are");
}

pub async fn check_history(relevance: &LessonRelevance, persist: &PersistHandle) {
    let stands = persist.lessons().lesson_history_stands().await;
    if !stands.inspect_err(warn_history_unread).unwrap_or_default() {
        relevance.lose_history().await;
    }
}

async fn refresh_outcomes(
    relevance: &LessonRelevance,
    persist: &PersistHandle,
    eligible: &HashSet<i64>,
) {
    if !relevance.outcomes_due().await {
        return;
    }
    refresh_selection(relevance, persist).await;
    refresh_records(relevance, persist, eligible).await;
}

async fn refresh_records(
    relevance: &LessonRelevance,
    persist: &PersistHandle,
    eligible: &HashSet<i64>,
) {
    let ids: Vec<i64> = eligible.iter().copied().collect();
    let read = persist.lessons().lesson_records(&ids);
    match while_history_stands(persist, read).await {
        Some(rows) => relevance.replace_outcomes(rows).await,
        None => relevance.lose_outcomes().await,
    }
}

async fn refresh_selection(relevance: &LessonRelevance, persist: &PersistHandle) {
    let _turn = ONE_READS_THE_FIT.lock().await;
    let fit = fit_to_use(relevance, persist).await;
    relevance.replace_model(fit.inspect_err(warn_fit_unread).unwrap_or_default());
}

async fn fit_to_use(
    relevance: &LessonRelevance,
    persist: &PersistHandle,
) -> Result<Option<ActiveSelection>, PersistError> {
    let rows = persist.fetch_settings().await?;
    let settings = LabelSettings::of_rows(&rows.into_iter().collect());
    relevance.replace_shares(settings.draw_shares());
    let decides = ambient::decider(supply_floor::POINT).is_some_and(|decider| decider.applies());
    if !settings.fitted_models || (ambient::installed() && !decides) {
        return Ok(None);
    }
    persist.lessons().selection_in_force().await
}

fn warn_fit_unread(error: &PersistError) {
    tracing::warn!(%error, "lesson selection: settings or fit not read; no fit decides until they are");
}

pub async fn reload_selection(relevance: &LessonRelevance, persist: &PersistHandle, fits: bool) {
    if fits {
        refresh_selection(relevance, persist).await;
        return;
    }
    relevance.replace_model(None);
    let _turn = ONE_READS_THE_FIT.lock().await;
    relevance.replace_model(None);
}

fn warn_vectors_unavailable(error: &PersistError) {
    tracing::warn!(%error, "lesson relevance vectors unavailable; using lexical ranking");
}

pub async fn refresh(
    relevance: &LessonRelevance,
    service: &EmbeddingService,
    persist: &PersistHandle,
    snapshot: &LessonSnapshot,
) {
    let eligible = eligible_ids(snapshot);
    refresh_outcomes(relevance, persist, &eligible).await;
    if !service.is_available() {
        relevance.forget_vectors().await;
        return;
    }
    let (model, model_name) = (model_at(service), service.model_name());
    let loaded = load_changed_vectors(relevance, persist, &model_name, eligible).await;
    let Some(changed) = loaded.inspect_err(warn_vectors_unavailable).ok() else {
        return;
    };
    let pending = relevance.take_pending(&model, changed).await;
    refresh_situations(relevance, persist, (&model, &model_name)).await;
    note_pending_states(relevance, service, persist, (&model, pending.states)).await;
    embed_pending_queries(relevance, service, &model, pending.queries).await;
}

pub async fn embed_now(
    relevance: &LessonRelevance,
    service: &EmbeddingService,
    now: PromptNow<'_>,
) -> bool {
    if now.query.is_empty() || !service.is_available() {
        return false;
    }
    let model = model_at(service);
    let (query_ready, ()) = tokio::join!(
        embed_query_now(relevance, service, &model, now.query),
        note_state_now(relevance, service, &model, &now),
    );
    query_ready
}

pub async fn embed_words(
    relevance: &LessonRelevance,
    service: &EmbeddingService,
    words: &str,
) -> bool {
    if words.is_empty() {
        return false;
    }
    let is_known = relevance.query_to_embed(words).await.is_none();
    is_known
        || (service.is_available()
            && embed_query_now(relevance, service, &model_at(service), words).await)
}

async fn note_state_now(
    relevance: &LessonRelevance,
    service: &EmbeddingService,
    model: &str,
    now: &PromptNow<'_>,
) {
    let Some(earlier) = now.earlier else {
        return;
    };
    let wanted = WantedState::new(now.session, now.query, now.prompt);
    if let Some(vector) = in_time(prompt_vector(service, model, now.prompt))
        .await
        .flatten()
    {
        relevance.note_state(model, &wanted, &vector, earlier).await;
    }
}

async fn prompt_vector(
    service: &EmbeddingService,
    model: &str,
    prompt: &str,
) -> Result<Option<Vec<f32>>, EmbedError> {
    let Some(head) = prompt_head(prompt, service.chunk_max_chars()) else {
        return Ok(None);
    };
    let vector = service.embed_documents(&[head]).await?.pop();
    Ok(vector.filter(|_| model_at(service) == model))
}

async fn note_pending_states(
    relevance: &LessonRelevance,
    service: &EmbeddingService,
    persist: &PersistHandle,
    (model, wanted): (&str, Vec<WantedState>),
) {
    for wanted in wanted {
        let Ok(session) = Uuid::parse_str(&wanted.session) else {
            continue;
        };
        let Some(earlier) = earlier_turns(Some(persist), service, session).await else {
            continue;
        };
        match prompt_vector(service, model, &wanted.prompt).await {
            Ok(Some(vector)) => {
                relevance
                    .note_state(model, &wanted, &vector, &earlier)
                    .await;
            }
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(%error, "session state not embedded; lessons keep the text rule");
            }
        }
    }
}

async fn embed_query_now(
    relevance: &LessonRelevance,
    service: &EmbeddingService,
    model: &str,
    query: &str,
) -> bool {
    let Some((key, text)) = relevance.query_to_embed(query).await else {
        return true;
    };
    let Some(vector) = in_time(service.embed_query(&text)).await else {
        return false;
    };
    relevance
        .cache_query(&model_at(service), model, key, vector)
        .await
}

async fn in_time<T>(embed: impl Future<Output = Result<T, EmbedError>>) -> Option<T> {
    tokio::time::timeout(EMBED_NOW_TIMEOUT, embed)
        .await
        .map_err(|_| "no answer in time".to_owned())
        .and_then(|answer| answer.map_err(|error| error.to_string()))
        .inspect_err(|error| {
            tracing::warn!(%error, "prompt not embedded; matching lessons by words");
        })
        .ok()
}

async fn load_changed_vectors(
    relevance: &LessonRelevance,
    persist: &PersistHandle,
    model_name: &str,
    eligible: HashSet<i64>,
) -> Result<Option<(VectorsKey, HashMap<i64, Vec<f32>>)>, PersistError> {
    let fingerprint = persist
        .lessons()
        .injectable_lesson_vectors_fingerprint()
        .await?;
    let key = VectorsKey {
        model_name: model_name.to_owned(),
        fingerprint,
        eligible,
    };
    if relevance.holds_vectors(&key).await {
        return Ok(None);
    }
    let documents = persist
        .lessons()
        .injectable_lesson_vectors(model_name)
        .await?
        .into_iter()
        .filter(|(id, _)| key.eligible.contains(id))
        .collect();
    Ok(Some((key, documents)))
}

async fn embed_pending_queries(
    relevance: &LessonRelevance,
    service: &EmbeddingService,
    model: &str,
    pending: Vec<(String, String, String)>,
) {
    for (_, key, query) in pending {
        match service.embed_query(&query).await {
            Ok(vector) => {
                let current = model_at(service);
                if !relevance.cache_query(&current, model, key, vector).await {
                    return;
                }
            }
            Err(error) => {
                tracing::warn!(%error, "lesson query embedding failed; lexical ranking remains available")
            }
        }
    }
}
