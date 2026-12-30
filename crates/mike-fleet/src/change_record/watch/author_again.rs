use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::author::Window;
use super::author_evidence::{OTHERS_DID_NOT, SHELL_TEXT};
use super::author_jev::{self, Facts};
use crate::change_record::ShellRun;
use crate::llm::decisions::learning::training_set::Example;
use crate::llm::decisions::learning::{NewExample, made_from, origin_there};
use crate::store::persistence::change_record::EditCall;
use crate::store::persistence::{PersistError, PersistHandle};

const SHELL: &str = "Bash";

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Call {
    pub example: i64,
    pub path: String,
    pub tool_use_id: i64,
    pub session_id: i64,
    pub tool_name: String,
    pub command: Option<String>,
    pub started: DateTime<Utc>,
}

impl Call {
    fn as_run(&self) -> ShellRun {
        ShellRun {
            session_id: self.session_id,
            tool_use_id: self.tool_use_id,
            started: self.started,
            finished: None,
            names_checkout: false,
            command: self.command.clone(),
            cwd: None,
        }
    }

    fn as_edit(&self) -> EditCall {
        EditCall {
            session_id: self.session_id,
            tool_use_id: self.tool_use_id,
            tool_name: self.tool_name.clone(),
            at: self.started,
            ran_from: self.started,
            ran_to: None,
            failed: None,
            input: None,
        }
    }
}

fn asked(calls: &[&Call]) -> Option<Value> {
    let (runs, edits): (Vec<&Call>, Vec<&Call>) =
        calls.iter().partition(|call| call.tool_name == SHELL);
    let runs: Vec<ShellRun> = runs.into_iter().map(Call::as_run).collect();
    let edits: Vec<EditCall> = edits.into_iter().map(Call::as_edit).collect();
    let started = || calls.iter().map(|call| call.started);
    let seen = Facts {
        path: &calls.first()?.path,
        calls: &edits,
        runs: &runs,
        after: None,
        changed: Window {
            from: started().min()?,
            to: started().max()?,
        },
    };
    let candidates: BTreeSet<i64> = calls.iter().map(|call| call.session_id).collect();
    let candidates: Vec<i64> = candidates.into_iter().collect();
    let rows = calls.iter().flat_map(|call| {
        [
            origin_there("session", call.session_id),
            origin_there("tool_use", call.tool_use_id),
        ]
    });
    Some(made_from(
        json!({
            "state": author_jev::state(&candidates, &seen),
            "questions": author_jev::questions(&candidates, &seen),
        }),
        rows,
    ))
}

fn again(example: &Example, calls: &[Call]) -> Option<NewExample> {
    let proof: i64 = example.source_key.strip_prefix("tool_use:")?.parse().ok()?;
    let author = calls.iter().find(|call| call.tool_use_id == proof)?;
    let is_shown =
        |call: &&Call| example.source != OTHERS_DID_NOT || call.session_id != author.session_id;
    let shown: Vec<&Call> = calls.iter().filter(is_shown).collect();
    Some(example.with_text(asked(&shown)?))
}

pub async fn read_again(
    persist: &PersistHandle,
    wanted: &[Example],
) -> Result<Vec<NewExample>, PersistError> {
    let named = |one: &&Example| [SHELL_TEXT, OTHERS_DID_NOT].contains(&one.source.as_str());
    let of_the_record: Vec<&Example> = wanted.iter().filter(named).collect();
    let ids: Vec<i64> = of_the_record.iter().map(|one| one.id).collect();
    let calls: Vec<Call> = crate::metrics::time_db("change_author_calls_again", async {
        sqlx::query_as(include_str!("author_again.sql"))
            .bind(ids)
            .fetch_all(persist.pool())
            .await
    })
    .await?;
    let mut by_example: BTreeMap<i64, Vec<Call>> = BTreeMap::new();
    for call in calls {
        by_example.entry(call.example).or_default().push(call);
    }
    Ok(of_the_record
        .into_iter()
        .filter_map(|one| again(one, by_example.get(&one.id)?))
        .collect())
}

#[cfg(test)]
#[path = "author_again_tests.rs"]
mod tests;
