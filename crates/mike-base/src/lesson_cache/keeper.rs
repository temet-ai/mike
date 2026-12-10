use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use arc_swap::ArcSwap;
use chrono::{DateTime, Utc};
use dashmap::DashMap;
use uuid::Uuid;

pub type KeeperCache = Arc<ArcSwap<KeeperSnapshot>>;
pub type KeeperSeen = Arc<SeenOrds>;

#[derive(Debug, Clone)]
pub struct ThreadEntry {
    pub thread_id: i64,
    pub facts: ThreadFacts,
    pub text: Arc<str>,
    pub content_hash: String,
    pub stale_text: Option<Arc<str>>,
    pub state_at: Option<DateTime<Utc>>,
    pub log: ThreadLog,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThreadLog {
    pub latest_ord: Option<i64>,
    pub writer_ords: BTreeMap<Uuid, i64>,
    pub unattributed_ord: Option<i64>,
}

impl ThreadLog {
    pub fn others_newest(&self, session: Uuid) -> Option<i64> {
        self.writer_ords
            .iter()
            .filter(|(writer, _)| **writer != session)
            .map(|(_, ord)| *ord)
            .chain(self.unattributed_ord)
            .max()
    }

    pub fn has_news_for(&self, session: Uuid, seen: Option<i64>) -> bool {
        let floor = seen.max(self.writer_ords.get(&session).copied());
        match floor {
            None => true,
            Some(floor) => self.others_newest(session).is_some_and(|ord| ord > floor),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ProjectThreads {
    pub threads: Vec<ThreadEntry>,
}

impl ProjectThreads {
    pub fn entry(&self, slug: &str) -> Option<&ThreadEntry> {
        self.threads.iter().find(|entry| entry.facts.slug == slug)
    }

    pub fn facts(&self) -> Vec<ThreadFacts> {
        self.threads
            .iter()
            .map(|entry| entry.facts.clone())
            .collect()
    }
}

#[derive(Debug, Clone, Default)]
pub struct KeeperSnapshot {
    pub generation: i64,
    pub projects: HashMap<i64, Arc<ProjectThreads>>,
    pub loaded: bool,
}

impl KeeperSnapshot {
    pub fn thread_ids(&self) -> BTreeSet<i64> {
        self.projects
            .values()
            .flat_map(|project| project.threads.iter().map(|entry| entry.thread_id))
            .collect()
    }
}

#[derive(Debug, Default)]
pub struct SeenOrds {
    sessions: DashMap<Uuid, BTreeMap<i64, i64>>,
}

impl SeenOrds {
    pub fn of(&self, session: Uuid) -> BTreeMap<i64, i64> {
        self.sessions
            .get(&session)
            .map(|seen| seen.clone())
            .unwrap_or_default()
    }

    pub fn advance(&self, session: Uuid, thread_id: i64, ord: i64) {
        let mut seen = self.sessions.entry(session).or_default();
        let kept = seen.entry(thread_id).or_insert(ord);
        *kept = (*kept).max(ord);
    }

    pub fn keep_threads(&self, open: &BTreeSet<i64>) {
        self.sessions.retain(|_, seen| {
            seen.retain(|thread_id, _| open.contains(thread_id));
            !seen.is_empty()
        });
    }
}

#[derive(Debug, Clone)]
pub struct ThreadFacts {
    pub slug: String,
    pub title: String,
    pub goal: String,
    pub status: String,
    pub branch: Option<String>,
    pub worktree: Option<String>,
    pub last_session_uuid: Option<Uuid>,
    pub last_checkpoint_at: DateTime<Utc>,
    pub linked_sessions: BTreeSet<Uuid>,
    pub checkout_dirs: BTreeSet<String>,
}
