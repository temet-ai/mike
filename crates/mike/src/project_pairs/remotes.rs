use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::types::Json;
use uuid::Uuid;

use super::rules::{self, is_worktree_of};
use crate::api::handlers::project_merge_suggest::{self, POINT, QUESTION_SET, SAME};
use crate::llm::decisions::learning::{NewExample, SyncScope, Synced, made_from, origin_there};
use crate::store::persistence::project_merge_candidates::MergeCandidate;
use crate::store::persistence::{PersistError, PersistHandle};

pub(crate) const REMOTE_FOUND: &str = "remote_found_later";
pub(crate) const REMOTE_HIDDEN: &str = "remote_hidden";
const WRITER: &str = "git";
const VERSION: i32 = 1;

#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct Folder {
    pub(crate) location_uuid: Uuid,
    pub(crate) machine_uuid: Uuid,
    pub(crate) own_project: Option<Uuid>,
    pub(crate) owner: Uuid,
    pub(crate) root_path: String,
    pub(crate) display_name: String,
    pub(crate) is_gone: bool,
    pub(crate) origins: Json<BTreeMap<String, DateTime<Utc>>>,
    pub(crate) last_seen: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Remote {
    key: String,
    known_at: DateTime<Utc>,
}

impl Folder {
    fn remotes(&self) -> Vec<Remote> {
        let mut remotes: Vec<Remote> = self
            .origins
            .iter()
            .map(|(key, known_at)| Remote {
                key: key.clone(),
                known_at: *known_at,
            })
            .collect();
        remotes.sort_by(|a, b| (a.known_at, &a.key).cmp(&(b.known_at, &b.key)));
        remotes
    }
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub(crate) struct AskedPair {
    pub(crate) item_key: String,
    pub(crate) group_key: String,
    pub(crate) decided_at: DateTime<Utc>,
    pub(crate) features: Option<Value>,
    pub(crate) did: Option<String>,
}

struct WithRemote<'a> {
    folder: &'a Folder,
    remote: Remote,
}

pub(crate) struct TwoFolders<'a> {
    older: WithRemote<'a>,
    newer: WithRemote<'a>,
    is_same: bool,
}

struct Told {
    is_same: bool,
    remotes: (Remote, Remote),
}

fn repository_name(remote: &str) -> &str {
    remote.rsplit('/').next().unwrap_or(remote)
}

fn is_inside(folder: &str, other: &str) -> bool {
    folder
        .strip_prefix(other.trim_end_matches('/'))
        .is_some_and(|rest| rest.starts_with('/'))
}

fn is_a_checkout_in_the_other(a: &Folder, b: &Folder) -> bool {
    a.machine_uuid == b.machine_uuid
        && !a.is_gone
        && !b.is_gone
        && (is_inside(&a.root_path, &b.root_path) || is_inside(&b.root_path, &a.root_path))
}

fn may_be_renamed(a: &[Remote], b: &[Remote]) -> bool {
    a.iter().any(|one| {
        b.iter()
            .any(|other| repository_name(&one.key) == repository_name(&other.key))
    })
}

fn first_in_both(a: &[Remote], b: &[Remote]) -> Option<(Remote, Remote)> {
    a.iter()
        .filter_map(|one| Some((one, b.iter().find(|other| other.key == one.key)?)))
        .min_by_key(|(one, other)| one.known_at.max(other.known_at))
        .map(|(one, other)| (one.clone(), other.clone()))
}

fn told(a: &Folder, b: &Folder) -> Option<Told> {
    let (of_a, of_b) = (a.remotes(), b.remotes());
    if let Some(remotes) = first_in_both(&of_a, &of_b) {
        return Some(Told {
            is_same: true,
            remotes,
        });
    }
    let are_two =
        is_a_checkout_in_the_other(a, b) && a.owner != b.owner && !may_be_renamed(&of_a, &of_b);
    if !are_two {
        return None;
    }
    Some(Told {
        is_same: false,
        remotes: (of_a.into_iter().next()?, of_b.into_iter().next()?),
    })
}

fn is_settled_by_its_path(a: &Folder, b: &Folder) -> bool {
    a.root_path == b.root_path
        || is_worktree_of(&a.root_path, &b.root_path)
        || is_worktree_of(&b.root_path, &a.root_path)
}

fn in_order<'a>(a: &'a Folder, b: &'a Folder, told: Told) -> TwoFolders<'a> {
    let one = WithRemote {
        folder: a,
        remote: told.remotes.0,
    };
    let other = WithRemote {
        folder: b,
        remote: told.remotes.1,
    };
    let when = |one: &WithRemote<'_>| (one.remote.known_at, one.folder.location_uuid);
    let (older, newer) = if when(&one) <= when(&other) {
        (one, other)
    } else {
        (other, one)
    };
    TwoFolders {
        older,
        newer,
        is_same: told.is_same,
    }
}

pub(crate) fn told_by_git(folders: &[Folder]) -> Vec<TwoFolders<'_>> {
    let mut found = Vec::new();
    for (at, one) in folders.iter().enumerate() {
        for other in &folders[at + 1..] {
            if is_settled_by_its_path(one, other) {
                continue;
            }
            found.extend(told(one, other).map(|told| in_order(one, other, told)));
        }
    }
    found
}

impl TwoFolders<'_> {
    fn known_at(&self) -> DateTime<Utc> {
        self.newer.remote.known_at
    }

    fn pair_key(&self) -> Option<String> {
        let (older, newer) = (
            self.older.folder.own_project?,
            self.newer.folder.own_project?,
        );
        (older != newer).then(|| rules::pair_key(older, newer))
    }

    fn folders_key(&self) -> String {
        let (a, b) = (
            self.older.folder.location_uuid,
            self.newer.folder.location_uuid,
        );
        format!("folders:{}/{}", a.min(b), a.max(b))
    }

    fn item_key(&self) -> String {
        self.pair_key().unwrap_or_else(|| self.folders_key())
    }

    fn as_it_was(&self, one: &WithRemote<'_>, shows_its_remote: bool) -> MergeCandidate {
        let folder = one.folder;
        MergeCandidate {
            id: 0,
            project_uuid: folder.own_project.unwrap_or(folder.location_uuid),
            project_path: folder.root_path.clone(),
            display_name: folder.display_name.clone(),
            last_seen: folder.last_seen.min(self.known_at()),
            origin_urls: shows_its_remote
                .then(|| one.remote.key.clone())
                .into_iter()
                .collect(),
        }
    }

    fn before_git_told(&self) -> (MergeCandidate, MergeCandidate) {
        (
            self.as_it_was(&self.newer, false),
            self.as_it_was(&self.older, true),
        )
    }

    fn family(&self) -> String {
        rules::family(
            &self.as_it_was(&self.newer, true),
            &self.as_it_was(&self.older, true),
        )
    }

    fn origins(&self) -> [Value; 2] {
        [self.older.folder.owner, self.newer.folder.owner]
            .map(|project| origin_there("project", project))
    }

    fn example(&self, source: &str, decided_at: DateTime<Utc>, shown: Shown) -> NewExample {
        NewExample {
            point: POINT.to_owned(),
            variant: QUESTION_SET.to_owned(),
            axis: SAME.to_owned(),
            item_key: self.item_key(),
            group_key: shown.group_key,
            session_id: None,
            decided_at,
            available_at: self.known_at(),
            features: shown.features,
            target: self.is_same.to_string(),
            incumbent: shown.did,
            ask: Some(made_from(shown.ask, self.origins())),
            writer: WRITER.to_owned(),
            source: source.to_owned(),
            source_version: VERSION,
            source_key: self.folders_key(),
        }
    }

    fn with_a_remote_hidden(&self) -> Option<NewExample> {
        let (newer, older) = self.before_git_told();
        if rules::strength(&newer, &older) == 0 {
            return None;
        }
        let shown = Shown {
            group_key: self.family(),
            features: rules::numbers(&newer, &older),
            did: None,
            ask: json!({
                "state": project_merge_suggest::facts(&newer, &older),
                "questions": project_merge_suggest::questions(),
            }),
        };
        Some(self.example(REMOTE_HIDDEN, self.known_at(), shown))
    }

    fn as_asked(&self, asked: &AskedPair) -> Option<NewExample> {
        if asked.decided_at > self.known_at() {
            return None;
        }
        let features = asked.features.clone()?;
        features.as_object().filter(|named| !named.is_empty())?;
        let shown = Shown {
            group_key: asked.group_key.clone(),
            features,
            did: asked.did.clone(),
            ask: json!({}),
        };
        Some(self.example(REMOTE_FOUND, asked.decided_at, shown))
    }
}

struct Shown {
    group_key: String,
    features: Value,
    did: Option<String>,
    ask: Value,
}

pub(crate) fn examples(told: &[TwoFolders<'_>], asked: &[AskedPair]) -> Vec<NewExample> {
    let asked: HashMap<&str, &AskedPair> = asked
        .iter()
        .map(|pair| (pair.item_key.as_str(), pair))
        .collect();
    let mut found: BTreeMap<String, Option<NewExample>> = BTreeMap::new();
    for pair in told {
        let example = match asked.get(pair.item_key().as_str()) {
            Some(asked) => pair.as_asked(asked),
            None => pair.with_a_remote_hidden(),
        };
        let Some(example) = example else {
            continue;
        };
        found
            .entry(example.item_key.clone())
            .and_modify(|kept| {
                if kept
                    .as_ref()
                    .is_some_and(|one| one.target != example.target)
                {
                    *kept = None;
                }
            })
            .or_insert(Some(example));
    }
    found.into_values().flatten().collect()
}

async fn folders(persist: &PersistHandle) -> Result<Vec<Folder>, PersistError> {
    crate::metrics::time_db("project_pair_folders", async {
        Ok(sqlx::query_as(include_str!("folders.sql"))
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

async fn asked_pairs(
    persist: &PersistHandle,
    told: &[TwoFolders<'_>],
) -> Result<Vec<AskedPair>, PersistError> {
    let keys: Vec<String> = told.iter().filter_map(TwoFolders::pair_key).collect();
    crate::metrics::time_db("project_pairs_asked", async {
        Ok(sqlx::query_as(include_str!("asked_pairs.sql"))
            .bind(keys)
            .bind(POINT)
            .bind(QUESTION_SET)
            .bind(SAME)
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

pub(crate) async fn sync(persist: &PersistHandle) -> Result<Synced, PersistError> {
    let folders = folders(persist).await?;
    let told = told_by_git(&folders);
    let asked = asked_pairs(persist, &told).await?;
    let found = examples(&told, &asked);
    let store = crate::llm::decisions::store(persist);
    let mut synced = Synced::default();
    for source in [REMOTE_FOUND, REMOTE_HIDDEN] {
        let of_source: Vec<NewExample> = found
            .iter()
            .filter(|example| example.source == source)
            .cloned()
            .collect();
        let scope = SyncScope {
            point: POINT.to_owned(),
            source: source.to_owned(),
            source_version: VERSION,
            since: DateTime::UNIX_EPOCH,
        };
        synced = synced.and(store.sync_learning_examples(&scope, &of_source).await?);
    }
    Ok(synced)
}

#[cfg(test)]
#[path = "remotes_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "remotes_db_tests.rs"]
mod db_tests;
