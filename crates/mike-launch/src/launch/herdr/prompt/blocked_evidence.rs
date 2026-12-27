use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};

use super::blocked_features::numbers;
use super::blocked_jev::{POINT, QUESTION_SET, WHICH};
use super::blocked_signatures::{self, SIGNATURES};
use crate::llm::decisions;
use crate::llm::decisions::learning::{NewExample, SyncScope, Synced};
use crate::store::persistence::{PersistError, PersistHandle};

pub const LATER_SIGNATURE: &str = "later_signature";
pub const HIDDEN_SIGNATURE: &str = "hidden_signature";
const VERSION: i32 = 1;
const LOOK_BACK_DAYS: i64 = 180;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct OpenScreen {
    pub item_key: String,
    pub group_key: String,
    pub decided_at: DateTime<Utc>,
    pub screen: String,
    pub incumbent: Option<String>,
    pub signature: Option<String>,
}

fn shown_by(open: &OpenScreen) -> Option<(&'static str, &'static str)> {
    let Some(signature) = open.signature.as_deref() else {
        return Some((LATER_SIGNATURE, blocked_signatures::find(&open.screen)?));
    };
    let is_hidden = blocked_signatures::find(&open.screen).is_none();
    let dialog = SIGNATURES
        .iter()
        .find(|(_, dialog)| *dialog == signature)
        .filter(|_| is_hidden)?;
    Some((HIDDEN_SIGNATURE, dialog.1))
}

pub fn example(open: &OpenScreen) -> Option<NewExample> {
    let (source, dialog) = shown_by(open)?;
    Some(NewExample {
        point: POINT.to_owned(),
        variant: QUESTION_SET.to_owned(),
        axis: WHICH.to_owned(),
        item_key: open.item_key.clone(),
        group_key: open.group_key.clone(),
        session_id: None,
        decided_at: open.decided_at,
        available_at: open.decided_at,
        features: numbers(&open.screen),
        target: dialog.to_owned(),
        incumbent: open.incumbent.clone().filter(|_| source == LATER_SIGNATURE),
        ask: None,
        writer: "code".to_owned(),
        source: source.to_owned(),
        source_version: VERSION,
        source_key: open.item_key.clone(),
    })
}

pub async fn sync(persist: &PersistHandle) -> Result<Synced, PersistError> {
    let since = Utc::now() - Duration::days(LOOK_BACK_DAYS);
    let open = crate::metrics::time_db("blocked_dialog_open_screens", async move {
        let rows: Vec<OpenScreen> = sqlx::query_as(include_str!("blocked_evidence.sql"))
            .bind(since)
            .fetch_all(persist.pool())
            .await?;
        Ok::<_, PersistError>(rows)
    })
    .await?;
    let examples: BTreeMap<(String, String), NewExample> = open
        .iter()
        .filter_map(example)
        .map(|one| ((one.source.clone(), one.item_key.clone()), one))
        .collect();
    let mut synced = Synced::default();
    for source in [LATER_SIGNATURE, HIDDEN_SIGNATURE] {
        let scope = SyncScope {
            point: POINT.to_owned(),
            source: source.to_owned(),
            source_version: VERSION,
            since,
        };
        let of_source: Vec<NewExample> = examples
            .values()
            .filter(|one| one.source == source)
            .cloned()
            .collect();
        let store = decisions::store(persist);
        synced = synced.and(store.sync_learning_examples(&scope, &of_source).await?);
    }
    Ok(synced)
}

#[cfg(test)]
#[path = "blocked_evidence_tests.rs"]
mod tests;
