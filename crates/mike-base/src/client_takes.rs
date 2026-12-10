use std::collections::BTreeSet;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::held_blocks::BlockKey;
use crate::state_store::{MemoKind, MemoView, Read};

static TAKES: MemoView<ClientTake> = MemoView::new(MemoKind::ClientTake);

pub fn kept_for() -> Duration {
    Duration::hours(6) + Duration::minutes(11)
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TakeKey {
    pub source: String,
    pub sha256: String,
}

impl From<&BlockKey> for TakeKey {
    fn from(key: &BlockKey) -> Self {
        TakeKey {
            source: key.source.clone(),
            sha256: key.sha256.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TakeState {
    Pending,
    Settled,
    Dropped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DropReason {
    Superseded,
    Held,
    Expired,
}

impl DropReason {
    pub fn outcome(self) -> &'static str {
        match self {
            DropReason::Superseded => "dropped:superseded",
            DropReason::Held => "dropped:held",
            DropReason::Expired => "dropped:expired",
        }
    }
}

pub const PLACED: &str = "placed";
pub const PLACED_BY_SOURCE: &str = "placed_by_source";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientTake {
    pub kept_at: DateTime<Utc>,
    pub keys: BTreeSet<TakeKey>,
    #[serde(default)]
    pub cut: BTreeSet<TakeKey>,
    #[serde(default)]
    pub seen: BTreeSet<TakeKey>,
    pub state: TakeState,
    #[serde(default)]
    pub outcome: Option<String>,
    #[serde(default)]
    pub settled_at: Option<DateTime<Utc>>,
}

impl ClientTake {
    fn waiting_for(&self) -> impl Iterator<Item = &TakeKey> {
        self.keys
            .iter()
            .filter(|key| !self.cut.contains(key) && !self.seen.contains(key))
    }

    fn holds_source(&self, source: &str) -> bool {
        self.state == TakeState::Pending && self.waiting_for().any(|key| key.source == source)
    }

    fn close(&mut self, state: TakeState, outcome: &str, at: DateTime<Utc>) {
        self.state = state;
        self.outcome = Some(outcome.to_owned());
        self.settled_at = Some(at);
    }

    fn settle_if_complete(&mut self, at: DateTime<Utc>) -> bool {
        if self.state == TakeState::Pending && self.waiting_for().next().is_none() {
            self.close(TakeState::Settled, PLACED, at);
            return true;
        }
        false
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settled {
    pub take_id: String,
    pub outcome: &'static str,
}

fn expires_at(kept_at: DateTime<Utc>) -> DateTime<Utc> {
    kept_at + kept_for()
}

fn store(session: &str, take_id: &str, take: ClientTake) {
    let expires = expires_at(take.kept_at);
    TAKES.put(session, take_id, take, Some(expires));
}

fn read(session: &str, take_id: &str) -> Option<ClientTake> {
    match TAKES.get(session, take_id) {
        Read::Known(Some(take)) => Some(take.as_ref().clone()),
        Read::Known(None) | Read::Unknown => None,
    }
}

fn pending(session: &str) -> Vec<(String, ClientTake)> {
    match TAKES.entries(session) {
        Read::Known(Some(takes)) => takes
            .into_iter()
            .filter(|(_, take)| take.state == TakeState::Pending)
            .map(|(id, take)| (id, take.as_ref().clone()))
            .collect(),
        Read::Known(None) | Read::Unknown => Vec::new(),
    }
}

pub fn keep(session: &str, take_id: &str, kept_at: DateTime<Utc>, keys: Vec<TakeKey>) -> bool {
    if read(session, take_id).is_some() {
        return false;
    }
    let take = ClientTake {
        kept_at,
        keys: keys.into_iter().collect(),
        cut: BTreeSet::new(),
        seen: BTreeSet::new(),
        state: TakeState::Pending,
        outcome: None,
        settled_at: None,
    };
    store(session, take_id, take);
    true
}

pub fn cut(session: &str, take_id: &str, keys: Vec<TakeKey>, at: DateTime<Utc>) -> bool {
    let Some(mut take) = read(session, take_id) else {
        return false;
    };
    if take.state != TakeState::Pending {
        return false;
    }
    take.cut
        .extend(keys.into_iter().filter(|key| take.keys.contains(key)));
    take.settle_if_complete(at);
    store(session, take_id, take);
    true
}

pub fn drop_take(session: &str, take_id: &str, reason: DropReason, at: DateTime<Utc>) -> bool {
    let Some(mut take) = read(session, take_id) else {
        return false;
    };
    if take.state != TakeState::Pending {
        return false;
    }
    take.close(TakeState::Dropped, reason.outcome(), at);
    store(session, take_id, take);
    true
}

pub fn has_pending(session: &str) -> bool {
    match TAKES.entries(session) {
        Read::Known(Some(takes)) => takes
            .iter()
            .any(|(_, take)| take.state == TakeState::Pending),
        Read::Known(None) | Read::Unknown => false,
    }
}

pub fn pending_source(session: &str, source: &str) -> bool {
    match TAKES.entries(session) {
        Read::Known(Some(takes)) => takes.iter().any(|(_, take)| take.holds_source(source)),
        Read::Known(None) | Read::Unknown => false,
    }
}

pub fn pending_any_source(session: &str, sources: &[&str]) -> bool {
    sources.iter().any(|source| pending_source(session, source))
}

pub fn settle(
    session: &str,
    client_tail: &[BlockKey],
    history: &[BlockKey],
    at: DateTime<Utc>,
) -> Vec<Settled> {
    let takes = pending(session);
    if takes.is_empty() {
        return Vec::new();
    }
    let carried: BTreeSet<TakeKey> = client_tail
        .iter()
        .chain(history)
        .map(TakeKey::from)
        .collect();
    let tail_sources: BTreeSet<&str> = client_tail.iter().map(|key| key.source.as_str()).collect();
    let mut settled = Vec::new();
    for (take_id, mut take) in takes {
        let change = settle_one(&mut take, &carried, &tail_sources, at);
        if change == Change::None {
            continue;
        }
        store(session, &take_id, take);
        if let Change::Closed(outcome) = change {
            if outcome == PLACED_BY_SOURCE {
                tracing::warn!(session_id = %session, take_id = %take_id, "client take key mismatch");
            }
            settled.push(Settled { take_id, outcome });
        }
    }
    settled
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    None,
    Seen,
    Closed(&'static str),
}

fn settle_one(
    take: &mut ClientTake,
    carried: &BTreeSet<TakeKey>,
    tail_sources: &BTreeSet<&str>,
    at: DateTime<Utc>,
) -> Change {
    let found: Vec<TakeKey> = take
        .keys
        .iter()
        .filter(|key| carried.contains(*key))
        .cloned()
        .collect();
    let newly = found.iter().any(|key| !take.seen.contains(key));
    take.seen.extend(found);
    if take.settle_if_complete(at) {
        return Change::Closed(PLACED);
    }
    let by_source = take.seen.is_empty()
        && take
            .waiting_for()
            .any(|key| tail_sources.contains(key.source.as_str()));
    if by_source {
        take.close(TakeState::Settled, PLACED_BY_SOURCE, at);
        return Change::Closed(PLACED_BY_SOURCE);
    }
    if newly { Change::Seen } else { Change::None }
}

#[cfg(test)]
#[path = "client_takes_tests.rs"]
mod tests;
