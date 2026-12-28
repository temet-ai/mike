use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use serde_json::json;

use super::author::Window;
use super::author_ref::{Moved, Worktree};
use super::git::Git;
use super::refs::{self, RefMove};
use super::tree::FileDelta;
use crate::change_record::placed::Placed;
use crate::change_record::{ChangeKind, NewChangeEvent};
use crate::store::persistence::PersistHandle;

#[derive(Debug, Clone)]
pub struct Checkout {
    pub root: String,
    pub project_id: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Notification,
    Backstop,
}

impl Source {
    fn as_str(self) -> &'static str {
        match self {
            Source::Notification => "notification",
            Source::Backstop => "backstop",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Windows {
    pub edits_from: DateTime<Utc>,
    pub shells_from: DateTime<Utc>,
    pub changed_at: DateTime<Utc>,
}

impl Windows {
    pub fn of_files(at: DateTime<Utc>, looked_back: Duration, edit_window: Duration) -> Self {
        Self {
            edits_from: at - edit_window - looked_back,
            shells_from: at - looked_back,
            changed_at: at,
        }
    }

    pub fn of_refs(at: DateTime<Utc>, looked_back: Duration) -> Self {
        Self::of_files(at, looked_back, Duration::zero())
    }

    pub fn edits(&self) -> Window {
        Window {
            from: self.edits_from,
            to: self.changed_at,
        }
    }

    pub fn shells(&self) -> Window {
        Window {
            from: self.shells_from,
            to: self.changed_at,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Unnamed {
    pub id: i64,
    pub change: Changed,
    pub owner: Option<i64>,
}

#[derive(Debug, Clone)]
pub enum Changed {
    File {
        path: String,
        before_sha: Option<String>,
        after_sha: Option<String>,
    },
    Ref {
        kind: ChangeKind,
        seat: Option<uuid::Uuid>,
        moved: Moved,
        worktrees: Option<Arc<Vec<Worktree>>>,
    },
}

#[derive(Debug, Clone)]
pub struct Burst {
    pub windows: Windows,
    pub placed: Placed,
    pub changes: Vec<Unnamed>,
}

impl Burst {
    pub fn of(&self, changes: Vec<Unnamed>) -> Self {
        Self {
            windows: self.windows,
            placed: self.placed.clone(),
            changes,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RefFacts {
    pub seat: Option<uuid::Uuid>,
    pub moved: Moved,
    pub worktrees: Option<Arc<Vec<Worktree>>>,
}

#[derive(Debug, Clone)]
pub struct Moment {
    pub windows: Windows,
    pub placed: Placed,
    pub machine: Option<uuid::Uuid>,
}

impl Moment {
    pub fn naming(&self) -> serde_json::Value {
        let looked_back = self.windows.changed_at - self.windows.shells_from;
        json!({
            "looked_back_ms": looked_back.num_milliseconds(),
            "machine": self.machine,
            "folders": self.placed.by_folder(),
        })
    }

    pub fn burst(self, changes: Vec<Unnamed>) -> Burst {
        Burst {
            windows: self.windows,
            placed: self.placed,
            changes,
        }
    }
}

pub fn file_events(
    checkout: &Checkout,
    deltas: &[FileDelta],
    moment: &Moment,
    source: Source,
) -> Vec<NewChangeEvent> {
    let naming = moment.naming();
    deltas
        .iter()
        .map(|d| NewChangeEvent {
            project_id: checkout.project_id,
            checkout: checkout.root.clone(),
            at: moment.windows.changed_at,
            kind: ChangeKind::ShellChange,
            session_id: None,
            run_id: None,
            task: None,
            paths: vec![d.path.clone()],
            subject: format!("{} {}", d.change.as_str(), d.path),
            detail: json!({"change": d.change.as_str(), "seen_by": source.as_str(), "author": "pending", "naming": naming}),
            before_sha: d.before_sha.clone(),
            after_sha: d.after_sha.clone(),
        })
        .collect()
}

pub fn file_unnamed(ids: &[i64], deltas: &[FileDelta]) -> Vec<Unnamed> {
    ids.iter()
        .zip(deltas)
        .map(|(id, d)| Unnamed {
            id: *id,
            change: Changed::File {
                path: d.path.clone(),
                before_sha: d.before_sha.clone(),
                after_sha: d.after_sha.clone(),
            },
            owner: None,
        })
        .collect()
}

pub fn moved_by(movement: &RefMove) -> Moved {
    match movement {
        RefMove::Commit { branch, .. } => Moved::Branch(branch.clone()),
        RefMove::Push { new, .. } => Moved::Remote { tip: new.clone() },
    }
}

pub async fn ref_events(
    (persist, git): (&PersistHandle, &Git),
    checkout: &Checkout,
    (moves, worktrees): (&[RefMove], Option<&Arc<Vec<Worktree>>>),
    moment: &Moment,
) -> (Vec<NewChangeEvent>, Vec<RefFacts>) {
    let at = moment.windows.changed_at;
    let mut events = Vec::new();
    let mut facts = Vec::new();
    for movement in moves {
        let built = match movement {
            RefMove::Commit { sha, branch } => {
                commit_event((persist, git), checkout, sha, branch, at).await
            }
            RefMove::Push {
                remote_ref,
                old,
                new,
            } => {
                push_event(
                    (persist, git),
                    checkout,
                    remote_ref,
                    old.as_deref(),
                    new,
                    at,
                )
                .await
            }
        };
        match built {
            Ok((mut event, seat)) => {
                let mut naming = moment.naming();
                naming["seat"] = json!(seat);
                naming["worktrees"] = json!(worktrees.map(|trees| trees.as_slice()));
                event.detail["naming"] = naming;
                events.push(event);
                facts.push(RefFacts {
                    seat,
                    moved: moved_by(movement),
                    worktrees: worktrees.cloned(),
                });
            }
            Err(err) => {
                tracing::warn!(root = %checkout.root, error = %err, "change record: a ref move could not be read")
            }
        }
    }
    (events, facts)
}

async fn commit_event(
    (persist, git): (&PersistHandle, &Git),
    checkout: &Checkout,
    sha: &str,
    branch: &str,
    at: DateTime<Utc>,
) -> Result<(NewChangeEvent, Option<uuid::Uuid>), super::git::GitError> {
    let facts = refs::commit_facts(git, sha).await?;
    let event = NewChangeEvent {
        project_id: checkout.project_id,
        checkout: checkout.root.clone(),
        at,
        kind: ChangeKind::Commit,
        session_id: None,
        run_id: None,
        task: None,
        paths: facts.paths,
        subject: facts.subject,
        detail: json!({
            "sha": sha,
            "branch": branch,
            "committed_at": facts.committed_at,
            "author": "pending",
        }),
        before_sha: None,
        after_sha: None,
    };
    Ok((event, refs::commit_seat(persist, git, sha).await))
}

async fn push_event(
    (persist, git): (&PersistHandle, &Git),
    checkout: &Checkout,
    remote_ref: &str,
    old: Option<&str>,
    new: &str,
    at: DateTime<Utc>,
) -> Result<(NewChangeEvent, Option<uuid::Uuid>), super::git::GitError> {
    let paths = refs::pushed_paths(git, old, new).await?;
    let seat = refs::pushed_seat(persist, git, old, new).await;
    let short = new.get(..12).unwrap_or(new);
    let event = NewChangeEvent {
        project_id: checkout.project_id,
        checkout: checkout.root.clone(),
        at,
        kind: ChangeKind::Push,
        session_id: None,
        run_id: None,
        task: None,
        paths,
        subject: format!("{remote_ref} moved to {short}"),
        detail: json!({"ref": remote_ref, "old": old, "new": new, "author": "pending"}),
        before_sha: None,
        after_sha: None,
    };
    Ok((event, seat))
}

pub fn ref_unnamed(ids: &[i64], events: &[NewChangeEvent], facts: &[RefFacts]) -> Vec<Unnamed> {
    ids.iter()
        .zip(events)
        .zip(facts)
        .map(|((id, event), facts)| Unnamed {
            id: *id,
            change: Changed::Ref {
                kind: event.kind,
                seat: facts.seat,
                moved: facts.moved.clone(),
                worktrees: facts.worktrees.clone(),
            },
            owner: None,
        })
        .collect()
}
