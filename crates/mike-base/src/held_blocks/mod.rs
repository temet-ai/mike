mod in_context;
mod request_ref;
pub mod scan;
mod sent;

use std::collections::HashMap;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};

use dashmap::{DashMap, DashSet};

pub use in_context::{InContext, in_context};
pub use request_ref::RequestRef;
pub use scan::{BlockKey, Thread};
pub use sent::note_sent;

const MAX_SESSIONS: usize = 16_384;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Carrier {
    Proxy,
    Client,
    Context,
    Missed,
}

impl Carrier {
    pub fn as_str(self) -> &'static str {
        match self {
            Carrier::Proxy => "proxy",
            Carrier::Client => "client",
            Carrier::Context => "context",
            Carrier::Missed => "missed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivered {
    pub key: BlockKey,
    pub carrier: Carrier,
    pub repeat_of: Option<RequestRef>,
}

#[derive(Debug)]
pub struct Observation {
    pub root: RequestRef,
    pub delivered: Vec<Delivered>,
    pub summary: Option<[u8; 32]>,
    pub continues: bool,
}

impl Observation {
    pub fn settled(self, in_flight: u64, captured: u64) -> Self {
        Observation {
            summary: self.summary,
            continues: self.continues,
            root: self.root.settled(in_flight, captured),
            delivered: self
                .delivered
                .into_iter()
                .map(|d| Delivered {
                    repeat_of: d.repeat_of.map(|r| r.settled(in_flight, captured)),
                    ..d
                })
                .collect(),
        }
    }

    pub fn repeats(&self) -> impl Iterator<Item = &Delivered> {
        self.delivered
            .iter()
            .filter(|d| d.repeat_of.is_some() && d.carrier != Carrier::Missed)
    }

    pub fn missed(&self) -> impl Iterator<Item = &Delivered> {
        self.delivered
            .iter()
            .filter(|d| d.carrier == Carrier::Missed)
    }
}

#[derive(Debug)]
pub enum Observed {
    Recorded(Observation),
    RootUnknown,
    NotARequest,
}

#[derive(Debug)]
struct Epoch {
    root: RequestRef,
    held: HashMap<BlockKey, RequestRef>,
    previous: Option<HashMap<BlockKey, RequestRef>>,
    used: AtomicU64,
}

static USE: AtomicU64 = AtomicU64::new(0);

fn next_use() -> u64 {
    USE.fetch_add(1, Ordering::Relaxed)
}

impl Epoch {
    fn new(
        root: RequestRef,
        held: HashMap<BlockKey, RequestRef>,
        previous: Option<HashMap<BlockKey, RequestRef>>,
    ) -> Self {
        Epoch {
            root,
            held,
            previous,
            used: AtomicU64::new(next_use()),
        }
    }

    fn touch(&self) {
        self.used.store(next_use(), Ordering::Relaxed);
    }

    fn rewrite(&mut self, from: RequestRef, to: RequestRef) {
        if self.root == from {
            self.root = to;
        }
        let previous = self.previous.iter_mut().flat_map(HashMap::values_mut);
        for first in self.held.values_mut().chain(previous) {
            if *first == from {
                *first = to;
            }
        }
    }
}

static EPOCHS: LazyLock<DashMap<String, Epoch>> = LazyLock::new(DashMap::new);
static CONTEXT_RESET: LazyLock<DashSet<String>> = LazyLock::new(DashSet::new);

pub fn note_context_reset(session: &str) {
    if CONTEXT_RESET.len() >= MAX_SESSIONS
        && let Some(oldest) = CONTEXT_RESET.iter().next().map(|entry| entry.key().clone())
    {
        CONTEXT_RESET.remove(&oldest);
    }
    CONTEXT_RESET.insert(session.to_owned());
}

pub fn client_holds(session: &str) -> Option<Vec<BlockKey>> {
    if CONTEXT_RESET.contains(session) {
        return None;
    }
    let epoch = EPOCHS.get(session)?;
    let mut keys: Vec<BlockKey> = epoch.held.keys().cloned().collect();
    keys.sort();
    Some(keys)
}

pub fn observe(session: &str, in_flight: u64, original: &[u8], sent: &[u8]) -> Observed {
    observe_with(
        session,
        RequestRef::InFlight(in_flight),
        original,
        sent,
        false,
    )
}

pub fn adopt(session: &str, captured: u64, original: &[u8], sent: &[u8]) -> Observed {
    observe_with(
        session,
        RequestRef::Captured(captured),
        original,
        sent,
        true,
    )
}

pub fn bind(session: &str, in_flight: u64, captured: u64) {
    request_ref::remember(in_flight, captured);
    if let Some(mut epoch) = EPOCHS.get_mut(session) {
        epoch.rewrite(
            RequestRef::InFlight(in_flight),
            RequestRef::Captured(captured),
        );
    }
}

pub fn abandon(session: &str, in_flight: u64) {
    let request = RequestRef::InFlight(in_flight);
    let rooted_here = EPOCHS.get_mut(session).is_some_and(|mut epoch| {
        epoch.held.retain(|_, first| *first != request);
        epoch.root == request
    });
    if rooted_here {
        EPOCHS.remove(session);
    }
}

fn observe_with(
    session: &str,
    request_id: RequestRef,
    original: &[u8],
    sent: &[u8],
    adopt: bool,
) -> Observed {
    let Some((thread, sent_blocks)) = scan::scan(sent) else {
        return Observed::NotARequest;
    };
    if !adopt {
        sent::clear(session);
        CONTEXT_RESET.remove(session);
    }
    let mut client = client_counts(original);
    if thread != Thread::Continue {
        return Observed::Recorded(start_epoch(
            session,
            request_id,
            thread,
            sent_blocks,
            &mut client,
        ));
    }
    if adopt && !EPOCHS.contains_key(session) {
        make_room(session);
        EPOCHS
            .entry(session.to_owned())
            .or_insert_with(|| Epoch::new(RequestRef::UNROOTED, HashMap::new(), None));
    }
    let Some(mut epoch) = EPOCHS.get_mut(session) else {
        return Observed::RootUnknown;
    };
    epoch.touch();
    let delivered = deliver(&mut epoch, request_id, sent_blocks.tail, &mut client);
    Observed::Recorded(Observation {
        root: epoch.root,
        delivered,
        summary: None,
        continues: true,
    })
}

fn start_epoch(
    session: &str,
    request_id: RequestRef,
    thread: Thread,
    sent_blocks: scan::Scanned,
    client: &mut HashMap<BlockKey, usize>,
) -> Observation {
    let mut epoch = Epoch::new(request_id, HashMap::new(), None);
    let recreated = thread == Thread::Create && !sent_blocks.compacted;
    let summary = sent_blocks.summary;
    let mut delivered = seed(&mut epoch, request_id, sent_blocks.history, thread);
    delivered.extend(deliver(&mut epoch, request_id, sent_blocks.tail, client));
    make_room(session);
    let previous = match EPOCHS.insert(session.to_owned(), epoch) {
        Some(begun) if begun.root == request_id => begun.previous,
        replaced => replaced.map(|epoch| epoch.held),
    };
    if let Some(previous) = previous.filter(|_| recreated) {
        delivered.extend(not_replayed(&previous, session));
    }
    Observation {
        root: request_id,
        delivered,
        summary,
        continues: false,
    }
}

fn client_counts(original: &[u8]) -> HashMap<BlockKey, usize> {
    let mut counts = HashMap::new();
    if let Some((_, scanned)) = scan::scan(original) {
        for key in scanned.tail {
            *counts.entry(key).or_insert(0) += 1;
        }
    }
    counts
}

fn seed(
    epoch: &mut Epoch,
    request_id: RequestRef,
    history: Vec<BlockKey>,
    thread: Thread,
) -> Vec<Delivered> {
    let mut seeded = Vec::new();
    for key in history {
        if epoch.held.insert(key.clone(), request_id).is_none() && thread == Thread::Create {
            seeded.push(Delivered {
                key,
                carrier: Carrier::Context,
                repeat_of: None,
            });
        }
    }
    seeded
}

fn deliver(
    epoch: &mut Epoch,
    request_id: RequestRef,
    tail: Vec<BlockKey>,
    client: &mut HashMap<BlockKey, usize>,
) -> Vec<Delivered> {
    tail.into_iter()
        .map(|key| {
            let carrier = match client.get_mut(&key) {
                Some(left) if *left > 0 => {
                    *left -= 1;
                    Carrier::Client
                }
                _ => Carrier::Proxy,
            };
            let repeat_of = epoch.held.get(&key).copied();
            if repeat_of.is_none() {
                epoch.held.insert(key.clone(), request_id);
            }
            Delivered {
                key,
                carrier,
                repeat_of,
            }
        })
        .collect()
}

fn not_replayed(previous: &HashMap<BlockKey, RequestRef>, session: &str) -> Vec<Delivered> {
    let Some(current) = EPOCHS.get(session) else {
        return Vec::new();
    };
    let mut missed: Vec<Delivered> = previous
        .iter()
        .filter(|(key, _)| !current.held.contains_key(*key))
        .map(|(key, first)| Delivered {
            key: key.clone(),
            carrier: Carrier::Missed,
            repeat_of: Some(*first),
        })
        .collect();
    missed.sort_by(|a, b| a.key.cmp(&b.key));
    missed
}

fn make_room(session: &str) {
    if EPOCHS.len() < MAX_SESSIONS || EPOCHS.contains_key(session) {
        return;
    }
    let least = EPOCHS
        .iter()
        .min_by_key(|entry| entry.value().used.load(Ordering::Relaxed))
        .map(|entry| entry.key().clone());
    if let Some(least) = least {
        EPOCHS.remove(&least);
    }
}

pub fn release(session: &str, block_text: &str) {
    let keys = scan::blocks_in(block_text);
    sent::remove(session, &keys);
    if let Some(mut epoch) = EPOCHS.get_mut(session) {
        epoch.held.retain(|key, _| !keys.contains(key));
    }
}

pub fn holds(session: &str, key: &BlockKey) -> Option<bool> {
    if sent::contains(session, key) {
        return Some(true);
    }
    EPOCHS.get(session).map(|epoch| {
        epoch.touch();
        epoch.held.contains_key(key)
    })
}

pub fn holds_text(session: &str, block_text: &str) -> Option<bool> {
    let keys = scan::blocks_in(block_text);
    let epoch = EPOCHS.get(session);
    let held = |key: &BlockKey| {
        sent::contains(session, key) || epoch.as_ref().is_some_and(|e| e.held.contains_key(key))
    };
    let all = !keys.is_empty() && keys.iter().all(held);
    (all || epoch.is_some()).then_some(all)
}

pub fn holds_source(session: &str, source: &str) -> Option<bool> {
    if sent::has_source(session, source) {
        return Some(true);
    }
    EPOCHS
        .get(session)
        .map(|epoch| epoch.held.keys().any(|key| key.source == source))
}

pub fn root(session: &str) -> Option<RequestRef> {
    EPOCHS
        .get(session)
        .map(|epoch| epoch.root)
        .filter(|root| *root != RequestRef::UNROOTED)
}

pub fn knows(session: &str) -> bool {
    EPOCHS.contains_key(session)
}

pub fn begin(session: &str, in_flight: u64, incoming: &[u8]) -> Option<[u8; 32]> {
    let request_id = RequestRef::InFlight(in_flight);
    let (thread, scanned) = scan::scan(incoming)?;
    if thread == Thread::Continue {
        sent::replace(session, scanned.tail);
        return None;
    }
    sent::clear(session);
    make_room(session);
    let previous = EPOCHS.remove(session).map(|(_, epoch)| epoch.held);
    let held = scanned
        .history
        .into_iter()
        .chain(scanned.tail)
        .map(|key| (key, request_id))
        .collect();
    EPOCHS.insert(session.to_owned(), Epoch::new(request_id, held, previous));
    scanned.summary
}

pub fn restore(session: &str, root: u64, held: Vec<(BlockKey, u64)>) {
    if EPOCHS
        .get(session)
        .is_some_and(|epoch| epoch.root.not_older_than(root))
    {
        return;
    }
    make_room(session);
    let held = held
        .into_iter()
        .map(|(key, first)| (key, RequestRef::Captured(first)))
        .collect();
    EPOCHS.insert(
        session.to_owned(),
        Epoch::new(RequestRef::Captured(root), held, None),
    );
}

pub fn restore_many(
    rows: Vec<(uuid::Uuid, crate::store::persistence::held_blocks::HeldRows)>,
) -> usize {
    let count = rows.len();
    for (session, rows) in rows {
        restore(&session.to_string(), rows.root, rows.held);
    }
    count
}

#[cfg(any(test, feature = "test-seams"))]
pub fn forget(session: &str) {
    EPOCHS.remove(session);
    sent::clear(session);
}

#[cfg(test)]
#[path = "held_blocks_tests.rs"]
mod tests;
