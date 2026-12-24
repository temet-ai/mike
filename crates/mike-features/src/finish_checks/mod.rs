mod part;
pub mod report;
#[cfg(test)]
mod tests;

pub use part::part;

use chrono::{DateTime, Duration, Utc};

use crate::store::persistence::dossier_repo::DossierPersist as _;
use crate::store::persistence::finish_checks::Opening;
use crate::store::persistence::{PersistError, PersistHandle};

pub const LEAD: &str = "Check your work before you stop. This is what you were asked since the last check, word for word, oldest first:";
pub const CLOSE: &str = "Take each one in turn.";

const BUILDER_READS: Duration = Duration::days(2);

const NOTHING_MISSING: [&str; 4] = [
    "nothing was missing",
    "nothing is missing",
    "nothing's missing",
    "nothing missing",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinishCheck {
    Nothing,
    Found,
}

impl FinishCheck {
    pub fn code(self) -> &'static str {
        match self {
            Self::Nothing => "nothing",
            Self::Found => "found",
        }
    }

    pub fn of_turn(opening: &str, answer: Option<&str>) -> Option<Self> {
        asks(opening)?;
        let first_line = answer?.trim_start().lines().next()?.to_lowercase();
        let clean = NOTHING_MISSING
            .iter()
            .any(|words| first_line.contains(words));
        Some(if clean { Self::Nothing } else { Self::Found })
    }
}

pub fn asks(opening: &str) -> Option<&str> {
    let list = opening
        .match_indices(LEAD)
        .map(|(at, lead)| &opening[at + lead.len()..])
        .find(|rest| opens_a_list(rest))?;
    let end = list.rfind(CLOSE).unwrap_or(list.len());
    Some(list[..end].trim())
}

fn opens_a_list(rest: &str) -> bool {
    rest.trim_start_matches([' ', '\t'])
        .starts_with(|c: char| c == '\n' || c == '\r' || c.is_ascii_digit())
}

pub fn closed_lately(now: DateTime<Utc>) -> DateTime<Utc> {
    now - BUILDER_READS
}

fn unrecorded(openings: &[Opening]) -> Vec<(i64, &'static str)> {
    openings
        .iter()
        .filter_map(|turn| {
            let code = FinishCheck::of_turn(&turn.opening, turn.answer.as_deref())?.code();
            (turn.recorded.as_deref() != Some(code)).then_some((turn.turn_id, code))
        })
        .collect()
}

pub async fn record(
    persist: &PersistHandle,
    session_ids: &[i64],
    closed_since: DateTime<Utc>,
    execute: bool,
) -> Result<u64, PersistError> {
    let openings = persist
        .dossier()
        .finish_check_openings(session_ids, closed_since, LEAD)
        .await?;
    let rows = unrecorded(&openings);
    if execute {
        persist.dossier().write_finish_checks(&rows).await
    } else {
        Ok(rows.len() as u64)
    }
}
