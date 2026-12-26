use std::collections::BTreeSet;

use serde_json::json;

use super::author::{Authorship, Proof};
use super::author_features;
use super::author_jev::{
    self, CONSUMER, Facts, POINT, QUESTION_SET, UNKNOWN, WHO, change_key, key,
};
use super::naming::{AuthorFacts, Look};
use crate::llm::decisions::learning::{self, NewExample, Synced, made_from, origin_there};
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const SHELL_TEXT: &str = "shell_text";
const VERSION: i32 = 1;

fn asked_about(facts: &AuthorFacts) -> Option<(Vec<i64>, Facts<'_>)> {
    let seen = Facts {
        path: &facts.path,
        calls: &facts.calls,
        runs: &facts.runs,
        after: None,
        changed: facts.changed,
    };
    let everybody: BTreeSet<i64> = facts
        .runs
        .iter()
        .map(|run| run.session_id)
        .chain(facts.calls.iter().map(|call| call.session_id))
        .collect();
    let everybody: Vec<i64> = everybody.into_iter().collect();
    let candidates = author_jev::overlapping(&everybody, &seen);
    let hard = candidates.len() > 1 && author_jev::has_evidence(&candidates, &seen);
    hard.then_some((candidates, seen))
}

pub fn example(change: i64, who: &Authorship, facts: &AuthorFacts) -> Option<NewExample> {
    let Authorship::Proven {
        session,
        tool_use_id,
        by: Proof::CommandText,
    } = who
    else {
        return None;
    };
    let (candidates, seen) = asked_about(facts)?;
    if !candidates.contains(session) {
        return None;
    }
    let numbers = author_features::learning(&candidates, &seen);
    let tool_uses: BTreeSet<i64> = author_jev::tool_uses_shown(&candidates, &seen)
        .into_keys()
        .chain([*tool_use_id])
        .collect();
    let sessions = candidates.iter().map(|one| origin_there("session", one));
    let origins = sessions.chain(tool_uses.iter().map(|one| origin_there("tool_use", one)));
    Some(NewExample {
        point: POINT.to_owned(),
        variant: QUESTION_SET.to_owned(),
        axis: WHO.to_owned(),
        item_key: change_key(change),
        group_key: format!("session:{session}"),
        session_id: Some(*session),
        decided_at: facts.changed.to,
        available_at: facts.changed.to,
        features: numbers[WHO].clone(),
        target: key(*session),
        incumbent: None,
        ask: Some(made_from(
            json!({
                "state": author_jev::state(&candidates, &seen),
                "questions": author_jev::questions(&candidates, &seen),
            }),
            origins,
        )),
        writer: "session".to_owned(),
        source: SHELL_TEXT.to_owned(),
        source_version: VERSION,
        source_key: format!("tool_use:{tool_use_id}"),
    })
}

pub async fn keep(
    persist: &PersistHandle,
    examples: Vec<NewExample>,
) -> Result<Synced, PersistError> {
    if examples.is_empty() {
        return Ok(Synced::default());
    }
    let sessions: Vec<i64> = examples.iter().filter_map(|one| one.session_id).collect();
    let families = persist.fleet().session_families(&sessions).await?;
    let grouped: Vec<NewExample> = examples
        .into_iter()
        .map(|one| NewExample {
            group_key: one
                .session_id
                .and_then(|session| families.get(&session).cloned())
                .unwrap_or(one.group_key),
            ..one
        })
        .collect();
    learning::upsert_examples(persist, &grouped).await
}

pub async fn keep_proof(persist: &PersistHandle, change: i64, look: &Look) {
    let Some(found) = look
        .proven
        .as_ref()
        .and_then(|facts| example(change, &look.who, facts))
    else {
        return;
    };
    if let Err(error) = keep(persist, vec![found]).await {
        tracing::warn!(%error, change, "change record: a proven author could not be kept as an example");
    }
}

pub async fn confirm_named(persist: &PersistHandle) -> Result<u64, PersistError> {
    persist
        .fleet()
        .confirm_named_changes(CONSUMER, UNKNOWN)
        .await
}

#[cfg(test)]
#[path = "author_evidence_tests.rs"]
mod tests;
