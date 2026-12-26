use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::author::{self, Authorship, FileChange, Window};
use super::author_jev::{self, Facts};
use super::author_ref;
use super::git::Git;
use super::record::{Burst, Changed, Unnamed, Windows};
use super::{Decide, WatchStats};
use crate::change_record::{ChangeKind, ShellRun};
use crate::store::persistence::change_record::EditCall;
use crate::store::persistence::change_record::author_questions::NewAuthorQuestion;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

const LOOKS_APART: u32 = 6;

#[derive(Debug, Clone)]
pub struct AuthorFacts {
    pub candidates: Vec<i64>,
    pub path: String,
    pub calls: Vec<EditCall>,
    pub runs: Arc<Vec<ShellRun>>,
    pub changed: Window,
    pub after_sha: Option<String>,
}

pub struct Look {
    pub who: Authorship,
    pub ask: Option<AuthorFacts>,
}

impl Changed {
    pub fn kind_when(&self, who: &Authorship) -> ChangeKind {
        match self {
            Changed::File { .. } => who.file_kind(),
            Changed::Ref { kind, .. } => *kind,
        }
    }
}

pub async fn shells_of(
    persist: &PersistHandle,
    git: &Git,
    burst: &Burst,
) -> Result<Arc<Vec<ShellRun>>, PersistError> {
    let files = |unnamed: &Unnamed| matches!(unnamed.change, Changed::File { .. });
    if !burst.changes.iter().any(files) {
        return Ok(Arc::default());
    }
    let shells = burst.windows.shells();
    persist
        .fleet()
        .shell_commands_running(git.root(), shells.from, shells.to)
        .await
        .map(Arc::new)
}

fn worth_asking(who: &Authorship, facts: AuthorFacts, ran_git: bool) -> Option<AuthorFacts> {
    let Authorship::Unknown { candidates } = who else {
        return None;
    };
    if candidates.len() < 2 {
        return None;
    }
    let seen = Facts {
        path: &facts.path,
        calls: &facts.calls,
        runs: &facts.runs,
        after: None,
        changed: facts.changed,
    };
    let candidates = author_jev::overlapping(candidates, &seen);
    let evidence = ran_git || author_jev::has_evidence(&candidates, &seen);
    (evidence && !candidates.is_empty()).then_some(AuthorFacts {
        candidates,
        ..facts
    })
}

pub async fn look(
    persist: &PersistHandle,
    git: &Git,
    change: &Changed,
    windows: Windows,
    shells: &Arc<Vec<ShellRun>>,
) -> Result<Look, PersistError> {
    match change {
        Changed::File {
            path,
            before_sha,
            after_sha,
        } => {
            let absolute = git.absolute(path).to_string_lossy().into_owned();
            let changed = FileChange {
                absolute_path: &absolute,
                relative_path: path,
                before_sha: before_sha.as_deref(),
                after_sha: after_sha.as_deref(),
                edit: windows.edits(),
                shell: windows.shells(),
            };
            let (who, calls) = author::of_file_change(persist, git, &changed, shells).await?;
            let facts = AuthorFacts {
                candidates: Vec::new(),
                path: path.clone(),
                calls,
                runs: shells.clone(),
                changed: windows.edits().span(windows.shells()),
                after_sha: after_sha.clone(),
            };
            let ask = worth_asking(&who, facts, false);
            Ok(Look { who, ask })
        }
        Changed::Ref {
            seat,
            moved,
            marked,
            ..
        } => {
            if let Some(who) = author::of_seat(persist, *seat).await? {
                return Ok(Look { who, ask: None });
            }
            let found = author_ref::of_ref_move(persist, git, moved, windows.shells()).await?;
            let facts = AuthorFacts {
                candidates: Vec::new(),
                path: git.root().to_owned(),
                calls: Vec::new(),
                runs: Arc::new(found.runs),
                changed: windows.shells(),
                after_sha: None,
            };
            let (who, ran_git) = if marked.is_empty() {
                (found.who, found.ran_git)
            } else {
                let candidates = marked.clone();
                (Authorship::Unknown { candidates }, true)
            };
            let ask = worth_asking(&who, facts, ran_git);
            Ok(Look { who, ask })
        }
    }
}

struct Due {
    at: Instant,
    burst: Burst,
    second: bool,
}

pub struct Namer {
    persist: PersistHandle,
    git: Git,
    decide: Decide,
    stats: Arc<WatchStats>,
    delay: Duration,
    bursts: mpsc::UnboundedReceiver<Burst>,
    due: VecDeque<Due>,
}

impl Namer {
    pub fn new(
        persist: PersistHandle,
        root: &str,
        decide: Decide,
        stats: Arc<WatchStats>,
        delay: Duration,
        bursts: mpsc::UnboundedReceiver<Burst>,
    ) -> Self {
        Self {
            persist,
            git: Git::new(root),
            decide,
            stats,
            delay,
            bursts,
            due: VecDeque::new(),
        }
    }

    pub async fn run(mut self, stopped: CancellationToken) {
        loop {
            let next = self.due.front().map(|due| due.at);
            tokio::select! {
                () = stopped.cancelled() => break,
                burst = self.bursts.recv() => match burst {
                    Some(burst) => self.schedule(self.delay, burst, false),
                    None => break,
                },
                () = sleep_until(next) => self.name_due(&stopped).await,
            }
        }
    }

    fn schedule(&mut self, after: Duration, burst: Burst, second: bool) {
        if burst.changes.is_empty() {
            return;
        }
        let at = Instant::now() + after;
        self.due.push_back(Due { at, burst, second });
        self.due.make_contiguous().sort_by_key(|due| due.at);
    }

    async fn name_due(&mut self, stopped: &CancellationToken) {
        let Some(due) = self.due.pop_front() else {
            return;
        };
        if due.second && self.stats.retries_held.load(Ordering::Acquire) {
            self.schedule(self.delay, due.burst, true);
            return;
        }
        match self.name(&due, stopped).await {
            Ok(again) => {
                let burst = Burst {
                    windows: due.burst.windows,
                    changes: again,
                };
                self.schedule(self.delay * LOOKS_APART, burst, true);
            }
            Err(err) => {
                tracing::warn!(root = %self.git.root(), error = %err, "change record: the running commands could not be read, so no author was named");
            }
        }
        self.stats
            .authors_named
            .fetch_add(due.burst.changes.len() as u64, Ordering::AcqRel);
    }

    async fn name(
        &self,
        due: &Due,
        stopped: &CancellationToken,
    ) -> Result<Vec<Unnamed>, PersistError> {
        let shells = shells_of(&self.persist, &self.git, &due.burst).await?;
        let mut again = Vec::new();
        for unnamed in &due.burst.changes {
            if stopped.is_cancelled() {
                break;
            }
            match self.name_one(unnamed, due.burst.windows, &shells).await {
                Ok(true) => {}
                Ok(false) if due.second => {}
                Ok(false) => again.push(unnamed.clone()),
                Err(err) => {
                    tracing::warn!(root = %self.git.root(), error = %err, "change record: an author could not be named");
                }
            }
        }
        Ok(again)
    }

    async fn name_one(
        &self,
        unnamed: &Unnamed,
        windows: Windows,
        shells: &Arc<Vec<ShellRun>>,
    ) -> Result<bool, PersistError> {
        let look = look(&self.persist, &self.git, &unnamed.change, windows, shells).await?;
        let kind = unnamed.change.kind_when(&look.who);
        let machine = self.persist.host_machine();
        if let (Some(_), Some(machine)) = (&look.ask, machine)
            && (self.decide)().is_some()
        {
            let wait = chrono::Duration::from_std(self.delay * LOOKS_APART).unwrap_or_default();
            self.persist
                .fleet()
                .mark_change_unanswered(&NewAuthorQuestion {
                    change_event_id: unnamed.id,
                    kind,
                    detail: &look.who.unanswered(),
                    machine,
                    edits_from: windows.edits_from,
                    shells_from: windows.shells_from,
                    changed_at: windows.changed_at,
                    ask_after: windows.changed_at + wait,
                })
                .await?;
            return Ok(true);
        }
        self.persist
            .fleet()
            .update_change_author(unnamed.id, look.who.session(), kind, &look.who.detail())
            .await?;
        Ok(look.who.settles(&unnamed.change))
    }
}

impl Authorship {
    fn settles(&self, change: &Changed) -> bool {
        matches!(change, Changed::Ref { .. })
            || matches!(
                self,
                Authorship::Edit { .. }
                    | Authorship::Shell {
                        named_by: Some(_),
                        ..
                    }
            )
    }
}

async fn sleep_until(due: Option<Instant>) {
    match due {
        Some(due) => tokio::time::sleep_until(due).await,
        None => std::future::pending().await,
    }
}
