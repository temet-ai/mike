use std::collections::HashMap;
use std::sync::Arc;

use arc_swap::ArcSwap;

use chrono::{DateTime, Utc};
use std::collections::BTreeSet;
use uuid::Uuid;

pub type KeeperCache = Arc<ArcSwap<KeeperSnapshot>>;

#[derive(Debug, Clone)]
pub struct ThreadEntry {
    pub thread_id: i64,
    pub facts: ThreadFacts,
    pub text: Arc<str>,
    pub content_hash: String,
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
