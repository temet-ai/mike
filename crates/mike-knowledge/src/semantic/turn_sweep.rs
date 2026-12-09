use chrono::{DateTime, Duration, Utc};

use super::source_steps::SourceTicket;

pub const FULL_SWEEP_EVERY: Duration = Duration::hours(24);
pub const FACTS_MARGIN: Duration = Duration::hours(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page {
    pub after_turn: i64,
    pub facts_built_from: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Completed {
    pub ticket: SourceTicket,
    pub found: usize,
}

#[derive(Debug, Clone)]
struct Pass {
    embedder_key: String,
    started: DateTime<Utc>,
    facts_built_from: Option<DateTime<Utc>>,
    ticket: SourceTicket,
    cursor: i64,
    found: usize,
}

#[derive(Debug, Clone)]
struct Swept {
    embedder_key: String,
    through: DateTime<Utc>,
    full_at: DateTime<Utc>,
}

#[derive(Debug, Default)]
pub struct TurnSweep {
    pass: Option<Pass>,
    swept: Option<Swept>,
}

impl TurnSweep {
    pub fn between_passes(&self) -> bool {
        self.pass.is_none()
    }

    pub fn page(&mut self, embedder_key: &str, ticket: SourceTicket, now: DateTime<Utc>) -> Page {
        let facts_built_from = self.incremental_from(embedder_key, now);
        let pass = match self.pass.take() {
            Some(p) if p.embedder_key == embedder_key => p,
            _ => Pass {
                embedder_key: embedder_key.to_owned(),
                started: now,
                facts_built_from,
                ticket,
                cursor: 0,
                found: 0,
            },
        };
        let page = Page {
            after_turn: pass.cursor,
            facts_built_from: pass.facts_built_from,
        };
        self.pass = Some(pass);
        page
    }

    fn incremental_from(&self, embedder_key: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        self.swept
            .as_ref()
            .filter(|s| s.embedder_key == embedder_key && now - s.full_at < FULL_SWEEP_EVERY)
            .map(|s| s.through - FACTS_MARGIN)
    }

    pub fn record(&mut self, turns: usize, last_turn: i64) -> Option<Completed> {
        let pass = self.pass.as_mut()?;
        if turns > 0 {
            pass.cursor = last_turn;
            pass.found += turns;
            return None;
        }
        let pass = self.pass.take()?;
        let full_at = match (&pass.facts_built_from, &self.swept) {
            (Some(_), Some(s)) if s.embedder_key == pass.embedder_key => s.full_at,
            _ => pass.started,
        };
        self.swept = Some(Swept {
            embedder_key: pass.embedder_key,
            through: pass.started,
            full_at,
        });
        Some(Completed {
            ticket: pass.ticket,
            found: pass.found,
        })
    }
}

#[cfg(test)]
#[path = "tests/turn_sweep_tests.rs"]
mod tests;
