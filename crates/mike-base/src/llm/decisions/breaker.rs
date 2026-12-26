use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::llm::link_state::{self, DECISIONS};
use crate::state_store::LinkRow;

pub const OPEN_AFTER: u32 = 5;
pub const FIRST_COOLDOWN: Duration = Duration::from_secs(30);
pub const MAX_COOLDOWN: Duration = Duration::from_secs(15 * 60);
pub const OUR_MAX_COOLDOWN: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    Closed,
    Probe,
    Open { retry_in: Duration },
}

#[derive(Debug)]
pub struct Breaker {
    state: Mutex<State>,
    link: Option<&'static str>,
    of: &'static str,
    longest: Duration,
}

#[derive(Debug, Default)]
struct State {
    failures: u32,
    cooldown: Duration,
    open_until: Option<Instant>,
    probing: bool,
}

impl Default for Breaker {
    fn default() -> Self {
        Self::new()
    }
}

impl Breaker {
    pub const fn new() -> Self {
        Self::linked(None, "Jev", MAX_COOLDOWN)
    }

    const fn linked(link: Option<&'static str>, of: &'static str, longest: Duration) -> Self {
        Self {
            state: Mutex::new(State {
                failures: 0,
                cooldown: Duration::ZERO,
                open_until: None,
                probing: false,
            }),
            link,
            of,
            longest,
        }
    }

    fn save(&self, state: &State) {
        let Some(link) = self.link else {
            return;
        };
        let row = if state.failures == 0 && state.open_until.is_none() {
            LinkRow::default()
        } else {
            LinkRow {
                failures: link_state::count(state.failures),
                failing_since: link_state::failing_since(link, true),
                open_until: state.open_until.map(link_state::wall),
                cooldown_ms: Some(link_state::millis(state.cooldown)),
                ..LinkRow::default()
            }
        };
        link_state::save(link, row);
    }

    pub(crate) fn restore(&self, row: &LinkRow) {
        *self.lock() = State {
            failures: link_state::uncount(row.failures),
            cooldown: link_state::duration(row.cooldown_ms),
            open_until: row.open_until.and_then(link_state::instant),
            probing: false,
        };
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn gate(&self, now: Instant) -> Gate {
        let mut s = self.lock();
        match s.open_until {
            None => Gate::Closed,
            Some(until) if now < until => Gate::Open {
                retry_in: until - now,
            },
            Some(_) if s.probing => Gate::Open {
                retry_in: Duration::ZERO,
            },
            Some(_) => {
                s.probing = true;
                Gate::Probe
            }
        }
    }

    pub fn let_go(&self) {
        self.lock().probing = false;
    }

    pub fn trial(&self) -> Trial<'_> {
        Trial { breaker: self }
    }

    pub fn succeeded(&self) {
        let mut s = self.lock();
        if s.open_until.is_some() {
            tracing::info!(
                answerer = self.of,
                "decisions: answers came again, the breaker is closed"
            );
        }
        *s = State::default();
        self.save(&s);
    }

    pub fn failed(&self, now: Instant) {
        let mut s = self.lock();
        s.failures = s.failures.saturating_add(1);
        s.probing = false;
        if s.failures < OPEN_AFTER {
            self.save(&s);
            return;
        }
        s.cooldown = if s.cooldown.is_zero() {
            FIRST_COOLDOWN
        } else {
            s.cooldown * 2
        }
        .min(self.longest);
        s.open_until = Some(now + s.cooldown);
        tracing::warn!(
            failures = s.failures,
            cooldown_secs = s.cooldown.as_secs(),
            answerer = self.of,
            "decisions: failed too often in a row; every point it answers takes its off path until the breaker probes again"
        );
        self.save(&s);
    }
}

pub struct Trial<'a> {
    breaker: &'a Breaker,
}

impl Drop for Trial<'_> {
    fn drop(&mut self) {
        self.breaker.let_go();
    }
}

pub static SHARED: Breaker = Breaker::linked(Some(DECISIONS), "Jev", MAX_COOLDOWN);
pub static CLAUDE: Breaker = Breaker::linked(None, "claude/sonnet", OUR_MAX_COOLDOWN);
pub static LOCAL: Breaker = Breaker::linked(None, "the local model", OUR_MAX_COOLDOWN);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breaker_opens_after_five_failures_and_probes_once_after_the_cooldown() {
        let b = Breaker::new();
        let t0 = Instant::now();
        for _ in 0..4 {
            b.failed(t0);
        }
        assert_eq!(b.gate(t0), Gate::Closed);
        b.failed(t0);
        assert!(matches!(b.gate(t0), Gate::Open { .. }));
        let later = t0 + FIRST_COOLDOWN + Duration::from_millis(1);
        assert_eq!(b.gate(later), Gate::Probe);
        assert!(matches!(b.gate(later), Gate::Open { .. }));
    }

    #[test]
    fn the_local_models_pause_stays_at_a_minute() {
        let b = Breaker::linked(None, "the local model", OUR_MAX_COOLDOWN);
        let t0 = Instant::now();
        for _ in 0..OPEN_AFTER + 6 {
            b.failed(t0);
        }
        assert_eq!(b.gate(t0 + OUR_MAX_COOLDOWN), Gate::Probe);
    }

    #[test]
    fn a_trial_that_ends_without_a_verdict_leaves_the_next_caller_a_trial() {
        let b = Breaker::new();
        let t0 = Instant::now();
        for _ in 0..OPEN_AFTER {
            b.failed(t0);
        }
        let later = t0 + FIRST_COOLDOWN + Duration::from_millis(1);
        assert_eq!(b.gate(later), Gate::Probe);
        drop(b.trial());
        assert_eq!(b.gate(later), Gate::Probe);
        let trial = b.trial();
        b.failed(later);
        drop(trial);
        assert!(matches!(b.gate(later), Gate::Open { .. }));
    }

    #[test]
    fn breaker_failed_probe_doubles_the_cooldown_and_success_closes_it() {
        let b = Breaker::new();
        let t0 = Instant::now();
        for _ in 0..OPEN_AFTER {
            b.failed(t0);
        }
        let t1 = t0 + FIRST_COOLDOWN + Duration::from_millis(1);
        assert_eq!(b.gate(t1), Gate::Probe);
        b.failed(t1);
        let still = t1 + FIRST_COOLDOWN + Duration::from_millis(1);
        assert!(matches!(b.gate(still), Gate::Open { .. }));
        let t2 = t1 + FIRST_COOLDOWN * 2 + Duration::from_millis(1);
        assert_eq!(b.gate(t2), Gate::Probe);
        b.succeeded();
        assert_eq!(b.gate(t2), Gate::Closed);
    }
}
