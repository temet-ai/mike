pub mod scan;

use std::collections::HashMap;
use std::sync::LazyLock;

use dashmap::DashMap;

pub use scan::{BlockKey, Thread};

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
    pub repeat_of: Option<u64>,
}

#[derive(Debug, Default)]
pub struct Observation {
    pub root: u64,
    pub delivered: Vec<Delivered>,
}

impl Observation {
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
    root: u64,
    held: HashMap<BlockKey, u64>,
}

static EPOCHS: LazyLock<DashMap<String, Epoch>> = LazyLock::new(DashMap::new);

pub fn observe(session: &str, request_id: u64, original: &[u8], sent: &[u8]) -> Observed {
    observe_with(session, request_id, original, sent, false)
}

pub fn adopt(session: &str, request_id: u64, original: &[u8], sent: &[u8]) -> Observed {
    observe_with(session, request_id, original, sent, true)
}

fn observe_with(
    session: &str,
    request_id: u64,
    original: &[u8],
    sent: &[u8],
    adopt: bool,
) -> Observed {
    let Some((thread, sent_blocks)) = scan::scan(sent) else {
        return Observed::NotARequest;
    };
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
        EPOCHS.entry(session.to_owned()).or_insert_with(|| Epoch {
            root: 0,
            held: HashMap::new(),
        });
    }
    let Some(mut epoch) = EPOCHS.get_mut(session) else {
        return Observed::RootUnknown;
    };
    let delivered = deliver(&mut epoch, request_id, sent_blocks.tail, &mut client);
    Observed::Recorded(Observation {
        root: epoch.root,
        delivered,
    })
}

fn start_epoch(
    session: &str,
    request_id: u64,
    thread: Thread,
    sent_blocks: scan::Scanned,
    client: &mut HashMap<BlockKey, usize>,
) -> Observation {
    let mut epoch = Epoch {
        root: request_id,
        held: HashMap::new(),
    };
    let recreated = thread == Thread::Create && !sent_blocks.compacted;
    let mut delivered = seed(&mut epoch, request_id, sent_blocks.history, thread);
    delivered.extend(deliver(&mut epoch, request_id, sent_blocks.tail, client));
    make_room(session);
    if let Some(previous) = EPOCHS.insert(session.to_owned(), epoch)
        && recreated
    {
        delivered.extend(not_replayed(&previous, session));
    }
    Observation {
        root: request_id,
        delivered,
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
    request_id: u64,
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
    request_id: u64,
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

fn not_replayed(previous: &Epoch, session: &str) -> Vec<Delivered> {
    let Some(current) = EPOCHS.get(session) else {
        return Vec::new();
    };
    let mut missed: Vec<Delivered> = previous
        .held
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
    if EPOCHS.len() >= MAX_SESSIONS && !EPOCHS.contains_key(session) {
        EPOCHS.clear();
    }
}

pub fn holds(session: &str, key: &BlockKey) -> Option<bool> {
    EPOCHS
        .get(session)
        .map(|epoch| epoch.held.contains_key(key))
}

pub fn holds_text(session: &str, block_text: &str) -> Option<bool> {
    let keys = scan::blocks_in(block_text);
    let epoch = EPOCHS.get(session)?;
    Some(!keys.is_empty() && keys.iter().all(|key| epoch.held.contains_key(key)))
}

pub fn holds_source(session: &str, source: &str) -> Option<bool> {
    EPOCHS
        .get(session)
        .map(|epoch| epoch.held.keys().any(|key| key.source == source))
}

pub fn restore(session: &str, root: u64, held: Vec<(BlockKey, u64)>) {
    if EPOCHS.get(session).is_some_and(|epoch| epoch.root >= root) {
        return;
    }
    make_room(session);
    EPOCHS.insert(
        session.to_owned(),
        Epoch {
            root,
            held: held.into_iter().collect(),
        },
    );
}

#[cfg(any(test, feature = "test-seams"))]
pub fn forget(session: &str) {
    EPOCHS.remove(session);
}

#[cfg(test)]
#[path = "held_blocks_tests.rs"]
mod tests;
