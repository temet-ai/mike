use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::llm::link_state::{self, DECISIONS};
use crate::state_store::LinkRow;

pub const OPEN_AFTER: u32 = 5;
pub const FIRST_COOLDOWN: Duration = Duration::from_secs(1);
pub const MAX_COOLDOWN: Duration = Duration::from_secs(15);
const LOOKS_AT_LEAST_EVERY: Duration = Duration::from_secs(5);
pub const HEARD_WITHIN: Duration = Duration::from_secs(1);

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
        Self::linked(None)
    }

    const fn linked(link: Option<&'static str>) -> Self {
        Self {
            state: Mutex::new(State {
                failures: 0,
                cooldown: Duration::ZERO,
                open_until: None,
                probing: false,
            }),
            link,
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

    pub(super) fn is_closed(&self) -> bool {
        self.lock().open_until.is_none()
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
            tracing::info!("decisions: our model answers again, the breaker is closed");
        }
        *s = State::default();
        self.save(&s);
    }

    #[must_use = "somebody has to look when the model answers again"]
    pub fn failed(&self, now: Instant) -> Option<Duration> {
        let mut s = self.lock();
        let was_the_trial = std::mem::take(&mut s.probing);
        if !was_the_trial && s.open_until.is_some_and(|until| now < until) {
            return None;
        }
        s.failures = s.failures.saturating_add(1);
        if s.failures < OPEN_AFTER {
            self.save(&s);
            return None;
        }
        s.cooldown = if s.cooldown.is_zero() {
            FIRST_COOLDOWN
        } else {
            s.cooldown * 2
        }
        .min(MAX_COOLDOWN);
        s.open_until = Some(now + s.cooldown);
        tracing::warn!(
            failures = s.failures,
            cooldown_secs = s.cooldown.as_secs(),
            "decisions: our model failed too often in a row; every point takes its off path until it can be reached and answers again"
        );
        self.save(&s);
        Some(s.cooldown)
    }

    fn stays_open_until(&self, until: Instant) {
        if let Some(open) = &mut self.lock().open_until {
            *open = until;
        }
    }

    pub async fn look_until_reached<F: Future<Output = bool>>(
        &self,
        pause: Duration,
        reached: impl Fn() -> F,
    ) {
        let mut wait = pause;
        loop {
            self.stays_open_until(Instant::now() + wait + 2 * HEARD_WITHIN);
            tokio::time::sleep(wait).await;
            if self.is_closed() {
                return;
            }
            if reached().await {
                self.stays_open_until(Instant::now());
                return;
            }
            wait = (wait * 2).min(LOOKS_AT_LEAST_EVERY);
        }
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

pub static SHARED: Breaker = Breaker::linked(Some(DECISIONS));

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::future::ready;

    use super::*;

    const A_MOMENT: Duration = Duration::from_millis(1);

    fn opened(at: Instant) -> Breaker {
        let breaker = Breaker::new();
        for _ in 1..OPEN_AFTER {
            assert_eq!(breaker.failed(at), None);
            assert_eq!(breaker.gate(at), Gate::Closed);
        }
        assert_eq!(breaker.failed(at), Some(FIRST_COOLDOWN));
        breaker
    }

    #[test]
    fn breaker_opens_after_five_failures_and_probes_once_after_the_cooldown() {
        let t0 = Instant::now();
        let b = opened(t0);
        assert!(!b.is_closed());
        assert!(matches!(b.gate(t0), Gate::Open { .. }));
        let later = t0 + FIRST_COOLDOWN + A_MOMENT;
        assert_eq!(b.gate(later), Gate::Probe);
        assert!(!b.is_closed());
        assert!(matches!(b.gate(later), Gate::Open { .. }));
        b.succeeded();
        assert!(b.is_closed());
    }

    #[test]
    fn failed_probes_double_the_pause_up_to_its_longest_and_success_closes_it() {
        let mut now = Instant::now();
        let b = opened(now);
        let mut pause = FIRST_COOLDOWN;
        for seconds in [2, 4, 8, 15, 15] {
            assert!(matches!(b.gate(now + pause - A_MOMENT), Gate::Open { .. }));
            now += pause;
            assert_eq!(b.gate(now), Gate::Probe);
            pause = Duration::from_secs(seconds);
            assert_eq!(b.failed(now), Some(pause));
        }
        assert_eq!(b.gate(now + MAX_COOLDOWN), Gate::Probe);
        b.succeeded();
        assert_eq!(b.gate(now), Gate::Closed);
    }

    #[test]
    fn calls_that_were_under_way_when_it_opened_do_not_lengthen_the_pause() {
        let t0 = Instant::now();
        let b = opened(t0);
        for _ in 0..10 {
            assert_eq!(b.failed(t0), None);
        }
        assert_eq!(b.gate(t0 + FIRST_COOLDOWN), Gate::Probe);
    }

    #[test]
    fn a_trial_that_ends_without_a_verdict_leaves_the_next_caller_a_trial() {
        let t0 = Instant::now();
        let b = opened(t0);
        let later = t0 + FIRST_COOLDOWN + A_MOMENT;
        assert_eq!(b.gate(later), Gate::Probe);
        drop(b.trial());
        assert_eq!(b.gate(later), Gate::Probe);
        let trial = b.trial();
        assert!(b.failed(later).is_some());
        drop(trial);
        assert!(matches!(b.gate(later), Gate::Open { .. }));
    }

    #[tokio::test(start_paused = true)]
    async fn no_caller_is_the_test_until_the_model_can_be_reached() {
        let b = opened(Instant::now());
        let began = tokio::time::Instant::now();
        let looks = Cell::new(Vec::new());
        b.look_until_reached(FIRST_COOLDOWN, || {
            assert!(matches!(b.gate(Instant::now()), Gate::Open { .. }));
            let mut at = looks.take();
            at.push(began.elapsed().as_secs());
            let reached = at.len() == 5;
            looks.set(at);
            ready(reached)
        })
        .await;
        assert_eq!(looks.take(), [1, 3, 7, 12, 17]);
        assert_eq!(b.gate(Instant::now()), Gate::Probe);
    }

    #[tokio::test(start_paused = true)]
    async fn looking_ends_when_a_call_was_answered_meanwhile() {
        let b = opened(Instant::now());
        b.succeeded();
        let looked = Cell::new(false);
        b.look_until_reached(FIRST_COOLDOWN, || {
            looked.set(true);
            ready(true)
        })
        .await;
        assert!(!looked.get());
        assert_eq!(b.gate(Instant::now()), Gate::Closed);
    }
}
