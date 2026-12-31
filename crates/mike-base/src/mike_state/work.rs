use std::sync::{Arc, LazyLock};
use std::time::Duration;

use arc_swap::ArcSwap;
use chrono::{DateTime, TimeDelta, Utc};
use tokio_util::sync::CancellationToken;

use super::alerts::Alerts;
use super::cache::not_known_since;
use super::local::Fact;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::state::actor_work::ActorWork;
use crate::web_base::capability::CapabilityState;

pub const READ_EVERY: Duration = Duration::from_secs(600);
pub const READ_DEADLINE: Duration = Duration::from_secs(15);
pub const FRESH_FOR: TimeDelta = TimeDelta::minutes(30);
pub const PROBLEM: &str = "scoped_work_problem";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorkState {
    pub read_at: Option<DateTime<Utc>>,
    pub actors: Vec<ActorWork>,
}

impl WorkState {
    pub fn known_at(&self, now: DateTime<Utc>) -> Option<&[ActorWork]> {
        self.read_at
            .filter(|at| now - *at <= FRESH_FOR)
            .map(|_| self.actors.as_slice())
    }

    pub fn not_known(&self) -> String {
        not_known_since("The work of each actor is", self.read_at)
    }
}

pub fn problems_in_words(actor: &ActorWork) -> Vec<String> {
    actor
        .problems
        .iter()
        .map(|problem| in_words(actor, problem))
        .collect()
}

fn in_words(actor: &ActorWork, problem: &str) -> String {
    let count = |of: Option<i64>| of.unwrap_or(0);
    match problem {
        "ready_not_taken" => format!(
            "{} ready and not taken, the oldest for {}",
            count(actor.ready),
            how_long(actor.oldest_ready_secs)
        ),
        "held_too_long" => format!(
            "{} refused and {} waiting, the oldest for {}",
            count(actor.refused),
            count(actor.waiting),
            how_long(actor.oldest_held_secs)
        ),
        "keeps_failing" => format!("failed {} times", actor.most_attempts.unwrap_or(0)),
        "repeats_calls" => format!(
            "{} of {} calls in the last day asked the same again",
            actor.repeated_calls, actor.calls
        ),
        "stores_nothing" => match actor.last_useful_at {
            Some(at) => format!("stored nothing since {}", at.format("%Y-%m-%d %H:%M UTC")),
            None => "stored nothing in the last day".to_owned(),
        },
        other => other.replace('_', " "),
    }
}

fn how_long(secs: Option<f64>) -> String {
    let minutes = secs.unwrap_or(0.0) / 60.0;
    if minutes < 120.0 {
        format!("{minutes:.0} min")
    } else if minutes < 2880.0 {
        format!("{:.0} h", minutes / 60.0)
    } else {
        format!("{:.0} days", minutes / 1440.0)
    }
}

fn work_facts(work: &WorkState, now: DateTime<Utc>) -> Vec<Fact> {
    let base = Fact {
        id: PROBLEM,
        label: "Work per session",
        state: CapabilityState::Degraded,
        affects_sessions: false,
        known: true,
        detail: String::new(),
        fix: "See the row Work per session on /settings".to_owned(),
        href: None,
        observed_at: now,
    };
    let Some(actors) = work.known_at(now) else {
        return vec![Fact {
            state: CapabilityState::Active,
            known: false,
            detail: work.not_known(),
            fix: String::new(),
            ..base
        }];
    };
    actors
        .iter()
        .flat_map(|actor| {
            problems_in_words(actor)
                .into_iter()
                .map(move |words| format!("{}: {words}", actor.actor))
        })
        .map(|detail| Fact {
            detail,
            ..base.clone()
        })
        .collect()
}

impl Alerts {
    pub fn with_work(mut self, work: &WorkState, now: DateTime<Utc>) -> Self {
        let facts = work_facts(work, now);
        self.notices.extend(facts.iter().cloned());
        self.facts.extend(facts);
        self
    }
}

static WORK: LazyLock<ArcSwap<WorkState>> =
    LazyLock::new(|| ArcSwap::from_pointee(WorkState::default()));

pub fn current() -> Arc<WorkState> {
    WORK.load_full()
}

pub async fn read_once(persist: &PersistHandle) {
    match tokio::time::timeout(READ_DEADLINE, persist.read_actor_work()).await {
        Ok(Ok(actors)) => WORK.store(Arc::new(WorkState {
            read_at: Some(Utc::now()),
            actors,
        })),
        Ok(Err(error)) => kept_last(&error.to_string()),
        Err(_) => kept_last("timed out"),
    }
}

fn kept_last(reason: &str) {
    tracing::warn!(
        reason,
        "the work of each actor was not read; the last one is kept"
    );
}

pub async fn run(persist: PersistHandle, shutdown: CancellationToken) {
    loop {
        read_once(&persist).await;
        tokio::select! {
            biased;
            () = shutdown.cancelled() => return,
            () = tokio::time::sleep(READ_EVERY) => {}
        }
    }
}

#[cfg(test)]
#[path = "work_tests.rs"]
mod tests;
