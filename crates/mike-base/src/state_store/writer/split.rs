use futures::future::BoxFuture;

use super::StateSink;
use crate::state_store::queue::Pending;
use crate::state_store::rows::{RowKey, RowValue, Table};
use crate::store::persistence::PersistError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    Transient(String),
    Refused(String),
}

#[derive(Default)]
pub(crate) struct Outcome {
    pub transient: Vec<(RowKey, Pending, String)>,
    pub refused: Vec<(RowKey, Pending, String)>,
}

pub fn classify(error: &PersistError) -> Failure {
    let source = match error {
        PersistError::Database(e) | PersistError::Connect { source: e, .. } => e,
        other => return Failure::Refused(other.to_string()),
    };
    match source {
        sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed | sqlx::Error::Io(_) => {
            Failure::Transient(source.to_string())
        }
        sqlx::Error::Database(db) => {
            let code = db.code().unwrap_or_default().into_owned();
            let named = format!("{code}: {}", db.message());
            let transient = ["08", "40", "53", "57"]
                .iter()
                .any(|class| code.starts_with(class))
                || code == "55P03";
            if transient {
                Failure::Transient(named)
            } else {
                Failure::Refused(named)
            }
        }
        other => Failure::Refused(other.to_string()),
    }
}

pub(crate) fn write_halving<'a>(
    sink: &'a dyn StateSink,
    table: Table,
    rows: &'a [(RowKey, Pending)],
) -> BoxFuture<'a, Outcome> {
    Box::pin(async move {
        let mut outcome = Outcome::default();
        if rows.is_empty() {
            return outcome;
        }
        let values: Vec<(RowKey, RowValue)> = rows
            .iter()
            .map(|(key, pending)| (key.clone(), pending.value.clone()))
            .collect();
        let error = match sink.write(table, &values).await {
            Ok(()) => return outcome,
            Err(error) => error,
        };
        match classify(&error) {
            Failure::Transient(reason) => outcome.transient.extend(owned(rows, &reason)),
            Failure::Refused(reason) if rows.len() == 1 => {
                outcome.refused.extend(owned(rows, &reason))
            }
            Failure::Refused(_) => {
                let (left, right) = rows.split_at(rows.len() / 2);
                for half in [left, right] {
                    let part = write_halving(sink, table, half).await;
                    outcome.transient.extend(part.transient);
                    outcome.refused.extend(part.refused);
                }
            }
        }
        outcome
    })
}

fn owned<'a>(
    rows: &'a [(RowKey, Pending)],
    reason: &'a str,
) -> impl Iterator<Item = (RowKey, Pending, String)> + 'a {
    rows.iter()
        .map(move |(key, pending)| (key.clone(), pending.clone(), reason.to_owned()))
}
