mod bounds;
mod memo;
mod prime;

use std::any::Any;
use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError, RwLock};

use chrono::{DateTime, Utc};
use lru::LruCache;
use serde::Serialize;
use serde::de::DeserializeOwned;
use uuid::Uuid;

use super::queue::{WriteQueue, queue};
use super::rows::{MemoKind, RowKey, RowValue};
use crate::lesson_cache::{LessonRelevance, SessionHoldings};

pub use memo::{MemoView, Read};
pub use prime::{MemoRow, MemoSource, Primed, SessionRows};

pub const SESSION_CAPACITY: usize = 16_384;
pub const REPLAY_CAPACITY: usize = 256;

use memo::{Memo, Stored};

#[derive(Default)]
struct Session {
    primed: bool,
    memos: HashMap<(MemoKind, String), Memo>,
}

struct Inner {
    sessions: LruCache<String, Session>,
    boot_complete: HashMap<(String, MemoKind), HashMap<String, Memo>>,
    expiry: bounds::Expiry,
    replays: LruCache<String, ()>,
}

pub struct SessionMemos {
    inner: Mutex<Inner>,
    source: RwLock<Option<Arc<dyn MemoSource>>>,
    relevance: OnceLock<Arc<LessonRelevance>>,
    queue: Arc<WriteQueue>,
}

static MEMOS: LazyLock<SessionMemos> =
    LazyLock::new(|| SessionMemos::new(SESSION_CAPACITY, REPLAY_CAPACITY, queue().clone()));

pub fn session_memos() -> &'static SessionMemos {
    &MEMOS
}

impl SessionMemos {
    pub fn new(capacity: usize, replay_capacity: usize, queue: Arc<WriteQueue>) -> Self {
        Self {
            inner: Mutex::new(Inner {
                sessions: LruCache::new(non_zero(capacity)),
                boot_complete: HashMap::new(),
                expiry: bounds::Expiry::default(),
                replays: LruCache::new(non_zero(replay_capacity)),
            }),
            source: RwLock::new(None),
            relevance: OnceLock::new(),
            queue,
        }
    }

    pub fn install_source(&self, source: Arc<dyn MemoSource>) {
        *self.source.write().unwrap_or_else(PoisonError::into_inner) = Some(source);
    }

    pub fn install_relevance(&self, relevance: Arc<LessonRelevance>) {
        let _ = self.relevance.set(relevance);
    }

    pub fn holdings(&self) -> Option<&SessionHoldings> {
        self.relevance.get().map(|relevance| relevance.holdings())
    }

    fn source(&self) -> Option<Arc<dyn MemoSource>> {
        self.source
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn is_known(&self, session: &str) -> bool {
        if self.memory_only(session) {
            return true;
        }
        self.lock()
            .sessions
            .peek(session)
            .is_some_and(|entry| entry.primed)
    }

    fn memory_only(&self, session: &str) -> bool {
        self.source().is_none() || session.parse::<Uuid>().is_err()
    }

    pub fn get<T>(&self, session: &str, kind: MemoKind, subkey: &str) -> Read<Arc<T>>
    where
        T: DeserializeOwned + Send + Sync + 'static,
    {
        let memory_only = self.memory_only(session);
        let now = Utc::now();
        let mut inner = self.lock();
        if kind.boot_complete() {
            let found = inner
                .boot_complete
                .get_mut(&(session.to_owned(), kind))
                .and_then(|memos| memo::live(memos, subkey, now));
            return Read::Known(found.and_then(|memo| memo::decode_in(memo)));
        }
        let Some(entry) = inner.sessions.get_mut(session) else {
            return if memory_only {
                Read::Known(None)
            } else {
                Read::Unknown
            };
        };
        let key = (kind, subkey.to_owned());
        if let Some(memo) = entry.memos.get_mut(&key) {
            if memo.expired(now) {
                entry.memos.remove(&key);
            } else {
                return Read::Known(memo::decode_in(memo));
            }
        }
        if entry.primed || memory_only {
            Read::Known(None)
        } else {
            Read::Unknown
        }
    }

    pub fn entries<T>(&self, session: &str, kind: MemoKind) -> Read<Vec<(String, Arc<T>)>>
    where
        T: DeserializeOwned + Send + Sync + 'static,
    {
        let memory_only = self.memory_only(session);
        let now = Utc::now();
        let mut inner = self.lock();
        if kind.boot_complete() {
            let list = inner
                .boot_complete
                .get_mut(&(session.to_owned(), kind))
                .map(|memos| memo::decode_all(memos.iter_mut(), now))
                .unwrap_or_default();
            return Read::Known(Some(list));
        }
        match inner.sessions.get_mut(session) {
            Some(entry) if entry.primed || memory_only => Read::Known(Some(memo::decode_all(
                entry
                    .memos
                    .iter_mut()
                    .filter(|((k, _), _)| *k == kind)
                    .map(|((_, subkey), memo)| (subkey, memo)),
                now,
            ))),
            None if memory_only => Read::Known(Some(Vec::new())),
            _ => Read::Unknown,
        }
    }

    pub fn put<T>(
        &self,
        session: &str,
        kind: MemoKind,
        subkey: &str,
        value: T,
        expires_at: Option<DateTime<Utc>>,
    ) where
        T: Serialize + Send + Sync + 'static,
    {
        let json = serde_json::to_value(&value).ok();
        let memo = Memo {
            value: Stored::Decoded(Arc::new(value) as Arc<dyn Any + Send + Sync>),
            expires_at,
        };
        self.insert(session, kind, subkey, memo);
        if let (Some(json), Ok(uuid)) = (json, session.parse::<Uuid>()) {
            self.queue.put(
                RowKey::SessionMemo {
                    session: uuid,
                    kind,
                    subkey: subkey.to_owned(),
                },
                RowValue::Json {
                    value: json,
                    expires_at,
                },
            );
        }
    }

    pub fn delete(&self, session: &str, kind: MemoKind, subkey: &str) {
        {
            let mut inner = self.lock();
            if kind.boot_complete() {
                if let Some(memos) = inner.boot_complete.get_mut(&(session.to_owned(), kind)) {
                    memos.remove(subkey);
                }
            } else if let Some(entry) = inner.sessions.get_mut(session) {
                entry.memos.remove(&(kind, subkey.to_owned()));
            }
        }
        if let Ok(uuid) = session.parse::<Uuid>() {
            self.queue.put(
                RowKey::SessionMemo {
                    session: uuid,
                    kind,
                    subkey: subkey.to_owned(),
                },
                RowValue::Delete,
            );
        }
    }

    fn insert(&self, session: &str, kind: MemoKind, subkey: &str, memo: Memo) {
        let expires_at = memo.expires_at;
        let mut inner = self.lock();
        if let Some(at) = expires_at {
            inner.expiry.note(at, session, kind, subkey);
        }
        if kind.boot_complete() {
            inner
                .boot_complete
                .entry((session.to_owned(), kind))
                .or_default()
                .insert(subkey.to_owned(), memo);
            return;
        }
        let evicted = self.entry_mut(&mut inner, session, |entry| {
            entry.memos.insert((kind, subkey.to_owned()), memo);
        });
        if kind == MemoKind::FilterReplay {
            self.note_replay(&mut inner, session);
        }
        drop(inner);
        self.forget_held(evicted);
    }

    fn entry_mut(
        &self,
        inner: &mut Inner,
        session: &str,
        change: impl FnOnce(&mut Session),
    ) -> Option<String> {
        if let Some(entry) = inner.sessions.get_mut(session) {
            change(entry);
            return None;
        }
        let mut entry = Session::default();
        change(&mut entry);
        let evicted = inner.sessions.push(session.to_owned(), entry);
        evicted.filter(|(key, _)| key != session).map(|(key, _)| {
            inner.replays.pop(&key);
            key
        })
    }

    fn forget_held(&self, evicted: Option<String>) {
        if let (Some(session), Some(holdings)) = (evicted, self.holdings()) {
            holdings.forget(&session);
        }
    }

    pub fn drop_expired(&self, now: DateTime<Utc>) {
        let mut inner = self.lock();
        for (session, kind, subkey) in inner.expiry.due(now) {
            if kind.boot_complete() {
                if let Some(memos) = inner.boot_complete.get_mut(&(session.clone(), kind))
                    && memos.get(&subkey).is_some_and(|memo| memo.expired(now))
                {
                    memos.remove(&subkey);
                }
                continue;
            }
            if let Some(entry) = inner.sessions.peek_mut(&session) {
                let key = (kind, subkey);
                if entry.memos.get(&key).is_some_and(|memo| memo.expired(now)) {
                    entry.memos.remove(&key);
                }
            }
        }
    }

    #[cfg(test)]
    pub fn memo_count(&self) -> usize {
        let inner = self.lock();
        inner
            .sessions
            .iter()
            .map(|(_, entry)| entry.memos.len())
            .sum::<usize>()
            + inner
                .boot_complete
                .values()
                .map(HashMap::len)
                .sum::<usize>()
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub fn forget_all(&self) {
        let mut inner = self.lock();
        inner.sessions.clear();
        inner.boot_complete.clear();
        inner.replays.clear();
        inner.expiry = bounds::Expiry::default();
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn non_zero(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n.max(1)).unwrap_or(NonZeroUsize::MIN)
}

#[cfg(test)]
#[path = "../session_tests.rs"]
mod session_tests;
