use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use arc_swap::ArcSwap;
use chrono::{DateTime, Utc};
use uuid::Uuid;

pub type KeeperCache = Arc<ArcSwap<KeeperSnapshot>>;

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
    pub closed: Vec<String>,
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
    pub fn threads_for(&self, project_id: i64, session: Uuid) -> Option<Cow<'_, ProjectThreads>> {
        let own = self.projects.get(&project_id).map(Arc::as_ref);
        let elsewhere: Vec<ThreadEntry> = self
            .projects
            .iter()
            .filter(|(id, _)| **id != project_id)
            .flat_map(|(_, project)| &project.threads)
            .filter(|entry| entry.facts.is_of(session))
            .filter(|entry| own.is_none_or(|own| own.entry(&entry.facts.slug).is_none()))
            .cloned()
            .collect();
        if elsewhere.is_empty() {
            return own.map(Cow::Borrowed);
        }
        let mut threads = own.cloned().unwrap_or_default();
        for entry in elsewhere {
            if threads.entry(&entry.facts.slug).is_none() {
                threads.threads.push(entry);
            }
        }
        Some(Cow::Owned(threads))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GoalEnd {
    pub earliest: DateTime<Utc>,
    pub latest: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct ThreadFacts {
    pub slug: String,
    pub title: String,
    pub goal: String,
    pub goal_ends_at: Option<GoalEnd>,
    pub status: String,
    pub branch: Option<String>,
    pub worktree: Option<String>,
    pub last_session_uuid: Option<Uuid>,
    pub last_checkpoint_at: DateTime<Utc>,
    pub linked_sessions: BTreeSet<Uuid>,
    pub checkout_dirs: BTreeSet<String>,
}

impl ThreadFacts {
    pub fn is_past_its_end(&self, now: DateTime<Utc>) -> bool {
        self.goal_ends_at
            .is_some_and(|end| end.latest <= now && self.last_checkpoint_at <= end.earliest)
    }

    pub fn is_of(&self, session: Uuid) -> bool {
        self.linked_sessions.contains(&session) || self.last_session_uuid == Some(session)
    }
}
