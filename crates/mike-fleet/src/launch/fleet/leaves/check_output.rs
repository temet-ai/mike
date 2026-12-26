use chrono::{Duration, Utc};
use serde_json::Value;

use super::judge::CitedReceipt;
use crate::launch::fleet::background_result::launched_in_background;
use crate::launch::fleet::check_run::base_run;
use crate::launch::fleet::report::Exercised;
use crate::llm::decisions::text::tail_chars;
use crate::store::persistence::fleet::{TreeCheckRow, TreeResultRow};
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const OUTPUT_CHARS: usize = 2_000;
const LOOK_BACK_HOURS: i64 = 24;
const MAX_CITED: usize = 4;
const PRINTED_NOTHING: &str = "(Bash completed with no output)";

pub fn result_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|b| match b {
                Value::String(text) => Some(text.as_str()),
                other => other.get("text").and_then(Value::as_str),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

pub fn excerpt(content: &Value) -> String {
    tail_chars(result_text(content).trim(), OUTPUT_CHARS).to_owned()
}

pub fn cited_receipt_ids(text: &str) -> Vec<i64> {
    let lower = text.to_ascii_lowercase();
    let mut ids = Vec::new();
    let mut rest = lower.as_str();
    while let Some(at) = rest.find("receipt") {
        rest = &rest[at + "receipt".len()..];
        let digits: String = rest
            .trim_start_matches(|c: char| c == 's' || c == '#' || c == ':' || c.is_whitespace())
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if let Ok(id) = digits.parse::<i64>()
            && !ids.contains(&id)
        {
            ids.push(id);
        }
    }
    ids
}

pub fn cited_receipt(row: &TreeCheckRow) -> CitedReceipt {
    CitedReceipt {
        receipt: row.id,
        command: row.command.clone(),
        exit_code: row.exit_code,
        output_tail: tail_chars(row.output.trim(), OUTPUT_CHARS).to_owned(),
    }
}

pub async fn cited_receipts(persist: &PersistHandle, run: &str, cited: &str) -> Vec<CitedReceipt> {
    let mut out = Vec::new();
    for id in cited_receipt_ids(cited).into_iter().take(MAX_CITED) {
        match persist.fleet().tree_check(id).await {
            Ok(Some(row)) if base_run(&row.run_id) == run => out.push(cited_receipt(&row)),
            Ok(_) => {}
            Err(err) => {
                tracing::warn!(%run, id, error = %err, "leaf judge: could not read a cited receipt");
            }
        }
    }
    out
}

pub(super) fn cited_text(output_ref: &str, unestablished: &[String]) -> String {
    format!("{output_ref} {}", unestablished.join(" "))
}

async fn newest_run(
    persist: &PersistHandle,
    run: &str,
    command: &str,
) -> Result<Option<TreeResultRow>, PersistError> {
    let command = command.trim();
    if command.is_empty() {
        return Ok(None);
    }
    let since = Utc::now() - Duration::hours(LOOK_BACK_HOURS);
    let rows = persist
        .fleet()
        .tree_results(run, Some(command), since, 1)
        .await
        .inspect_err(|err| {
            tracing::warn!(%run, error = %err, "fleet report: could not read the exercised command's output");
        })?;
    Ok(rows.into_iter().next())
}

pub async fn exercised_output(persist: &PersistHandle, run: &str, command: &str) -> String {
    newest_run(persist, run, command)
        .await
        .ok()
        .flatten()
        .and_then(|row| row.content)
        .as_ref()
        .map(excerpt)
        .unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoOutput {
    NeverRun,
    Background,
    PrintedNothing,
    Unread,
}

impl NoOutput {
    pub fn why(self) -> String {
        match self {
            Self::NeverRun => {
                format!("no seat of this run ran it in Bash in the last {LOOK_BACK_HOURS} hours")
            }
            Self::Background => {
                "its newest run went to the background, so only its launch message is recorded"
                    .to_owned()
            }
            Self::PrintedNothing => "its newest run printed nothing".to_owned(),
            Self::Unread => "the recorded commands could not be read".to_owned(),
        }
    }
}

fn without_output(newest: Option<&TreeResultRow>) -> Option<NoOutput> {
    let Some(row) = newest else {
        return Some(NoOutput::NeverRun);
    };
    let text = excerpt(row.content.as_ref()?);
    if launched_in_background(row) {
        return Some(NoOutput::Background);
    }
    (text.is_empty() || text == PRINTED_NOTHING).then_some(NoOutput::PrintedNothing)
}

pub(crate) async fn no_output(
    persist: &PersistHandle,
    run: &str,
    exercised: &Exercised,
    unestablished: &[String],
) -> Option<NoOutput> {
    let command = exercised.command.trim();
    let missing = match newest_run(persist, run, command).await {
        Ok(newest) => without_output(newest.as_ref())?,
        Err(_) => NoOutput::Unread,
    };
    let cited = cited_text(&exercised.output_ref, unestablished);
    let in_a_receipt = cited_receipts(persist, run, &cited)
        .await
        .iter()
        .any(|receipt| receipt.exit_code.is_some() && receipt.command.contains(command));
    (!in_a_receipt).then_some(missing)
}

#[cfg(test)]
#[path = "check_output_tests.rs"]
mod check_output_tests;
