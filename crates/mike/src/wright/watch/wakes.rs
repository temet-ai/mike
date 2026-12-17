use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::time::Instant;
use uuid::Uuid;

use crate::mike_state::MikeState;
use crate::mike_state::signals::{Facts, Signal, Topic};
use crate::store::persistence::wright::CheckRow;
use crate::wright::definition::{SubjectKind, parse_subject, parse_wakes};
use crate::wright::{Cadence, RunScope};

pub(crate) const ERROR_DELAY: Duration = Duration::from_secs(30);
pub(crate) const CHANGE_DELAY: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen {
    due: Instant,
    at: DateTime<Utc>,
}

impl Seen {
    fn after(now: Instant, delay: Duration) -> Self {
        Self {
            due: now + delay,
            at: Utc::now(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Woken {
    pub(crate) signals: Vec<(Signal, DateTime<Utc>)>,
    pub(crate) roles_held: BTreeMap<Uuid, BTreeSet<String>>,
}

#[derive(Debug, Default)]
pub(crate) struct Wakes {
    baseline: Option<Facts>,
    latest: Facts,
    pending: BTreeMap<Signal, Seen>,
    error: Option<Seen>,
}

impl Wakes {
    pub(crate) fn note_error(&mut self, now: Instant) {
        self.error.get_or_insert(Seen::after(now, ERROR_DELAY));
    }

    pub(crate) fn pass_over(&mut self, state: &MikeState) {
        self.error = None;
        self.pending.clear();
        if state.read_at.is_some() {
            self.baseline = Some(Facts::of(state));
        }
    }

    pub(crate) fn note_state(&mut self, state: &MikeState, now: Instant) {
        if state.read_at.is_none() {
            return;
        }
        let Some(baseline) = &self.baseline else {
            return self.pass_over(state);
        };
        self.latest = Facts::of(state);
        let changes = baseline.changes(&self.latest);
        self.pending.retain(|signal, _| changes.contains(signal));
        for signal in changes {
            self.pending
                .entry(signal)
                .or_insert_with(|| Seen::after(now, CHANGE_DELAY));
        }
    }

    pub(crate) fn next_due(&self) -> Option<Instant> {
        self.pending
            .values()
            .chain(&self.error)
            .map(|seen| seen.due)
            .min()
    }

    pub(crate) fn take_due(&mut self, now: Instant) -> Option<Woken> {
        let mut signals = self.take_changes(now);
        if let Some(error) = self.error.take_if(|seen| seen.due <= now) {
            signals.push((Signal::request_error(), error.at));
        }
        if signals.is_empty() {
            return None;
        }
        let woken = Woken {
            roles_held: self.roles_held(&signals),
            signals,
        };
        if let Some(baseline) = &mut self.baseline {
            for (signal, _) in &woken.signals {
                baseline.take(&self.latest, signal);
            }
        }
        Some(woken)
    }

    fn take_changes(&mut self, now: Instant) -> Vec<(Signal, DateTime<Utc>)> {
        let ripe: Vec<Signal> = self
            .pending
            .iter()
            .filter(|(_, seen)| seen.due <= now)
            .map(|(signal, _)| signal.clone())
            .collect();
        let taken: Vec<(Signal, DateTime<Utc>)> = self
            .pending
            .iter()
            .filter(|(signal, _)| ripe.iter().any(|one| one.same_thing(signal)))
            .map(|(signal, seen)| (signal.clone(), seen.at))
            .collect();
        for (signal, _) in &taken {
            self.pending.remove(signal);
        }
        taken
    }

    fn roles_held(&self, signals: &[(Signal, DateTime<Utc>)]) -> BTreeMap<Uuid, BTreeSet<String>> {
        signals
            .iter()
            .filter_map(|(signal, _)| signal.machine)
            .map(|machine| {
                let mut roles = self.latest.roles_held(machine);
                if let Some(baseline) = &self.baseline {
                    roles.extend(baseline.roles_held(machine));
                }
                (machine, roles)
            })
            .collect()
    }
}

fn wakes_of(check: &CheckRow) -> Result<Vec<Topic>, String> {
    if check.params.get("wakes").is_none() && check.cadence == Cadence::Event.code() {
        return Ok(vec![Topic::RequestError]);
    }
    parse_wakes(&check.params)
}

fn subjects(signal: &Signal, kind: SubjectKind, woken: &Woken) -> Option<BTreeSet<String>> {
    match (signal.topic, kind) {
        (Topic::RequestError | Topic::Settings, _) => None,
        (Topic::Role, SubjectKind::Role) => Some(BTreeSet::from([signal.name.clone()])),
        (_, SubjectKind::Machine) => Some(signal.machine.iter().map(Uuid::to_string).collect()),
        (_, SubjectKind::Role) => Some(
            signal
                .machine
                .and_then(|machine| woken.roles_held.get(&machine).cloned())
                .unwrap_or_default(),
        ),
    }
}

fn note(scopes: &mut BTreeMap<Option<String>, RunScope>, subject: Option<String>, hit: Hit<'_>) {
    let scope = scopes.entry(subject.clone()).or_insert_with(|| RunScope {
        subject,
        ..RunScope::default()
    });
    let topic = hit.0.topic.code();
    if !scope.woken_by.iter().any(|known| known == topic) {
        scope.woken_by.push(topic.to_owned());
    }
    scope.woken_at = Some(scope.woken_at.map_or(hit.1, |at| at.min(hit.1)));
}

type Hit<'a> = &'a (Signal, DateTime<Utc>);

pub(crate) fn scopes(check: &CheckRow, woken: &Woken) -> Result<Vec<RunScope>, String> {
    let topics = wakes_of(check)?;
    let kind = parse_subject(&check.params)?;
    let mut scopes = BTreeMap::new();
    for hit in woken
        .signals
        .iter()
        .filter(|(signal, _)| topics.contains(&signal.topic))
    {
        match kind.and_then(|kind| subjects(&hit.0, kind, woken)) {
            Some(subjects) => {
                for subject in subjects {
                    note(&mut scopes, Some(subject), hit);
                }
            }
            None => note(&mut scopes, None, hit),
        }
    }
    if let Some(whole) = scopes.remove(&None) {
        return Ok(vec![whole]);
    }
    Ok(scopes.into_values().collect())
}

pub(crate) fn subjects_now(kind: SubjectKind, state: &MikeState) -> BTreeSet<String> {
    let facts = Facts::of(state);
    match kind {
        SubjectKind::Role => facts.role_names(),
        SubjectKind::Machine => facts.machines_up().iter().map(Uuid::to_string).collect(),
    }
}
