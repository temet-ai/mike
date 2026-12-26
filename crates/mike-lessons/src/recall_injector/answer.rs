use uuid::Uuid;

use super::topic::{self, NearMissContext};
use super::unknown_topic::{Untold, has_rows, without_rows};
use super::{
    RecallInjectorConfig, formatter, list_rows, order_by_requested_topics, recall_topics, retry,
};
use crate::llm::decisions::env::DecisionEnv;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons::LessonRow;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

#[derive(Debug, Default)]
pub struct RecallAnswer {
    pub lesson_ids: Vec<i64>,
    pub text: Option<String>,
}

#[derive(Default)]
pub struct Recalled {
    pub unknown: Vec<String>,
    topics: Vec<String>,
    rows: Vec<LessonRow>,
}

impl Recalled {
    pub fn answer(&self, untold: &Untold) -> RecallAnswer {
        RecallAnswer {
            lesson_ids: self.rows.iter().map(|row| row.id).collect(),
            text: untold.before(formatter::format_recall_reminder(&self.topics, &self.rows)),
        }
    }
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
    recall(persist, project_id, topics, cfg, None)
        .await
        .answer(&Untold::default())
}

pub async fn recall(
    persist: &PersistHandle,
    project_id: Option<i64>,
    topics: &[String],
    cfg: &RecallInjectorConfig,
    learning: Option<NearMissLearning>,
) -> Recalled {
    let Some(project_id) = project_id.filter(|_| !topics.is_empty()) else {
        return Recalled::default();
    };
    let read = recall_topics::expand(persist, project_id, topics);
    let per_topic_limit = i64::try_from(cfg.max_lessons_per_topic).unwrap_or(i64::MAX);
    let Some(rows) = list_rows(persist, project_id, &read, per_topic_limit).await else {
        return Recalled::default();
    };
    let mut missing = without_rows(topics, &rows);
    let unasked = recall_topics::unasked(persist, project_id, &missing);
    missing.retain(|typed| {
        !recall_topics::mapped(persist, project_id, typed)
            .is_some_and(|mapped| has_rows(&mapped, &rows))
    });
    if let Some(learning) = learning {
        if let Some(session) = learning
            .session
            .filter(|_| missing.is_empty() && !rows.is_empty())
        {
            retry::keep(persist, project_id, &session.to_string(), topics);
        }
        spawn_learning(persist.clone(), project_id, unasked, learning);
    }
    Recalled {
        unknown: missing,
        rows: order_by_requested_topics(&read, rows),
        topics: read,
    }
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
    let text = match session_id {
        Some(id) => persist
            .lessons()
            .latest_prompt(id)
            .await
            .ok()
            .flatten()
            .unwrap_or_default(),
        None => String::new(),
    };
    let mappings = topic::map_near_misses(
        Some(&learning.env),
        persist,
        project_id,
        missing,
        NearMissContext {
            text: &text,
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
