use std::collections::HashMap;

use super::PersistError;
use crate::analysis::exchange::Exchange;
use crate::dossier::turn_receipts::codex::commands_in;
use crate::dossier::turn_receipts::effect::ShipKind;
use crate::dossier::turn_receipts::{Call, CallResult, GitEvent};

#[derive(Debug, sqlx::FromRow)]
struct CallRow {
    turn_id: i64,
    use_id: i64,
    tool_name: String,
    file_path: Option<String>,
    command: Option<String>,
    script: Option<String>,
    is_error: Option<bool>,
    result_text: Option<String>,
    commit_events: Vec<i64>,
}

impl CallRow {
    fn call(self) -> Call {
        let of_a_script = self.script.as_deref().and_then(commands_in);
        Call {
            hides_its_exit_code: self.command.is_none() && of_a_script.is_some(),
            use_id: self.use_id,
            tool_name: self.tool_name,
            file_path: self.file_path,
            command: self.command.or(of_a_script),
            result: self.is_error.map(|is_error| CallResult {
                text: self.result_text.unwrap_or_default(),
                is_error,
            }),
            git_events: self
                .commit_events
                .into_iter()
                .map(|id| GitEvent {
                    id,
                    kind: ShipKind::Commit,
                })
                .collect(),
        }
    }
}

impl crate::store::persistence::dossier_repo::DossierDb<'_> {
    pub async fn turn_calls(
        self,
        turn_ids: &[i64],
    ) -> Result<HashMap<i64, Vec<Call>>, PersistError> {
        if turn_ids.is_empty() {
            return Ok(HashMap::new());
        }
        crate::metrics::time_db("turn_calls", async move {
            let rows: Vec<CallRow> = sqlx::query_as(include_str!("calls.sql"))
                .bind(turn_ids)
                .fetch_all(&self.pool)
                .await?;
            let mut calls: HashMap<i64, Vec<Call>> = HashMap::new();
            for row in rows {
                calls.entry(row.turn_id).or_default().push(row.call());
            }
            Ok(calls)
        })
        .await
    }

    pub async fn exchanges(
        self,
        turns_and_messages: &[(i64, Option<i64>)],
    ) -> Result<HashMap<i64, Exchange>, PersistError> {
        if turns_and_messages.is_empty() {
            return Ok(HashMap::new());
        }
        let (turns, messages): (Vec<i64>, Vec<Option<i64>>) =
            turns_and_messages.iter().copied().unzip();
        crate::metrics::time_db("turn_exchanges", async move {
            let rows: Vec<Exchange> = sqlx::query_as(include_str!("exchange.sql"))
                .bind(&turns)
                .bind(&messages)
                .fetch_all(&self.pool)
                .await?;
            Ok(rows.into_iter().map(|row| (row.turn_id, row)).collect())
        })
        .await
    }
}

#[cfg(test)]
mod tests;
