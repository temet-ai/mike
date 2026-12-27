use chrono::{DateTime, Utc};
use sqlx::PgPool;

use super::{Basis, Observation, Outcome};
use crate::lesson_delivery::recipient;

const EVIDENCE: &str = concat!(
    include_str!("eligible.sql"),
    ",\n",
    include_str!("events.sql"),
    ",\n",
    include_str!("evidence.sql")
);

#[derive(Debug, Clone, sqlx::FromRow)]
struct Event {
    lesson_id: i64,
    project_id: i64,
    revision: i32,
    text: String,
    kind: String,
    source: String,
    audience: Option<String>,
    audience_role: Option<String>,
    model: String,
    cohort: String,
    family: String,
    at: DateTime<Utc>,
    basis: String,
    outcome: String,
}

fn unknown(column: &str, value: &str) -> sqlx::Error {
    sqlx::Error::Decode(format!("model need evidence has the {column} {value:?}").into())
}

fn basis(value: &str) -> Result<Basis, sqlx::Error> {
    match value {
        "withheld" => Ok(Basis::Withheld),
        "sent" => Ok(Basis::Sent),
        "checked" => Ok(Basis::Checked),
        "checked_absent" => Ok(Basis::CheckedAbsent),
        "checked_given" => Ok(Basis::CheckedGiven),
        "other_given" => Ok(Basis::OtherGiven),
        "other_absent" => Ok(Basis::OtherAbsent),
        "earlier" => Ok(Basis::Earlier),
        "supplied" => Ok(Basis::Supplied),
        _ => Err(unknown("basis", value)),
    }
}

fn outcome(value: &str) -> Result<Outcome, sqlx::Error> {
    match value {
        "did" => Ok(Outcome::Did),
        "missed" => Ok(Outcome::Missed),
        "did_then_corrected" => Ok(Outcome::DidThenCorrected),
        "missed_then_corrected" => Ok(Outcome::MissedThenCorrected),
        _ => Err(unknown("outcome", value)),
    }
}

impl Event {
    fn observation(self) -> Result<Option<Observation>, sqlx::Error> {
        let (basis, outcome) = (basis(&self.basis)?, outcome(&self.outcome)?);
        Ok(recipient::exact(&self.model).map(|model| Observation {
            lesson_id: self.lesson_id,
            project_id: self.project_id,
            revision: self.revision,
            text: self.text,
            kind: self.kind,
            source: self.source,
            audience: self.audience,
            audience_role: self.audience_role,
            model,
            cohort: self.cohort,
            family: self.family,
            at: self.at,
            basis,
            outcome,
        }))
    }
}

pub(super) async fn read(
    pool: &PgPool,
    until: DateTime<Utc>,
) -> Result<Vec<Observation>, sqlx::Error> {
    let events: Vec<Event> = crate::metrics::time_db("model_need_evidence", async move {
        let observed = serde_json::Value::Array(super::roles::observed(pool, until).await?);
        sqlx::query_as(EVIDENCE)
            .bind(until)
            .bind(observed)
            .fetch_all(pool)
            .await
    })
    .await?;
    events
        .into_iter()
        .filter_map(|event| event.observation().transpose())
        .collect()
}

#[cfg(test)]
#[path = "evidence_tests.rs"]
mod tests;
