use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::json;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::author::{self, Authorship, FileChange, Window};
use super::author_git::{self, Brought};
use super::author_jev::{self, Facts};
use super::author_ref::{self, Moved};
use super::git::Git;
use super::record::{Burst, Changed, Moment, Unnamed};
use super::waiting::bursts;
use super::{Decide, WatchStats};
use crate::change_record::{ChangeKind, ShellRun};
use crate::llm::decisions::trace;
use crate::store::persistence::change_record::EditCall;
use crate::store::persistence::change_record::author_questions::NewAuthorQuestion;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

const LOOKS_APART: u32 = 6;
const MOST_FAILURES: u32 = 5;
const ASKED: &str = "asked";

#[derive(Debug, Clone)]
pub struct AuthorFacts {
    pub candidates: Vec<i64>,
    pub path: String,
    pub calls: Vec<EditCall>,
    pub runs: Arc<Vec<ShellRun>>,
    pub changed: Window,
    pub before_sha: Option<String>,
    pub after_sha: Option<String>,
}

pub struct Look {
    pub who: Authorship,
    pub ask: Option<AuthorFacts>,
    pub proven: Option<AuthorFacts>,
}

impl From<Authorship> for Look {
    fn from(who: Authorship) -> Self {
        Self {
            who,
            ask: None,
            proven: None,
        }
    }
}

impl Changed {
    pub fn kind_when(&self, who: &Authorship) -> ChangeKind {
        match self {
            Changed::File { .. } => who.file_kind(),
            Changed::Ref { kind, .. } => *kind,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Around {
    pub shells: Arc<Vec<ShellRun>>,
    pub brought: Vec<Brought>,
}

pub async fn around(
    persist: &PersistHandle,
    git: &Git,
    burst: &Burst,
) -> Result<Around, PersistError> {
    let files = |unnamed: &Unnamed| matches!(unnamed.change, Changed::File { .. });
    if !burst.changes.iter().any(files) {
        return Ok(Around::default());
    }
    let shells = burst.windows.shells();
    let shells = persist
        .fleet()
        .shell_commands_running(git.root(), shells.from, shells.to, &burst.placed)
        .await?;
    Ok(Around {
        shells: Arc::new(shells),
        brought: author_git::brought_in(persist, git, burst).await?,
    })
}

fn worth_asking(who: &Authorship, facts: AuthorFacts) -> Option<AuthorFacts> {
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
    (author_jev::has_evidence(&candidates, &seen) && !candidates.is_empty()).then_some(
        AuthorFacts {
            candidates,
            ..facts
        },
    )
}

pub async fn look(
    persist: &PersistHandle,
    git: &Git,
    unnamed: &Unnamed,
    burst: &Burst,
    around: &Around,
) -> Result<Look, PersistError> {
    let (windows, placed) = (burst.windows, &burst.placed);
    let shells = &around.shells;
    match &unnamed.change {
        Changed::File {
            path,
            before_sha,
            after_sha,
        } => {
            if let Some(one) = author_git::found(&around.brought, path, after_sha.as_deref()) {
                let who = Authorship::Brought {
                    commit: one.commit.clone(),
                    by: Box::new(one.who.clone()),
                };
                return Ok(who.into());
            }
            let absolute = git.absolute(path).to_string_lossy().into_owned();
            let changed = FileChange {
                absolute_path: &absolute,
                relative_path: path,
                before_sha: before_sha.as_deref(),
                after_sha: after_sha.as_deref(),
                edit: windows.edits(),
                shell: windows.shells(),
                placed,
                owner_then: unnamed.owner,
            };
            let (who, calls) = author::of_file_change(persist, git, &changed, shells).await?;
            let facts = AuthorFacts {
                candidates: Vec::new(),
                path: path.clone(),
                calls,
                runs: shells.clone(),
                changed: windows.edits().span(windows.shells()),
                before_sha: before_sha.clone(),
                after_sha: after_sha.clone(),
            };
            if who.stands_in_its_text() {
                return Ok(Look {
                    proven: Some(facts),
                    ..who.into()
                });
            }
            let ask = worth_asking(&who, facts);
            Ok(Look { ask, ..who.into() })
        }
        Changed::Ref {
            seat,
            moved,
            worktrees,
            ..
        } => {
            if let Some(who) = author::of_seat(persist, *seat).await? {
                return Ok(who.into());
            }
            let during = windows.shells();
            if let Moved::Remote { tip } = moved
                && let Some(who) = author_ref::proven_pusher(persist, tip, during).await?
            {
                return Ok(who.into());
            }
            let then = worktrees.as_ref().map(|trees| trees.as_slice());
            let who =
                author_ref::of_ref_move(persist, git.root(), (moved, then), during, placed).await?;
            Ok(who.into())
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Try {
    second: bool,
    failures: u32,
}

struct Due {
    at: Instant,
    burst: Burst,
    this: Try,
}

#[derive(Default)]
struct Named {
    again: Vec<Unnamed>,
    failed: Vec<Unnamed>,
}

impl Named {
    fn take_in(&mut self, unnamed: &Unnamed, finished: Result<bool, ()>) {
        match finished {
            Ok(true) => {}
            Ok(false) => self.again.push(unnamed.clone()),
            Err(()) => self.failed.push(unnamed.clone()),
        }
    }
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
                    Some(burst) => self.schedule(self.delay, burst, Try::default()),
                    None => break,
                },
                () = sleep_until(next) => self.name_due(&stopped).await,
            }
        }
    }

    pub async fn take_up_unfinished(&mut self, edit_window: Duration) {
        let edit_window = i64::try_from(edit_window.as_millis()).unwrap_or(i64::MAX);
        let machine = self.persist.host_machine();
        let left = self
            .persist
            .fleet()
            .unfinished_changes(self.git.root(), machine, edit_window, Utc::now())
            .await;
        match left {
            Ok(rows) => {
                for waiting in bursts(&rows) {
                    self.schedule(self.delay, waiting.burst, Try::default());
                }
            }
            Err(err) => {
                tracing::warn!(root = %self.git.root(), error = %err, "change record: the changes left without an author could not be read");
            }
        }
    }

    fn schedule(&mut self, after: Duration, burst: Burst, this: Try) {
        if burst.changes.is_empty() {
            return;
        }
        let at = Instant::now() + after;
        self.due.push_back(Due { at, burst, this });
        self.due.make_contiguous().sort_by_key(|due| due.at);
    }

    async fn name_due(&mut self, stopped: &CancellationToken) {
        let Some(Due { burst, this, .. }) = self.due.pop_front() else {
            return;
        };
        if this.second && self.stats.retries_held.load(Ordering::Acquire) {
            self.schedule(self.delay, burst, this);
            return;
        }
        let Named { again, failed } = self.name(&burst, this, stopped).await;
        let apart = self.delay * LOOKS_APART;
        let second = Try {
            second: true,
            failures: 0,
        };
        self.schedule(apart, burst.of(again), second);
        if this.failures < MOST_FAILURES {
            let retry = Try {
                failures: this.failures + 1,
                ..this
            };
            let mut failed = burst.of(failed);
            failed.placed.late |= this.failures > 0;
            self.schedule(apart * (1 << this.failures), failed, retry);
        }
        self.stats
            .authors_named
            .fetch_add(burst.changes.len() as u64, Ordering::AcqRel);
    }

    async fn name(&self, burst: &Burst, this: Try, stopped: &CancellationToken) -> Named {
        let around = match around(&self.persist, &self.git, burst).await {
            Ok(around) => around,
            Err(err) => {
                self.look_failed(&err);
                return Named {
                    failed: burst.changes.clone(),
                    ..Named::default()
                };
            }
        };
        let mut named = Named::default();
        let mut settled = BTreeMap::new();
        for unnamed in &burst.changes {
            if stopped.is_cancelled() {
                break;
            }
            let looked = self.name_one(unnamed, burst, this, &around).await;
            if let Ok(Some(by)) = looked
                && by != ASKED
            {
                *settled.entry(by).or_insert(0) += 1;
            }
            let finished = looked.map(|by| by.is_some());
            named.take_in(unnamed, finished.map_err(|err| self.look_failed(&err)));
        }
        if (self.decide)().is_some() {
            for (by, times) in settled {
                trace::passed_over(&self.persist, author_jev::POINT, by, times);
            }
        }
        named
    }

    fn look_failed(&self, err: &PersistError) {
        tracing::warn!(root = %self.git.root(), error = %err, "change record: a look for an author failed and is tried again");
    }

    async fn name_one(
        &self,
        unnamed: &Unnamed,
        burst: &Burst,
        this: Try,
        around: &Around,
    ) -> Result<Option<&'static str>, PersistError> {
        let look = look(&self.persist, &self.git, unnamed, burst, around).await?;
        let windows = burst.windows;
        let kind = unnamed.change.kind_when(&look.who);
        let machine = self.persist.host_machine();
        if let (Some(facts), Some(machine)) = (&look.ask, machine)
            && (self.decide)().is_some()
        {
            let mut detail = look.who.unanswered();
            detail["folders"] = burst.placed.counting(&facts.runs).by_folder();
            let wait = chrono::Duration::from_std(self.delay * LOOKS_APART).unwrap_or_default();
            self.persist
                .fleet()
                .mark_change_unanswered(&NewAuthorQuestion {
                    change_event_id: unnamed.id,
                    kind,
                    detail: &detail,
                    machine,
                    edits_from: windows.edits_from,
                    shells_from: windows.shells_from,
                    changed_at: windows.changed_at,
                    ask_after: windows.changed_at + wait,
                })
                .await?;
            return Ok(Some(ASKED));
        }
        let finished = this.second
            || look
                .who
                .settles(&unnamed.change, windows.changed_at, Utc::now());
        let mut detail = look.who.detail();
        if !finished {
            let moment = Moment {
                windows,
                placed: burst.placed.counting(&around.shells),
                machine,
            };
            detail["naming"] = moment.naming();
            if let Changed::Ref {
                seat, worktrees, ..
            } = &unnamed.change
            {
                detail["naming"]["seat"] = json!(seat);
                detail["naming"]["worktrees"] =
                    json!(worktrees.as_ref().map(|trees| trees.as_slice()));
            }
            if let Authorship::Owner { session } = look.who {
                detail["naming"]["owner"] = session.into();
            }
        }
        self.persist
            .fleet()
            .update_change_author(unnamed.id, look.who.session(), kind, &detail)
            .await?;
        Ok(finished.then(|| look.who.settled_by()))
    }
}

impl Authorship {
    fn stands_in_its_text(&self) -> bool {
        matches!(
            self,
            Authorship::Proven { .. }
                | Authorship::Edit {
                    content_verified: true,
                    ..
                }
        )
    }

    fn settled_by(&self) -> &'static str {
        match self {
            Authorship::Edit { .. } => "edit_call",
            Authorship::Proven { by, .. } => by.as_str(),
            Authorship::Brought { .. } => "brought_by_git",
            Authorship::Seat { .. } => "seat_trailer",
            Authorship::Owner { .. } => "task_owner",
            Authorship::Shell {
                named_by: Some(_), ..
            } => "one_command_names_it",
            Authorship::Shell { .. } => "one_session_at_work",
            Authorship::Judged { .. } => "judged_before",
            Authorship::Unknown { .. } => "no_evidence",
        }
    }

    pub(super) fn settles(
        &self,
        change: &Changed,
        changed_at: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> bool {
        let proven = matches!(
            self,
            Authorship::Edit { .. }
                | Authorship::Seat { .. }
                | Authorship::Proven { .. }
                | Authorship::Brought { .. }
                | Authorship::Shell {
                    named_by: Some(_),
                    ..
                }
        );
        match change {
            Changed::File { .. } => proven,
            Changed::Ref {
                moved: Moved::Remote { .. },
                ..
            } => {
                matches!(self, Authorship::Seat { .. } | Authorship::Proven { .. })
                    || !author_ref::output_may_still_come(changed_at, now)
            }
            Changed::Ref { .. } => true,
        }
    }
}

async fn sleep_until(due: Option<Instant>) {
    match due {
        Some(due) => tokio::time::sleep_until(due).await,
        None => std::future::pending().await,
    }
}
