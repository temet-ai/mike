use std::collections::BTreeSet;
use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use serde_json::json;

use super::author::{Authorship, Proof};
use super::author_features;
use super::author_jev::{
    self, CONSUMER, Facts, POINT, QUESTION_SET, UNKNOWN, WHO, change_key, key,
};
use super::author_whole::Wrote;
use super::naming::{AuthorFacts, Look};
use crate::change_record::ShellRun;
use crate::llm::decisions::learning::{
    self, ExampleKey, NewExample, Synced, made_from, origin_there,
};
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const SHELL_TEXT: &str = "shell_text";
pub const OTHERS_DID_NOT: &str = "others_did_not";
const SHELL_TEXT_VERSION: i32 = 2;
const OTHERS_VERSION: i32 = 1;
const ASKED_AFTER_SECONDS: i64 = 30;
pub const ONE_EDIT_IN: i64 = 8;

struct Shown {
    source: (&'static str, i32),
    item_key: String,
    target: String,
    author: i64,
    tool_use_id: i64,
}

fn seen_in(facts: &AuthorFacts) -> Facts<'_> {
    Facts {
        path: &facts.path,
        calls: &facts.calls,
        runs: &facts.runs,
        after: None,
        changed: facts.changed,
    }
}

pub fn as_known_when_asked(facts: &AuthorFacts) -> AuthorFacts {
    let asked_at = facts.changed.to + Duration::seconds(ASKED_AFTER_SECONDS);
    let known = |ended: Option<DateTime<Utc>>| ended.filter(|at| *at <= asked_at);
    let mut facts = facts.clone();
    for call in &mut facts.calls {
        call.ran_to = known(call.ran_to);
    }
    let runs = facts.runs.iter().map(|run| ShellRun {
        finished: known(run.finished),
        ..run.clone()
    });
    facts.runs = Arc::new(runs.collect());
    facts
}

fn at_work(facts: &AuthorFacts) -> Vec<i64> {
    let everybody: BTreeSet<i64> = facts
        .runs
        .iter()
        .map(|run| run.session_id)
        .chain(facts.calls.iter().map(|call| call.session_id))
        .collect();
    let everybody: Vec<i64> = everybody.into_iter().collect();
    author_jev::overlapping(&everybody, &seen_in(facts))
}

fn asked(candidates: &[i64], facts: &AuthorFacts, shown: Shown) -> Option<NewExample> {
    let seen = seen_in(facts);
    if candidates.is_empty() || !author_jev::has_evidence(candidates, &seen) {
        return None;
    }
    let numbers = author_features::learning(candidates, &seen);
    let tool_uses: BTreeSet<i64> = author_jev::tool_uses_shown(candidates, &seen)
        .into_keys()
        .chain([shown.tool_use_id])
        .collect();
    let sessions: BTreeSet<i64> = candidates.iter().copied().chain([shown.author]).collect();
    let origins = sessions
        .iter()
        .map(|one| origin_there("session", one))
        .chain(tool_uses.iter().map(|one| origin_there("tool_use", one)));
    let (source, source_version) = shown.source;
    Some(NewExample {
        point: POINT.to_owned(),
        variant: QUESTION_SET.to_owned(),
        axis: WHO.to_owned(),
        item_key: shown.item_key,
        group_key: format!("session:{}", shown.author),
        session_id: Some(shown.author),
        decided_at: facts.changed.to,
        available_at: facts.changed.to,
        features: numbers[WHO].clone(),
        target: shown.target,
        incumbent: None,
        ask: Some(made_from(
            json!({
                "state": author_jev::state(candidates, &seen),
                "questions": author_jev::questions(candidates, &seen),
            }),
            origins,
        )),
        writer: "session".to_owned(),
        source: source.to_owned(),
        source_version,
        source_key: format!("tool_use:{}", shown.tool_use_id),
    })
}

pub fn example(change: i64, who: &Authorship, facts: &AuthorFacts) -> Option<NewExample> {
    let Authorship::Proven {
        session,
        tool_use_id,
        by: Proof::WholeText,
    } = who
    else {
        return None;
    };
    let candidates = at_work(facts);
    if candidates.len() < 2 || !candidates.contains(session) {
        return None;
    }
    let shown = Shown {
        source: (SHELL_TEXT, SHELL_TEXT_VERSION),
        item_key: change_key(change),
        target: key(*session),
        author: *session,
        tool_use_id: *tool_use_id,
    };
    asked(&candidates, facts, shown)
}

pub fn without_author_key(change: i64) -> String {
    format!("{}/without_author", change_key(change))
}

pub fn without_its_author(
    change: i64,
    (author, tool_use_id): (i64, i64),
    facts: &AuthorFacts,
) -> Option<NewExample> {
    let others: Vec<i64> = at_work(facts)
        .into_iter()
        .filter(|session| *session != author)
        .collect();
    let shown = Shown {
        source: (OTHERS_DID_NOT, OTHERS_VERSION),
        item_key: without_author_key(change),
        target: UNKNOWN.to_owned(),
        author,
        tool_use_id,
    };
    asked(&others, facts, shown)
}

pub fn is_drawn(change: i64) -> bool {
    change % ONE_EDIT_IN == 0
}

pub fn shown_by(change: i64, look: &Look, wrote: Option<Wrote>) -> Option<NewExample> {
    let facts = look.proven.as_ref().map(as_known_when_asked)?;
    let wrote = wrote.filter(|wrote| look.who.session() == Some(wrote.session))?;
    match &look.who {
        Authorship::Edit { .. } if is_drawn(change) => {
            without_its_author(change, (wrote.session, wrote.tool_use_id), &facts)
        }
        who => example(change, who, &facts),
    }
}

async fn keep(persist: &PersistHandle, examples: Vec<NewExample>) -> Result<Synced, PersistError> {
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

#[derive(Debug, Default)]
pub struct Reread {
    pub found: Vec<NewExample>,
    pub refuted: Vec<ExampleKey>,
}

impl Reread {
    pub fn add(&mut self, found: Option<NewExample>, refuted: Vec<ExampleKey>) {
        self.found.extend(found);
        self.refuted.extend(refuted);
    }

    pub async fn store(self, persist: &PersistHandle) -> Result<usize, PersistError> {
        let kept = self.found.len();
        keep(persist, self.found).await?;
        if !self.refuted.is_empty() {
            let withdrawn = learning::withdraw_examples(persist, &self.refuted).await?;
            tracing::info!(
                withdrawn,
                "change record: labels that a second look refuted were withdrawn"
            );
        }
        Ok(kept)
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
