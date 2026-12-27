use std::collections::HashSet;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use super::offers::{self, NOT_SHOWN, UNKNOWN};
use super::{remotes, rules};
use crate::api::handlers::project_merge_suggest::{self, POINT, QUESTION_SET, SAME};
use crate::llm::decisions::learning::{NewExample, SyncScope, Synced, made_from, origin_there};
use crate::state::AppState;
use crate::store::persistence::project_merge_candidates::MergeCandidate;
use crate::store::persistence::web_repo::WebPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub(crate) const SAME_REPOSITORY: &str = "same";
pub(crate) const DIFFERENT: &str = "different";
pub(crate) const UNASKED: &str = "project_decision";
pub(crate) const ON_SUGGESTION: &str = "decision_on_suggestion";
pub(crate) const WEB_APP: &str = "web_app";
pub(crate) const API: &str = "api";
const VERSION: i32 = 1;

#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct Decided {
    pub(crate) id: i64,
    pub(crate) source: Uuid,
    pub(crate) target: Uuid,
    pub(crate) decision: String,
    pub(crate) mikes_answer: String,
    pub(crate) came_through: Option<String>,
    pub(crate) facts: Option<Value>,
    pub(crate) decided_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub(crate) struct PairFacts {
    source: MergeCandidate,
    target: MergeCandidate,
    mikes_answer: String,
}

impl PairFacts {
    pub(crate) async fn read(
        persist: &PersistHandle,
        source_path: &str,
        target: Uuid,
    ) -> Result<Option<Self>, PersistError> {
        let Some((source, target)) = persist.web().merge_pair(source_path, target).await? else {
            return Ok(None);
        };
        let pair_key = rules::pair_key(source.project_uuid, target.project_uuid);
        let mikes_answer = offers::mikes_answer(persist, &pair_key)
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "project_merge: it could not be read whether the pair had been suggested");
                UNKNOWN.to_owned()
            });
        Ok(Some(Self {
            source,
            target,
            mikes_answer,
        }))
    }

    pub(crate) fn is_one_project(&self) -> bool {
        self.source.id == self.target.id
    }

    fn kept(&self) -> Value {
        json!({
            "state": project_merge_suggest::facts(&self.source, &self.target),
            "numbers": rules::numbers(&self.source, &self.target),
            "family": rules::family(&self.source, &self.target),
        })
    }

    pub(crate) async fn keep(
        &self,
        persist: &PersistHandle,
        decision: &str,
        came_through: &str,
    ) -> Result<(), PersistError> {
        sqlx::query(
            "INSERT INTO projects.pair_decisions
                 (source_project_id, target_project_id, decision, mikes_answer, came_through, facts)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(self.source.id)
        .bind(self.target.id)
        .bind(decision)
        .bind(&self.mikes_answer)
        .bind(came_through)
        .bind(self.kept())
        .execute(persist.pool())
        .await?;
        Ok(())
    }
}

pub(crate) fn learn_in_background(state: &AppState, persist: &PersistHandle) {
    let persist = persist.clone();
    state.tracker().spawn(async move {
        if let Err(error) = sync(&persist).await {
            tracing::warn!(%error, "project_merge: a decision about two projects could not be kept as an example");
        }
    });
}

async fn newest(persist: &PersistHandle) -> Result<Vec<Decided>, PersistError> {
    crate::metrics::time_db("project_pair_decisions", async {
        Ok(sqlx::query_as(include_str!("decided.sql"))
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

pub(crate) async fn known_to_differ(
    persist: &PersistHandle,
) -> Result<HashSet<String>, PersistError> {
    let decided = newest(persist).await?;
    Ok(decided
        .iter()
        .filter(|pair| pair.decision == DIFFERENT)
        .map(|pair| rules::pair_key(pair.source, pair.target))
        .collect())
}

pub(crate) fn example(decided: &Decided) -> Option<NewExample> {
    if decided.came_through.as_deref() != Some(WEB_APP) {
        return None;
    }
    let facts = decided.facts.as_ref()?;
    let source = if decided.mikes_answer == NOT_SHOWN {
        UNASKED
    } else {
        ON_SUGGESTION
    };
    Some(NewExample {
        point: POINT.to_owned(),
        variant: QUESTION_SET.to_owned(),
        axis: SAME.to_owned(),
        item_key: rules::pair_key(decided.source, decided.target),
        group_key: facts["family"].as_str()?.to_owned(),
        session_id: None,
        decided_at: decided.decided_at,
        available_at: decided.decided_at,
        features: facts["numbers"].clone(),
        target: (decided.decision == SAME_REPOSITORY).to_string(),
        incumbent: None,
        ask: Some(made_from(
            json!({
                "state": facts["state"],
                "questions": project_merge_suggest::questions(),
            }),
            [decided.source, decided.target].map(|project| origin_there("project", project)),
        )),
        writer: "operator".to_owned(),
        source: source.to_owned(),
        source_version: VERSION,
        source_key: format!("pair_decision:{}", decided.id),
    })
}

pub(crate) async fn sync(persist: &PersistHandle) -> Result<Synced, PersistError> {
    let decided = newest(persist).await?;
    let (asked, unasked): (Vec<_>, Vec<_>) = decided
        .iter()
        .filter_map(example)
        .partition(|example| example.source == ON_SUGGESTION);
    let store = crate::llm::decisions::store(persist);
    let mut synced = Synced::default();
    for (source, examples) in [(ON_SUGGESTION, asked), (UNASKED, unasked)] {
        let scope = SyncScope {
            point: POINT.to_owned(),
            source: source.to_owned(),
            source_version: VERSION,
            since: DateTime::UNIX_EPOCH,
        };
        synced = synced.and(store.sync_learning_examples(&scope, &examples).await?);
    }
    offers::confirm_offered(persist).await?;
    Ok(synced.and(remotes::sync(persist).await?))
}

#[cfg(test)]
#[path = "decided_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "decided_db_tests.rs"]
mod db_tests;
