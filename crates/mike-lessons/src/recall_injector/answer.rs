use uuid::Uuid;

use super::topic::{self, NearMissContext};
use super::{RecallInjectorConfig, formatter, list_rows, order_by_requested_topics, recall_topics};
use crate::llm::decisions::env::DecisionEnv;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons::LessonRow;

#[derive(Debug, Default)]
pub struct RecallAnswer {
    pub lesson_ids: Vec<i64>,
    pub text: Option<String>,
}

#[derive(Clone)]
pub struct NearMissLearning {
    pub env: DecisionEnv,
    pub session: Option<Uuid>,
}

pub async fn answer_recall(
    persist: &PersistHandle,
    project_id: Option<i64>,
    topics: &[String],
    cfg: &RecallInjectorConfig,
) -> RecallAnswer {
    answer_recall_with(persist, project_id, topics, cfg, None).await
}

pub async fn answer_recall_with(
    persist: &PersistHandle,
    project_id: Option<i64>,
    topics: &[String],
    cfg: &RecallInjectorConfig,
    learning: Option<NearMissLearning>,
) -> RecallAnswer {
    let Some(project_id) = project_id.filter(|_| !topics.is_empty()) else {
        return RecallAnswer::default();
    };
    let read = recall_topics::expand(persist, project_id, topics);
    let per_topic_limit = i64::try_from(cfg.max_lessons_per_topic).unwrap_or(i64::MAX);
    let Some(rows) = list_rows(persist, project_id, &read, per_topic_limit).await else {
        return RecallAnswer::default();
    };
    if let Some(learning) = learning {
        let missing = recall_topics::unasked(persist, project_id, &unmatched(topics, &rows));
        spawn_learning(persist.clone(), project_id, missing, learning);
    }
    let rows = order_by_requested_topics(&read, rows);
    match formatter::format_recall_reminder(&read, &rows) {
        Some(text) => RecallAnswer {
            lesson_ids: rows.iter().map(|row| row.id).collect(),
            text: Some(text),
        },
        None => RecallAnswer::default(),
    }
}

fn unmatched(typed: &[String], rows: &[LessonRow]) -> Vec<String> {
    typed
        .iter()
        .filter(|topic| {
            !rows
                .iter()
                .any(|r| r.topic.as_deref() == Some(topic.as_str()))
        })
        .cloned()
        .collect()
}

fn spawn_learning(
    persist: PersistHandle,
    project_id: i64,
    mut missing: Vec<String>,
    learning: NearMissLearning,
) {
    missing.truncate(topic::MAX_TYPED);
    if missing.is_empty() {
        return;
    }
    recall_topics::mark_asked(&persist, project_id, &missing);
    tokio::spawn(async move {
        learn(&persist, project_id, &missing, &learning).await;
    });
}

async fn learn(
    persist: &PersistHandle,
    project_id: i64,
    missing: &[String],
    learning: &NearMissLearning,
) {
    let session_id = match learning.session {
        Some(uuid) => persist.session_row_id(uuid).await.ok().flatten(),
        None => None,
    };
    let text = missing.join(", ");
    let mappings = topic::map_near_misses(
        Some(&learning.env),
        persist,
        project_id,
        missing,
        NearMissContext {
            text: &text,
            request_id: None,
            session_id,
        },
    )
    .await;
    for mapping in mappings {
        recall_topics::remember(persist, project_id, &mapping.typed, &mapping.mapped);
    }
}

#[cfg(test)]
#[path = "answer_tests.rs"]
mod tests;
