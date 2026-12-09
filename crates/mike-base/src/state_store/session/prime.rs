use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use uuid::Uuid;

use super::SessionMemos;
use super::memo::{Memo, Stored};
use crate::lesson_cache::RestoredHoldings;
use crate::state_store::health::note_read_timeout;
use crate::state_store::rows::{MemoKind, RowKey, RowValue};
use crate::store::persistence::PersistError;

#[derive(Debug, Clone, PartialEq)]
pub struct MemoRow {
    pub session: String,
    pub kind: MemoKind,
    pub subkey: String,
    pub value: serde_json::Value,
    pub expires_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionRows {
    pub memos: Vec<MemoRow>,
    pub held: RestoredHoldings,
}

pub trait MemoSource: Send + Sync {
    fn load_session(&self, session: Uuid) -> BoxFuture<'_, Result<SessionRows, PersistError>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Primed {
    Already,
    Loaded,
    TimedOut,
    Failed,
}

impl Primed {
    pub fn known(self) -> bool {
        matches!(self, Primed::Already | Primed::Loaded)
    }
}

impl SessionMemos {
    pub async fn prime(&self, session: &str, budget: Duration) -> Primed {
        if self.is_known(session) {
            return Primed::Already;
        }
        self.load(session, budget, false).await
    }

    pub async fn reload_worker_kinds(&self, session: &str, budget: Duration) -> Primed {
        if self.memory_only(session) {
            return Primed::Already;
        }
        self.load(session, budget, true).await
    }

    async fn load(&self, session: &str, budget: Duration, worker_reload: bool) -> Primed {
        let (Some(source), Ok(uuid)) = (self.source(), session.parse::<Uuid>()) else {
            return Primed::Already;
        };
        match tokio::time::timeout(budget, source.load_session(uuid)).await {
            Err(_) => {
                note_read_timeout("session prime");
                Primed::TimedOut
            }
            Ok(Err(error)) => {
                tracing::warn!(%error, session, "could not read a session's state; reading it as unknown");
                note_read_timeout("session prime");
                Primed::Failed
            }
            Ok(Ok(rows)) => {
                let pending = self.queue.pending_for_session(uuid);
                let memos = overlay(rows.memos, session, pending);
                self.fill(session, memos, worker_reload, true);
                if let Some(holdings) = self.holdings() {
                    holdings.apply_restored(rows.held);
                }
                Primed::Loaded
            }
        }
    }

    pub fn fill_boot(&self, rows: Vec<MemoRow>, primed: &[String], held: RestoredHoldings) {
        let mut by_session: HashMap<String, Vec<MemoRow>> = HashMap::new();
        for row in rows {
            by_session.entry(row.session.clone()).or_default().push(row);
        }
        for session in primed {
            let memos = by_session.remove(session).unwrap_or_default();
            self.fill(session, memos, false, true);
        }
        for (session, memos) in by_session {
            self.fill(&session, memos, false, false);
        }
        if let Some(holdings) = self.holdings() {
            holdings.apply_restored(held);
        }
    }

    fn fill(&self, session: &str, rows: Vec<MemoRow>, worker_reload: bool, mark_primed: bool) {
        let mut inner = self.lock();
        let mut replay = false;
        let mut session_rows = Vec::new();
        for row in rows {
            let memo = Memo {
                value: Stored::Raw(Arc::new(row.value)),
                expires_at: row.expires_at,
            };
            if let Some(at) = row.expires_at {
                inner.expiry.note(at, session, row.kind, &row.subkey);
            }
            if row.kind.boot_complete() {
                inner
                    .boot_complete
                    .entry((session.to_owned(), row.kind))
                    .or_default()
                    .entry(row.subkey)
                    .or_insert(memo);
                continue;
            }
            replay |= row.kind == MemoKind::FilterReplay;
            session_rows.push((row.kind, row.subkey, memo));
        }
        if session_rows.is_empty() && !mark_primed {
            return;
        }
        let evicted = self.entry_mut(&mut inner, session, |entry| {
            if worker_reload {
                entry.memos.retain(|(kind, _), _| !kind.worker_kind());
            }
            for (kind, subkey, memo) in session_rows {
                entry.memos.entry((kind, subkey)).or_insert(memo);
            }
            entry.primed |= mark_primed;
        });
        if replay {
            self.note_replay(&mut inner, session);
        }
        drop(inner);
        self.forget_held(evicted);
    }
}

fn overlay(
    mut rows: Vec<MemoRow>,
    session: &str,
    pending: Vec<(RowKey, RowValue)>,
) -> Vec<MemoRow> {
    for (key, value) in pending {
        let RowKey::SessionMemo { kind, subkey, .. } = key else {
            continue;
        };
        rows.retain(|row| !(row.kind == kind && row.subkey == subkey));
        if let RowValue::Json { value, expires_at } = value {
            rows.push(MemoRow {
                session: session.to_owned(),
                kind,
                subkey,
                value,
                expires_at,
            });
        }
    }
    rows
}
