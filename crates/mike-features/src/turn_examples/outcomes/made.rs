use std::collections::HashMap;

use super::git::made_the_move_it_shows;
use super::printed::shows_a_run;
use crate::dossier::turn_receipts::codex::commands_in;
use crate::dossier::turn_receipts::effect::ShipKind;
use crate::dossier::turn_receipts::{Call, CallResult, GitEvent};
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Made {
    pub calls: Vec<Call>,
    pub of_agents: usize,
    pub printed_by: Option<i64>,
    pub likely_moved_by: Option<i64>,
    pub has_a_doubtful_move: bool,
}

#[derive(Debug, sqlx::FromRow)]
struct Row {
    turn_id: i64,
    use_id: i64,
    tool_name: String,
    file_path: Option<String>,
    command: Option<String>,
    script: Option<String>,
    by_an_agent: bool,
    is_alone: bool,
    is_error: Option<bool>,
    result_text: Option<String>,
    took_ms: Option<i64>,
    commit_events: Vec<i64>,
    push_events: Vec<i64>,
    unnamed_commits: Vec<i64>,
    unnamed_pushes: Vec<i64>,
    likely_moved_a_ref: bool,
    has_a_doubtful_move: bool,
}

fn moves(ids: Vec<i64>, kind: ShipKind) -> impl Iterator<Item = GitEvent> {
    ids.into_iter().map(move |id| GitEvent { id, kind })
}

fn add_unnamed(call: &mut Call, ids: Vec<i64>, kind: ShipKind) -> bool {
    let is_proven = !ids.is_empty() && made_the_move_it_shows(call, kind);
    let is_in_doubt = !ids.is_empty() && !is_proven;
    if is_proven {
        call.git_events.extend(moves(ids, kind));
    }
    is_in_doubt
}

impl Row {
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
            git_events: moves(self.commit_events, ShipKind::Commit)
                .chain(moves(self.push_events, ShipKind::Push))
                .collect(),
        }
    }
}

impl Made {
    fn add(&mut self, mut row: Row) {
        self.of_agents += usize::from(row.by_an_agent);
        self.has_a_doubtful_move |= row.has_a_doubtful_move;
        if row.likely_moved_a_ref {
            self.likely_moved_by.get_or_insert(row.use_id);
        }
        let took_ms = row.took_ms.filter(|_| row.is_alone);
        let commits = std::mem::take(&mut row.unnamed_commits);
        let pushes = std::mem::take(&mut row.unnamed_pushes);
        let mut call = row.call();
        self.has_a_doubtful_move |= add_unnamed(&mut call, commits, ShipKind::Commit);
        self.has_a_doubtful_move |= add_unnamed(&mut call, pushes, ShipKind::Push);
        if took_ms.is_some_and(|took_ms| shows_a_run(&call, took_ms)) {
            self.printed_by.get_or_insert(call.use_id);
        }
        self.calls.push(call);
    }
}

pub async fn made_in(
    persist: &PersistHandle,
    turns: &[i64],
) -> Result<HashMap<i64, Made>, PersistError> {
    if turns.is_empty() {
        return Ok(HashMap::new());
    }
    crate::metrics::time_db("turn_outcome_calls", async move {
        let rows: Vec<Row> = sqlx::query_as(include_str!("calls.sql"))
            .bind(turns)
            .fetch_all(persist.pool())
            .await?;
        let mut made: HashMap<i64, Made> = HashMap::new();
        for row in rows {
            made.entry(row.turn_id).or_default().add(row);
        }
        Ok(made)
    })
    .await
}

#[cfg(test)]
#[path = "made_tests.rs"]
mod tests;
