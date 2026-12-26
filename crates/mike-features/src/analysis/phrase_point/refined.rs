use chrono::{DateTime, Utc};
use serde::Serialize;

use super::state::place;
use crate::point_evidence::place::Place;
use crate::store::models::Diagnostic;
use crate::store::persistence::phrase_decisions::FindingInForce;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SettledBy {
    PlaceRule,
    Answer,
    NoAnswer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settled {
    pub excuse: bool,
    pub by: SettledBy,
    pub place: Place,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refined {
    pub findings: Vec<Settled>,
    pub record_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DecidedFinding {
    pub category: &'static str,
    pub analyzer: String,
    pub matched_text: String,
    pub match_start: i64,
    pub match_end: i64,
    pub advice: String,
    pub kept: bool,
    pub decided_by: SettledBy,
    pub written_as: &'static str,
    pub other_hits: usize,
    pub found_at: DateTime<Utc>,
}

impl Refined {
    pub fn by_place(text: &str, found: &[Diagnostic]) -> Self {
        let findings = found
            .iter()
            .map(|finding| {
                let place = place(text, finding);
                let own_words = place.is_the_authors_own_words();
                Settled {
                    excuse: own_words,
                    by: if own_words {
                        SettledBy::NoAnswer
                    } else {
                        SettledBy::PlaceRule
                    },
                    place,
                }
            })
            .collect();
        Self {
            findings,
            record_id: None,
        }
    }

    pub fn open(&self) -> Vec<usize> {
        (0..self.findings.len())
            .filter(|i| self.findings[*i].by == SettledBy::NoAnswer)
            .collect()
    }

    pub fn answered(mut self, open: &[usize], excuses: &[bool]) -> Self {
        for (at, excuse) in open.iter().zip(excuses) {
            if let Some(finding) = self.findings.get_mut(*at) {
                finding.excuse = *excuse;
                finding.by = SettledBy::Answer;
            }
        }
        self
    }

    pub fn as_stored(mut self, found: &[Diagnostic], in_force: &[FindingInForce]) -> Self {
        for (finding, settled) in found.iter().zip(&mut self.findings) {
            let same = |stored: &&FindingInForce| {
                stored.category == finding.category.as_str()
                    && usize::try_from(stored.match_start) == Ok(finding.match_range.0)
            };
            if let Some(stored) = in_force.iter().find(same) {
                settled.excuse = stored.kept;
            }
        }
        self
    }

    #[cfg(test)]
    pub(super) fn drops_any(&self) -> bool {
        self.findings.iter().any(|finding| !finding.excuse)
    }

    pub fn kept<T>(&self, items: Vec<T>) -> Vec<T> {
        items
            .into_iter()
            .enumerate()
            .filter(|(i, _)| self.findings.get(*i).is_none_or(|f| f.excuse))
            .map(|(_, item)| item)
            .collect()
    }

    pub fn rows(&self, found: &[Diagnostic]) -> Vec<DecidedFinding> {
        let at = |offset: usize| i64::try_from(offset).unwrap_or(i64::MAX);
        found
            .iter()
            .zip(&self.findings)
            .map(|(finding, settled)| DecidedFinding {
                category: finding.category.as_str(),
                analyzer: finding.analyzer.clone(),
                matched_text: finding.matched_text.clone(),
                match_start: at(finding.match_range.0),
                match_end: at(finding.match_range.1),
                advice: finding.advice.clone(),
                kept: settled.excuse,
                decided_by: settled.by,
                written_as: settled.place.code_name(),
                other_hits: finding.other_hits,
                found_at: finding.created_at,
            })
            .collect()
    }
}
